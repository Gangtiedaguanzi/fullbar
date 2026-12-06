"""DeepSeek Harness 会话文件只读探测（授权 D，2026-12-04）：确认 session.v4.jsonl.zstd 里有没有逐步 usage。

读：~/.dsh/sessions/**/session.v4.jsonl.zstd，流式解压后逐行解析 JSON。
只输出：键名（折叠可疑键）、值的类型、计数、token 数字、时间分布、模型名，以及少数枚举字段
（type / kind / event 之类，值必须是短标识符）的取值计数。
正文：字符串字段的值一律不打印、不保存；不解析字符串里嵌的 JSON。
对照：~/.dsh/storages/session_projcache/sessions/*.json 的 tokenUsage 累计（M0 探测已用过）。
不读：~/.dsh/.credentials.yaml 及其他凭据类文件。不联网。报告写到 probes/reports/（已 gitignore）。
用法：probes/.venv/Scripts/python.exe -I probes/probe_deepseek_sessions.py （需 uv 装 zstandard）
"""
from __future__ import annotations

import json
import re
import sys
from collections import Counter, defaultdict
from datetime import datetime
from pathlib import Path

import zstandard

sys.path.insert(0, str(Path(__file__).resolve().parent))
from _common import (T, Budget, Report, fmt_bytes, fmt_tok, fmt_ts, inventory_lines,  # noqa: E402
                     open_shared, walk_files)

SAFE_KEY = re.compile(r"^[A-Za-z_][A-Za-z0-9_]{0,40}$")
ENUM_KEYS = {"type", "kind", "event", "eventType", "op", "role", "status", "source", "phase", "reason", "stopReason",
             "finishReason", "finish_reason"}
ENUM_VAL = re.compile(r"^[A-Za-z0-9_.:-]{1,48}$")
MODEL_VAL = re.compile(r"^[A-Za-z0-9._:/-]{1,64}$")
TS_KEY = re.compile(r"^(ts|time|timestamp|createdAt|created_at|updatedAt|at|startedAt|endedAt|t)$", re.I)
TOKEN_KEYS = {
    "uncachedInputTokens", "cacheReadTokens", "cacheWriteTokens", "outputTokens", "inputTokens", "reasoningTokens",
    "input_tokens", "output_tokens", "prompt_tokens", "completion_tokens", "total_tokens", "reasoning_tokens",
    "prompt_cache_hit_tokens", "prompt_cache_miss_tokens", "cached_tokens", "totalTokens",
}


def fold(k) -> str:
    k = str(k)
    return k if SAFE_KEY.match(k) else "<k>"


def walk(obj, prefix, depth, out_paths, hits, enums, models, ts_paths):
    """收集键路径（类型）、usage 字典、枚举值、模型名、时间戳字段。不收集任何字符串正文。"""
    if depth <= 0:
        return
    if isinstance(obj, dict):
        items = list(obj.items())
        big = len(items) > 30
        keys = set(obj.keys())
        if keys & TOKEN_KEYS:
            hits.append((prefix or "<root>", obj))
        for k, v in (items[:3] if big else items):
            name = "<many>" if big else fold(k)
            p = f"{prefix}.{name}" if prefix else name
            out_paths[f"{p}: {type(v).__name__}"] += 1
            if isinstance(v, str):
                if k in ENUM_KEYS and ENUM_VAL.match(v):
                    enums[f"{p}={v}"] += 1
                elif re.search(r"model", str(k), re.I) and MODEL_VAL.match(v):
                    models[f"{p}={v}"] += 1
            if TS_KEY.match(str(k)) and isinstance(v, (int, float, str)):
                ts_paths[p] += 1
            if isinstance(v, (dict, list)):
                walk(v, p, depth - 1, out_paths, hits, enums, models, ts_paths)
    elif isinstance(obj, list) and obj:
        for v in obj[:5]:
            walk(v, prefix + "[]", depth - 1, out_paths, hits, enums, models, ts_paths)


def to_ts(v) -> float | None:
    if isinstance(v, (int, float)) and v > 0:
        return v / 1000 if v > 1e11 else float(v)
    if isinstance(v, str) and re.match(r"^\d{4}-\d{2}-\d{2}T", v):
        try:
            return datetime.fromisoformat(v.replace("Z", "+00:00")).timestamp()
        except ValueError:
            return None
    return None


