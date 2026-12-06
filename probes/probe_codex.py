"""Codex 只读探测：会话日志里的额度快照和 token 用量。

读：$CODEX_HOME（默认 ~/.codex）下 sessions/、archived_sessions/ 里的 rollout-*.jsonl。
    只解析三种行：session_meta（会话 id、来源、版本）、turn_context（模型名）、event_msg/token_count（token 数、额度）。
    对话、工具调用、推理等其余行只按字节跳过，不解析、不打印。
不读：auth.json（登录凭据）、state_5.sqlite 和 session_index.jsonl（Codex 在用的数据库、含任务标题）。不联网。
用法：probes/.venv/Scripts/python.exe -I probes/probe_codex.py [--cap-gb 2] [--max-seconds 240] [--days N]
"""
from __future__ import annotations

import argparse
import json
import os
import re
import sys
import time
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from _common import (T, Budget, Report, add_row, day_of, first_offset_before, fmt_bytes, fmt_left, fmt_tok,  # noqa: E402
                     fmt_ts, inventory_lines, iter_lines, iter_lines_backward, key_paths, list_top, local_midnight,
                     open_shared, parse_iso, redact, token_section, walk_files)

_TS = re.compile(rb'^\{"timestamp":"([^"]+)"')
_KIND = re.compile(rb'^\{"timestamp":"[^"]*",(?:"ordinal":\d+,)?"type":"([a-z_]+)"(?:,"payload":\{"type":"([a-z_]+)")?')
_SID = re.compile(rb'"type":"session_meta","payload":\{"id":"([0-9a-f-]{36})"')
_META = {k: re.compile(rb'"' + k.encode() + rb'":"([^"]{0,80})"') for k in ("originator", "cli_version", "source")}
_CWD = re.compile(rb'"cwd":"((?:[^"\\]|\\.){0,400})"')
_UUID = re.compile(r"([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})")


def ts_of(head: bytes):
    m = _TS.match(head)
    return parse_iso(m[1].decode("ascii", "replace")) if m else None


def kind(line: bytes) -> str:
    m = _KIND.match(line[:200])
    if not m:
        return "（无时间戳前缀）"
    return m[1].decode() + (f"/{m[2].decode()}" if m[2] else "")


def tok(d) -> T:
    if not isinstance(d, dict):
        return T()
    # input_tokens 含缓存读取（实测 input ≈ cached + 少量新输入）；cache_write 按同样"含在 input 里"处理（实测一直为 0）
    inp, cr = int(d.get("input_tokens") or 0), int(d.get("cached_input_tokens") or 0)
    cw = int(d.get("cache_write_input_tokens") or 0)
    return T(inp=max(0, inp - cr - cw), cw=cw, cr=cr, out=int(d.get("output_tokens") or 0),
             rsn=int(d.get("reasoning_output_tokens") or 0))


def token_count(line: bytes):
    """token_count 行 → (线程累计 T|None, 本次 T|None, rate_limits, info)。不是这种行返回 None。"""
    try:
        rec = json.loads(line)
    except ValueError:
        return None
    p = rec.get("payload") if isinstance(rec, dict) else None
    if not isinstance(p, dict) or p.get("type") != "token_count":
        return None
    info = p.get("info") if isinstance(p.get("info"), dict) else None
    total = last = None
    if info and isinstance(info.get("total_token_usage"), dict):
        total, last = tok(info["total_token_usage"]), tok(info.get("last_token_usage"))
    return total, last, p.get("rate_limits"), info


def turn_payload(line: bytes) -> dict | None:
    try:
        rec = json.loads(line)
    except ValueError:
        return None
    p = rec.get("payload") if isinstance(rec, dict) else None
    return p if isinstance(p, dict) else None


def is_tc(line: bytes) -> bool:
    return b'"token_count"' in line[:200]


def is_turn(line: bytes) -> bool:
    return b'"type":"turn_context"' in line[:120]


