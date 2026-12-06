"""Claude Code 只读探测：会话日志里的 token 用量；看本机有没有现成的额度 / 统计缓存。

读：$CLAUDE_CONFIG_DIR 或 ~/.claude、~/.config/claude 下 projects/**/*.jsonl。
    只解析含 "usage" 的行，只取 timestamp、sessionId、cwd（只计数）、message.id、requestId、message.model、message.usage。
    对话正文在解析时丢弃，不打印、不保存。
    sessions/*.json（在跑的会话登记）只取键名；根目录里名字像统计缓存的 JSON 只取键名。
不读：.credentials.json（登录凭据）、~/.claude.json（可能含 API key 和账号信息）。不联网。
用法：probes/.venv/Scripts/python.exe -I probes/probe_claude.py [--cap-gb 2] [--max-seconds 240]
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
from _common import (T, Budget, Report, add_row, day_of, fmt_bytes, fmt_tok, inventory_lines, is_sensitive,  # noqa: E402
                     iter_lines, key_paths, list_top, local_midnight, open_shared, parse_iso, redact, token_section,
                     walk_files)


def roots() -> tuple[list[Path], str]:
    env = os.environ.get("CLAUDE_CONFIG_DIR")
    if env:
        return [Path(x) for x in re.split(r"[;,]", env) if x.strip()], "来自 CLAUDE_CONFIG_DIR"
    return [Path.home() / ".claude", Path.home() / ".config" / "claude"], "默认位置"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--cap-gb", type=float, default=2.0)
    ap.add_argument("--max-seconds", type=float, default=240)
    args = ap.parse_args()

    rep = Report("claude", "Claude Code")
    rs, src = roots()
    rep.h("1. 数据目录")
    found = [r for r in rs if r.is_dir()]
    rep.li("候选位置（" + src + "）：" + "，".join(f"`{redact(r)}`{'' if r.is_dir() else '（不存在）'}" for r in rs))
    cj = Path.home() / ".claude.json"
    rep.li(f"`~/.claude.json`：{'存在（' + fmt_bytes(cj.stat().st_size) + '），未打开' if cj.exists() else '不存在'}"
           "（可能含 API key、账号邮箱，属于要先问你的一类）")
    rep.data["found"] = bool(found)
    if not found:
        rep.li("**未找到** —— 本机没有 Claude Code 数据目录（不是零用量）")
        rep.save()
        return
    files, stats_like = [], []
    for r in found:
        rep.li(f"`{redact(r)}` 顶层（只列名字）：")
        for ln in list_top(r):
            rep.p(f"  - {ln}")
        files += walk_files([r / "projects"], lambda p: p.endswith(".jsonl"))
        for e in os.scandir(r):
            if e.is_file() and e.name.endswith(".json") and not is_sensitive(e.name) \
                    and re.search(r"usage|stat|limit|quota|rate", e.name, re.I) and e.stat().st_size < 5 << 20:
                stats_like.append(Path(e.path))
        reg = r / "sessions"
        if reg.is_dir():
            regs = [Path(e.path) for e in os.scandir(reg) if e.name.endswith(".json")]
            keys = set()
            for p in regs[:20]:
                try:
                    with open_shared(p) as f:
                        keys |= key_paths(json.loads(f.read()), depth=1)
                except (OSError, ValueError):
                    pass
            rep.li(f"`sessions/` 在跑会话登记 {len(regs)} 个；键名：" + "；".join(f"`{k}`" for k in sorted(keys)))
    subs = sum(1 for p, *_x in files if os.sep + "subagents" + os.sep in p)
    rep.li(f"会话日志 projects/**/*.jsonl（含子 agent 文件 {subs} 个）：")
    for ln in inventory_lines(files):
        rep.p(f"  - {ln}")
    for p in stats_like:
        try:
            with open_shared(p) as f:
                kp = sorted(key_paths(json.loads(f.read()), depth=3))
            rep.li(f"疑似统计缓存 `{p.name}` 的键名：" + "；".join(f"`{k}`" for k in kp[:40]))
        except (OSError, ValueError) as e:
            rep.li(f"`{p.name}` 读不了：{type(e).__name__}")
    if not files:
        rep.save()
        return

    # ---------------- 2. token：总量不大就全扫（得到累计），否则只扫 30 天内改过的文件
    total_bytes = sum(s for _p, s, _m in files)
    b = Budget(cap_gb=args.cap_gb, max_seconds=args.max_seconds)
    all_time = total_bytes <= b.cap * 0.9
    start = 0.0 if all_time else local_midnight(29)
    todo = sorted((x for x in files if x[2] >= start), key=lambda x: -x[2])  # 新→旧：到上限时缺的是最旧的
    best: dict[str, list] = {}
    ids: set = set()
    st, tiers, ukeys = Counter(), Counter(), set()
    sessions, cwds = {}, set()
    for p, _s, _m in todo:
        if b.stop:
            break
        try:
            for _o, line in iter_lines(p, 0, b):
                if b'"usage"' not in line:
                    continue
                try:
                    rec = json.loads(line)
                except ValueError:
                    continue
                if not isinstance(rec, dict) or rec.get("type") != "assistant":
                    continue
                msg = rec.get("message")
                u = msg.get("usage") if isinstance(msg, dict) else None
                if not isinstance(u, dict):
                    continue
                st["带 usage 的 assistant 行"] += 1
                model = msg.get("model") if isinstance(msg.get("model"), str) else ""
                if model == "<synthetic>":
                    st["合成消息（跳过）"] += 1
                    continue
                ts = parse_iso(rec.get("timestamp"))
                if ts is None or ts < start:
                    continue
                if len(ukeys) < 200:
                    ukeys |= key_paths(u, depth=2)
                for k in ("service_tier", "speed", "inference_geo"):
                    if isinstance(u.get(k), str):
                        tiers[f"{k}={u[k]}"] += 1
                mid, rid = msg.get("id"), rec.get("requestId")
                key = f"{mid}:{rid}" if mid and rid else (mid or rec.get("uuid") or "")
                if mid:
                    ids.add(mid)
                t = T(inp=u.get("input_tokens") or 0, cw=u.get("cache_creation_input_tokens") or 0,
                      cr=u.get("cache_read_input_tokens") or 0, out=u.get("output_tokens") or 0)
                sid = rec.get("sessionId") or ""
                if rec.get("isSidechain"):
                    st["子 agent（isSidechain）行"] += 1
                if isinstance(rec.get("cwd"), str):
                    cwds.add(rec["cwd"].lower())
                cur = best.get(key)
                if cur is None:
                    best[key] = [ts, model, t, sid]
                else:
                    st["同一条回复的重复行"] += 1
                    if cur[2].sig() != t.sig():
                        st["重复行里 usage 不一致（取各项最大）"] += 1
                        cur[2] = cur[2].maxed(t)
        except OSError:
            st["读不了的文件"] += 1
        b.next_file()
    rows: dict = {}
    for ts, model, t, sid in best.values():
        add_row(rows, day_of(ts), model, t)
        sessions[sid] = sessions.get(sid, 0) + t.total
    scanned_from = None if all_time else day_of(start)
    if b.stop:
        left = [m for _p, _s, m in todo[b.files:]]
        if left:  # 没扫到的文件最晚改动于 max(left)：那天之后的数据是完整的
            scanned_from = day_of(max(left) + 86400)
            all_time = False
    rep.h("2. Token 用量（assistant 行的 message.usage，按本地自然日 × 模型）")
    rep.li(("扫了全部" if all_time else "只扫了 30 天内改过的") + f" {len(todo)} 个文件；{b.summary()}")
    rep.data["tokens"] = token_section(rep, rows, scanned_from,
                                       "口径：未缓存输入 = input_tokens；缓存写入 = cache_creation_input_tokens；"
                                       "缓存读取 = cache_read_input_tokens。按 message.id + requestId 去重。")
    if all_time:
        tot = T()
        for ms in rows.values():
            for t in ms.values():
                tot.add(t)
        rep.p("")
        rep.li(f"**累计**（全部日志，最早 {min(rows) if rows else '—'}）：{fmt_tok(tot.total)}")
        rep.data["all_time"] = tot.as_dict()
    rep.p("")
    rep.li("计数：" + "，".join(f"{k} {v:,}" for k, v in st.items()))
    rep.li(f"去重键：message.id+requestId {len(best):,} 个；只按 message.id {len(ids):,} 个")
    rep.li(f"会话 {len(sessions):,} 个，工作目录 {len(cwds):,} 个（只计数）；单会话最大 {fmt_tok(max(sessions.values(), default=0))}")
    models = Counter()
    for ms in rows.values():
        for m, t in ms.items():
            models[m] += t.total
    ds = {m: v for m, v in models.items() if "deepseek" in m.lower()}
    rep.li("模型名里含 deepseek 的（Claude Code 接 DeepSeek 时会出现）：" + (
        "，".join(f"`{m}` {fmt_tok(v)}" for m, v in ds.items()) if ds else "没有"))
    rep.h("3. 字段（只列键名和类型）")
    rep.li("`message.usage`：" + "；".join(f"`{k}`" for k in sorted(ukeys)))
    rep.li("usage 里的字符串字段取值：" + ("，".join(f"`{k}` {v:,}" for k, v in tiers.most_common(10)) or "无"))
    rep.h("4. 周额度")
    rep.li("会话日志里**没有**额度字段（只有每条回复的 token 数）。")
    rep.li("拿周额度要用你的 Claude Code 登录凭据查官方接口（要先征得你同意），详见 M0 总报告。")
    rep.save()


if __name__ == "__main__":
    main()