def tok_of(d: dict) -> T:
    g = lambda *ks: sum(int(d.get(k) or 0) for k in ks if isinstance(d.get(k), (int, float)))  # noqa: E731
    return T(inp=g("uncachedInputTokens", "inputTokens", "prompt_cache_miss_tokens"), cw=g("cacheWriteTokens"),
             cr=g("cacheReadTokens", "prompt_cache_hit_tokens"), out=g("outputTokens", "completion_tokens"))


def iter_zst_lines(path, budget):
    with open_shared(path) as f:
        reader = zstandard.ZstdDecompressor().stream_reader(f, read_across_frames=True)
        buf = b""
        while True:
            chunk = reader.read(1 << 20)
            if not chunk:
                if buf.strip():
                    yield buf
                return
            budget.read(len(chunk))
            buf += chunk
            parts = buf.split(b"\n")
            buf = parts.pop()
            for ln in parts:
                if ln.strip():
                    yield ln
            if budget.stop:
                return


def main() -> None:
    rep = Report("deepseek-sessions", "DeepSeek Harness 会话文件（session.v4.jsonl.zstd）")
    dsh = Path.home() / ".dsh"
    files = walk_files([dsh / "sessions"], lambda p: p.endswith("session.v4.jsonl.zstd"))
    rep.h("1. 文件")
    rep.li("`~/.dsh/sessions/**/session.v4.jsonl.zstd`：" + "；".join(inventory_lines(files)))
    depth_dist = Counter(len(Path(p).relative_to(dsh / "sessions").parts) for p, _s, _m in files)
    rep.li("相对 sessions/ 的路径层数：" + "，".join(f"{k} 层 ×{v}" for k, v in sorted(depth_dist.items())))
    if not files:
        rep.li("**未找到**")
        rep.save()
        return

    budget = Budget(rate_mb=20, cap_gb=1, max_seconds=180)
    paths, enums, models, ts_paths = Counter(), Counter(), Counter(), Counter()
    line_types = Counter()
    usage_where = Counter()          # usage 字典所在路径 × 行类型
    usage_keysets = Counter()
    lines_total = bad = 0
    # 每个 usage 路径：合计（全部相加）
    sum_by_path: dict[str, T] = defaultdict(T)
    # 逐步候选：(文件, turn, step) 去重
    step_seen: dict[str, dict] = defaultdict(dict)
    totals_last: dict[str, dict[str, T]] = defaultdict(dict)  # path -> file -> 最后一个累计值
    day_rows: dict[str, dict[str, T]] = defaultdict(lambda: defaultdict(T))  # path -> day -> T
    usage_with_ts = usage_without_ts = 0
    usage_model_near = Counter()
    first_ts = last_ts = None

    for p, _size, _m in files:
        budget.next_file()
        for raw in iter_zst_lines(p, budget):
            lines_total += 1
            try:
                obj = json.loads(raw)
            except ValueError:
                bad += 1
                continue
            hits: list = []
            walk(obj, "", 8, paths, hits, enums, models, ts_paths)
            lt = "?"
            if isinstance(obj, dict):
                for k in ("type", "kind", "event", "op"):
                    v = obj.get(k)
                    if isinstance(v, str) and ENUM_VAL.match(v):
                        lt = f"{k}={v}"
                        break
            line_types[lt] += 1
            if not hits:
                continue
            # 行内时间戳：顶层或一层内的时间字段
            ts = None
            if isinstance(obj, dict):
                for k, v in obj.items():
                    if TS_KEY.match(str(k)):
                        ts = to_ts(v)
                        if ts:
                            break
                if ts is None:
                    for v in obj.values():
                        if isinstance(v, dict):
                            for k2, v2 in v.items():
                                if TS_KEY.match(str(k2)):
                                    ts = to_ts(v2)
                                    if ts:
                                        break
                        if ts:
                            break
            has_model = any(True for _ in [1] if isinstance(obj, dict) and re.search(rb'"[A-Za-z]*[mM]odel[A-Za-z]*"\s*:\s*"', raw))
            for where, d in hits:
                usage_where[f"{where}  ← {lt}"] += 1
                usage_keysets[",".join(sorted(k for k in d.keys() if SAFE_KEY.match(str(k))))] += 1
                t = tok_of(d)
                sum_by_path[where].add(t)
                if ts:
                    usage_with_ts += 1
                    first_ts = ts if first_ts is None else min(first_ts, ts)
                    last_ts = ts if last_ts is None else max(last_ts, ts)
                    day_rows[where][datetime.fromtimestamp(ts).strftime("%Y-%m-%d")].add(t)
                else:
                    usage_without_ts += 1
                if has_model:
                    usage_model_near[where] += 1
                if where.endswith("totals") or where.endswith("total"):
                    totals_last[where][p] = t
            # 逐步候选：tokenUsage 风格 val.last.{turn,step,buckets}
            for where, d in hits:
                if where.endswith("last.buckets"):
                    parent = obj
                    for part in where.split(".")[:-1]:
                        parent = parent.get(part) if isinstance(parent, dict) else None
                    if isinstance(parent, dict):
                        key = (parent.get("turn"), parent.get("step"))
                        step_seen[p][key] = tok_of(d)
            if budget.stop:
                break
        if budget.stop:
            break

    rep.li(f"扫描：{budget.summary()}（字节按解压后计）；行 {lines_total:,}，JSON 解析失败 {bad}")

    rep.h("2. 行类型（顶层 type/kind/event/op 的取值）")
    for k, v in line_types.most_common(40):
        rep.li(f"`{k}` ×{v:,}")

    rep.h("3. usage 在哪里")
    if not usage_where:
        rep.li("**没有找到任何 token 字段**")
    for k, v in usage_where.most_common(30):
        rep.li(f"`{k}` ×{v:,}")
    rep.li("usage 字典的键集合：" + "；".join(f"`{k}` ×{v:,}" for k, v in usage_keysets.most_common(10)))
    rep.li(f"带行内时间戳的 usage 记录 {usage_with_ts:,}，不带 {usage_without_ts:,}；"
           f"时间范围 {fmt_ts(first_ts)} ～ {fmt_ts(last_ts)}")
    rep.li("同一行里出现 model 字段的 usage 记录：" + ("；".join(f"`{k}` ×{v:,}" for k, v in usage_model_near.most_common(10)) or "无"))

    rep.h("4. 合计对照")
    for where, t in sorted(sum_by_path.items(), key=lambda x: -x[1].total):
        rep.li(f"`{where}` 全部相加：{fmt_tok(t.total)}（未缓存输入 {fmt_tok(t.inp)}，缓存读取 {fmt_tok(t.cr)}，"
               f"缓存写入 {fmt_tok(t.cw)}，输出 {fmt_tok(t.out)}）")
    for where, per_file in totals_last.items():
        s = T()
        for t in per_file.values():
            s.add(t)
        rep.li(f"`{where}` 每个文件最后一个累计值相加：{fmt_tok(s.total)}（{len(per_file)} 个文件）")
    if step_seen:
        s, n = T(), 0
        for per in step_seen.values():
            for t in per.values():
                s.add(t)
                n += 1
        rep.li(f"`last.buckets` 按 (文件, turn, step) 去重后相加：{fmt_tok(s.total)}（{n:,} 步）")
    # 对照 projcache
    cache_dir = dsh / "storages" / "session_projcache" / "sessions"
    ct = T()
    for cp, _s, _m in walk_files([cache_dir], lambda q: Path(q).name.startswith("session-") and q.endswith(".json")):
        try:
            with open_shared(cp) as f:
                doc = json.loads(f.read())
            tot = doc["record"]["rows"]["tokenUsage"]["val"]["totals"]
            ct.add(T(inp=tot.get("uncachedInputTokens") or 0, cw=tot.get("cacheWriteTokens") or 0,
                     cr=tot.get("cacheReadTokens") or 0, out=tot.get("outputTokens") or 0))
        except (OSError, ValueError, KeyError, TypeError):
            continue
    rep.li(f"对照 `session_projcache` 累计：{fmt_tok(ct.total)}")

    rep.h("5. 逐日（按行内时间戳，本地自然日）")
    for where, days in day_rows.items():
        rep.li(f"`{where}`：" + "，".join(f"{d[5:]} {fmt_tok(t.total)}" for d, t in sorted(days.items())))

    rep.h("6. 模型名与枚举字段")
    rep.li("模型：" + ("；".join(f"`{k}` ×{v:,}" for k, v in models.most_common(15)) or "无"))
    rep.li("枚举：" + "；".join(f"`{k}` ×{v:,}" for k, v in enums.most_common(40)))
    rep.li("时间字段路径：" + "；".join(f"`{k}` ×{v:,}" for k, v in ts_paths.most_common(15)))

    rep.h("7. 键名（类型，出现次数前 120）")
    for k, v in paths.most_common(120):
        rep.li(f"`{k}` ×{v:,}")
    detail_section(rep, files, ct)
    rep.data.update(lines=lines_total, usage_with_ts=usage_with_ts, usage_without_ts=usage_without_ts,
                    projcache_total=ct.total)
    rep.save()