def head_meta(path: str) -> dict:
    try:
        with open_shared(path) as f:
            head = f.read(8192)
    except OSError:
        head = b""
    m = _SID.search(head)
    m2 = _UUID.search(os.path.basename(path))
    meta = {"tid": m[1].decode() if m else (m2[1] if m2 else path), "old": ts_of(head[:160]) is None}
    for k, rx in _META.items():
        mm = rx.search(head)
        meta[k] = mm[1].decode("utf-8", "replace") if mm else ""
    mc = _CWD.search(head)
    meta["cwd"] = mc[1].decode("utf-8", "replace").lower() if mc else ""
    return meta


def scan_region(path: str, size: int, start_ts: float, budget: Budget, seen: dict, rows: dict, st: Counter,
                meta: dict) -> None:
    lo = first_offset_before(path, size, start_ts, ts_of, budget) if start_ts > 0 else 0
    if lo is None:
        st["旧格式文件（跳过）"] += 1
        return
    prev, model = None, ""
    if lo > 0:
        need_prev = need_model = True
        for _o, line in iter_lines_backward(path, end=lo, budget=budget, max_bytes=32 << 20):
            if need_model and is_turn(line):
                p = turn_payload(line)
                if p is not None:
                    model, need_model = p.get("model") if isinstance(p.get("model"), str) else "", False
            elif need_prev and is_tc(line):
                r = token_count(line)
                if r and r[0] is not None:
                    prev, need_prev = r[0], False
            if not (need_prev or need_model):
                break
        if need_prev:
            st["起点前 32MB 内没找到累计值（首条按本次算）"] += 1
    s = seen.setdefault(meta["tid"], set())
    for _o, line in iter_lines(path, lo, budget):
        if is_turn(line):
            p = turn_payload(line)
            if p is not None and isinstance(p.get("model"), str):
                model = p["model"]
            continue
        if not is_tc(line):
            continue
        r = token_count(line)
        if r is None or r[0] is None:
            continue
        total, last = r[0], r[1]
        base = total.minus(last) if prev is None else prev
        prev = total
        if total.sig() in s:
            st["重复上报（已去重）"] += 1
            continue
        s.add(total.sig())
        ts = ts_of(line[:160])
        if ts is None or ts < start_ts:
            continue
        add_row(rows, day_of(ts), model, total.minus(base))
        st["计入的 token_count 事件"] += 1
    budget.next_file()


def head_tail(path: str, budget: Budget) -> tuple[T | None, T | None]:
    """(继承值 = 首条累计 − 首条本次, 末条累计)。都找不到返回 (None, None)。"""
    first = None
    n = 0
    for _o, line in iter_lines(path, 0, budget, block=1 << 16):
        n += len(line) + 1
        if is_tc(line):
            r = token_count(line)
            if r and r[0] is not None:
                first = r[0].minus(r[1])
                break
        if n > (8 << 20):
            break
    if first is None:
        return None, None
    for _o, line in iter_lines_backward(path, budget=budget, max_bytes=8 << 20):
        if is_tc(line):
            r = token_count(line)
            if r and r[0] is not None:
                return first, r[0]
    return first, None


def describe_window(w: dict, obs: float, now: float) -> str:
    used = float(w.get("used_percent") or 0)
    mins = w.get("window_minutes")
    reset = w.get("resets_at")
    if reset is None and w.get("resets_in_seconds") is not None:
        reset = obs + float(w["resets_in_seconds"])
    label = {300: "5 小时窗口", 10080: "周窗口"}.get(mins, f"{mins} 分钟窗口")
    if reset and now >= float(reset):
        return f"{label}：观测时已用 {used:.0f}%；重置时间 {fmt_ts(float(reset))} 已过 → 现在应已重置（新周期要等下一次 Codex 请求才有数）"
    left = f"，{fmt_ts(float(reset))} 重置（还有 {fmt_left(float(reset) - now)}）" if reset else "，没有重置时间"
    return f"{label}：剩余 **{100 - used:.0f}%**（已用 {used:.0f}%）{left}"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--cap-gb", type=float, default=2.0)
    ap.add_argument("--max-seconds", type=float, default=240)
    ap.add_argument("--days", type=int, default=0, help="强制扫描最近 N 天（默认按读盘上限自动选 30/7/1 天）")
    args = ap.parse_args()

    rep = Report("codex", "Codex")
    env = os.environ.get("CODEX_HOME")
    home = Path(env) if env else Path.home() / ".codex"
    rep.data["home"] = redact(home)
    rep.h("1. 数据目录")
    rep.li(f"位置：`{redact(home)}`（{'来自 CODEX_HOME' if env else '默认位置'}）")
    if not home.is_dir():
        rep.li("**未找到** —— 本机没有 Codex 数据目录（不是零用量）")
        rep.data["found"] = False
        rep.save()
        return
    rep.data["found"] = True
    rep.li("顶层内容（只列名字；凭据类文件只看是否存在）：")
    for ln in list_top(home):
        rep.p(f"  - {ln}")
    files = walk_files([home / "sessions", home / "archived_sessions"], lambda p: p.endswith(".jsonl"))
    files.sort(key=lambda x: x[2])
    rep.li("会话日志（sessions + archived_sessions）：")
    for ln in inventory_lines(files):
        rep.p(f"  - {ln}")
    if not files:
        rep.save()
        return

    now = time.time()
    # ---------------- 2. 额度：最近修改的 10 个文件，从尾部往前找最新一条带 rate_limits 的 token_count
    qb = Budget(cap_gb=0.5, max_seconds=60)
    latest, kinds, samples = None, Counter(), {}
    for p, _s, _m in reversed(files[-10:]):
        found_here = False
        for _o, line in iter_lines_backward(p, budget=qb, max_bytes=8 << 20):
            kinds[kind(line)] += 1
            if is_turn(line) and "turn_context" not in samples:
                tp = turn_payload(line)
                if tp is not None:
                    samples["turn_context.payload"] = sorted(key_paths(tp, depth=2))
                    samples["_model_seen"] = tp.get("model")
            if not found_here and is_tc(line):
                r = token_count(line)
                if r and isinstance(r[2], dict):
                    ts = ts_of(line[:160])
                    if ts and (latest is None or ts > latest[0]):
                        latest = (ts, r[2])
                    samples.setdefault("token_count.rate_limits", sorted(key_paths(r[2])))
                    if r[3]:
                        samples.setdefault("token_count.info", sorted(key_paths(r[3], depth=2)))
                    found_here = True
            if found_here and "turn_context.payload" in samples:
                break
        qb.next_file()
    rep.h("2. 周额度（本机日志里的额度快照，不联网）")
    if latest:
        obs, rl = latest
        rep.li(f"最新一条额度快照记录于 **{fmt_ts(obs)}**（{fmt_left(now - obs)}前；之后没用过 Codex 就不会有新快照）")
        for key in ("primary", "secondary"):
            if isinstance(rl.get(key), dict):
                rep.li(f"`{key}` → " + describe_window(rl[key], obs, now))
        extra = {k: v for k, v in rl.items() if k not in ("primary", "secondary")}
        if extra:
            rep.li("其它字段（原样）：`" + json.dumps(extra, ensure_ascii=False) + "`")
        rep.data["quota_latest"] = {"observed": fmt_ts(obs), "rate_limits": rl}
    else:
        rep.li("最近 10 个文件尾部 8MB 内**没有找到**额度快照")
    rep.li(f"开销：{qb.summary()}")

    # ---------------- 3. token：先二分找出 30/7/1 天边界的字节偏移，按读盘上限选扫描范围
    rep.h("3. Token 用量（token_count 累计值相减，按本地自然日 × 模型）")
    rb = Budget(cap_gb=args.cap_gb, max_seconds=args.max_seconds)
    starts = {30: local_midnight(29), 7: local_midnight(6), 1: local_midnight(0)}
    recent = [x for x in files if x[2] >= starts[30]]
    need = {d: 0 for d in starts}
    probe_b = Budget(cap_gb=1, max_seconds=90)
    for p, size, mtime in recent:
        for d, s in starts.items():
            if mtime < s:
                continue
            lo = first_offset_before(p, size, s, ts_of, probe_b)
            need[d] += size - (lo or 0)
    rep.li("各时段需要读的字节（二分定位后）：" + "，".join(f"近 {d} 天 {fmt_bytes(n)}" for d, n in need.items())
           + f"（定位开销：{probe_b.summary()}）")
    days = args.days or next((d for d in (30, 7, 1) if need[d] <= rb.cap * 0.9), 1)
    start_ts = local_midnight(days - 1)
    rows, seen, st = {}, {}, Counter()
    origins, versions, cwds = Counter(), Counter(), set()
    todo = [x for x in files if x[2] >= start_ts]
    for p, size, _m in todo:
        if rb.stop:
            break
        meta = head_meta(p)
        origins[meta["originator"] or "（无）"] += 1
        versions[meta["cli_version"] or "（无）"] += 1
        if meta["cwd"]:
            cwds.add(meta["cwd"])
        try:
            scan_region(p, size, start_ts, rb, seen, rows, st, meta)
        except OSError:
            st["读不了的文件"] += 1
    scanned_from = day_of(start_ts)
    rep.li(f"扫描范围：近 {days} 天（{scanned_from} 起）的 {len(todo)} 个文件；{rb.summary()}")
    rep.data["tokens"] = token_section(rep, rows, scanned_from,
                                       "口径：未缓存输入 = input − cached_input；输出含推理；同一线程同一累计值只算一次。")
    rep.p("")
    rep.li("计数：" + "，".join(f"{k} {v:,}" for k, v in st.items()))
    rep.li(f"这些会话的来源：{dict(origins.most_common(6))}；版本：{dict(versions.most_common(4))}；涉及工作目录 {len(cwds)} 个（只计数）")

    # ---------------- 4. 累计：每个文件只读头尾（首条和末条 token_count）
    rep.h("4. 累计 token（每个文件只读开头和结尾，按线程去重）")
    ab = Budget(cap_gb=1.5, max_seconds=180)
    per_tid: dict[str, list] = {}
    old = none = 0
    for p, _s, _m in files:
        if ab.stop:
            break
        meta = head_meta(p)
        if meta["old"]:
            old += 1
            continue
        try:
            inh, last = head_tail(p, ab)
        except OSError:
            continue
        ab.next_file()
        if inh is None or last is None:
            none += 1
            continue
        cur = per_tid.get(meta["tid"])
        if cur is None:
            per_tid[meta["tid"]] = [inh, last]
        else:
            if inh.total < cur[0].total:
                cur[0] = inh
            if last.total > cur[1].total:
                cur[1] = last
    all_t = T()
    for inh, last in per_tid.values():
        all_t.add(last.minus(inh))
    rep.li(f"线程 {len(per_tid):,} 个；累计 **{fmt_tok(all_t.total)}**（未缓存输入 {fmt_tok(all_t.inp)}，"
           f"缓存读取 {fmt_tok(all_t.cr)}，输出 {fmt_tok(all_t.out)}，其中推理 {fmt_tok(all_t.rsn)}）")
    rep.li(f"旧格式文件 {old} 个、没有 token_count 的文件 {none} 个（不计入）；开销：{ab.summary()}")
    rep.li("累计值拿不到按模型拆分（只读头尾）；按模型的累计要靠逐日账本慢慢攒。")
    rep.data["all_time"] = all_t.as_dict()

    # ---------------- 5. 字段
    rep.h("5. 字段（只列键名和类型，不含值）")
    rep.li("最近文件尾部的记录类型：" + "，".join(f"`{k}` {v}" for k, v in kinds.most_common(14)))
    for k, v in samples.items():
        if k.startswith("_"):
            continue
        rep.li(f"`{k}`：" + "；".join(f"`{x}`" for x in v[:40]))
    rep.data["samples"] = samples
    rep.save()


if __name__ == "__main__":
    main()