def detail_section(rep: Report, files, projcache: T) -> None:
    """data.usage 的口径：inputTokens 含不含缓存、totalTokens 怎么来、跨文件是否重复（按 message.id 去重）。"""
    rep.h("8. data.usage 口径与去重")
    budget = Budget(rate_mb=20, cap_gb=1, max_seconds=180)
    n = inp_ge_cr = total_eq_io = total_eq_all = 0
    s_inp = s_out = s_cr = s_cw = s_tot = 0
    seen: dict[str, tuple] = {}
    dup_same = dup_diff = no_id = 0
    per_file_new = Counter()
    dedup_days: dict[str, T] = defaultdict(T)
    dedup_models: Counter = Counter()
    seq_in_line_with_usage = Counter()
    for p, _s, _m in files:
        budget.next_file()
        for raw in iter_zst_lines(p, budget):
            if b'"usage"' not in raw:
                continue
            obj = json.loads(raw)
            d = (obj.get("data") or {}) if isinstance(obj, dict) else {}
            u = d.get("usage")
            if not isinstance(u, dict):
                continue
            n += 1
            i, o = int(u.get("inputTokens") or 0), int(u.get("outputTokens") or 0)
            cr, cw, tt = int(u.get("cacheReadTokens") or 0), int(u.get("cacheWriteTokens") or 0), int(u.get("totalTokens") or 0)
            s_inp += i; s_out += o; s_cr += cr; s_cw += cw; s_tot += tt  # noqa: E702
            inp_ge_cr += i >= cr
            total_eq_io += tt == i + o
            total_eq_all += tt == i + o + cr + cw
            seq_in_line_with_usage["有 turn" if "turn" in d else "无 turn"] += 1
            msg = d.get("message") or {}
            mid = msg.get("id") if isinstance(msg, dict) else None
            sig = (i, o, cr, cw)
            if not isinstance(mid, str):
                no_id += 1
                continue
            if mid in seen:
                if seen[mid] == sig:
                    dup_same += 1
                else:
                    dup_diff += 1
                continue
            seen[mid] = sig
            per_file_new[p] += 1
            model = ((msg.get("source") or {}).get("model")) if isinstance(msg, dict) else None
            uncached = i  # 实测 totalTokens = input+output+cacheRead+cacheWrite，inputTokens 不含缓存
            t = T(inp=uncached, cw=cw, cr=cr, out=o)
            ts = to_ts(obj.get("time"))
            if ts:
                dedup_days[datetime.fromtimestamp(ts).strftime("%Y-%m-%d")].add(t)
            dedup_models[model if isinstance(model, str) and MODEL_VAL.match(model) else "（无）"] += t.total
    rep.li(f"usage 行 {n:,}；inputTokens ≥ cacheReadTokens 的 {inp_ge_cr:,}；totalTokens = input+output 的 {total_eq_io:,}；"
           f"= input+output+cacheRead+cacheWrite 的 {total_eq_all:,}")
    rep.li(f"原始合计：inputTokens {fmt_tok(s_inp)}，outputTokens {fmt_tok(s_out)}，cacheRead {fmt_tok(s_cr)}，"
           f"cacheWrite {fmt_tok(s_cw)}，totalTokens {fmt_tok(s_tot)}")
    rep.li(f"按 message.id 去重：唯一 {len(seen):,}，重复且数值相同 {dup_same:,}，重复但数值不同 {dup_diff:,}，无 id {no_id:,}；"
           f"有新记录的文件 {len(per_file_new)} / {len(files)}")
    tot = T()
    for t in dedup_days.values():
        tot.add(t)
    rep.li(f"去重后（未缓存输入 = inputTokens）：合计 {fmt_tok(tot.total)}（未缓存输入 {fmt_tok(tot.inp)}，"
           f"缓存读取 {fmt_tok(tot.cr)}，缓存写入 {fmt_tok(tot.cw)}，输出 {fmt_tok(tot.out)}）；对照 projcache {fmt_tok(projcache.total)}")
    rep.li("去重后逐日：" + "，".join(f"{d[5:]} {fmt_tok(t.total)}" for d, t in sorted(dedup_days.items())))
    rep.li("去重后按模型：" + "，".join(f"`{m}` {fmt_tok(v)}" for m, v in dedup_models.most_common()))
    rep.li("usage 行带 turn 字段：" + "，".join(f"{k} {v:,}" for k, v in seq_in_line_with_usage.items()))


if __name__ == "__main__":
    main()
