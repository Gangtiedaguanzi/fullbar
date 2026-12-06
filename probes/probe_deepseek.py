"""DeepSeek 只读探测：DeepSeek Harness（dsh）本机会话缓存里的 token 累计；看余额能从哪拿。

读：~/.dsh/storages/session_projcache/sessions/session-*.json（dsh 自己维护的元数据缓存）：
      只取 token 累计、创建时间、工作目录（只计数）、模型名；另列键名（不含值），看有没有按模型 / 按回合的明细。
    ~/.dsh 其余位置只列文件名和大小。
    进程：只看名字和 exe 路径。环境变量：只看 DEEPSEEK_API_KEY 有没有设置，不读值。
不读：会话正文 session.v4.jsonl.zstd、配置 / 凭据文件、%APPDATA%\\@deepseek-ai（浏览器式配置目录）。不联网。
用法：probes/.venv/Scripts/python.exe -I probes/probe_deepseek.py
"""
from __future__ import annotations

import json
import os
import re
import sys
import time
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from _common import (T, Report, fmt_bytes, fmt_tok, fmt_ts, inventory_lines, key_paths, list_top,  # noqa: E402
                     open_shared, process_image, process_list, redact, walk_files)


def find_models(obj, out: Counter, depth: int = 8) -> None:
    if depth <= 0:
        return
    if isinstance(obj, dict):
        for k, v in obj.items():
            if re.search(r"model", str(k), re.I) and isinstance(v, str) and len(v) < 80:
                out[v] += 1
            find_models(v, out, depth - 1)
    elif isinstance(obj, list):
        for v in obj[:50]:
            find_models(v, out, depth - 1)


def main() -> None:
    rep = Report("deepseek", "DeepSeek（DeepSeek Harness）")
    dsh = Path.home() / ".dsh"

    rep.h("1. 安装与进程")
    procs = [(pid, n) for pid, n in process_list() if re.search(r"deepseek", n, re.I)]
    if procs:
        rep.li("在跑的相关进程：" + "，".join(f"`{n}` ×{c}" for n, c in Counter(n for _p, n in procs).items()))
        rep.li("exe 位置：" + "；".join(sorted({f"`{redact(process_image(pid) or '?')}`" for pid, _n in procs})))
    else:
        rep.li("没有在跑的 DeepSeek Harness 进程")
    cands = [Path(os.environ.get("LOCALAPPDATA", "")) / "Programs" / "DeepSeek Harness",
             Path(os.environ.get("ProgramFiles", r"C:\Program Files")) / "DeepSeek Harness"]
    for c in cands:
        rep.li(f"常见安装位置 `{redact(c)}`：{'存在' if c.exists() else '不存在'}")
    ud = Path(os.environ.get("APPDATA", "")) / "@deepseek-ai" / "dsh-desktop"
    rep.li(f"`%APPDATA%\\@deepseek-ai\\dsh-desktop`（桌面端用户配置，未打开）：{'存在' if ud.exists() else '不存在'}")
    rep.li(f"环境变量 DEEPSEEK_API_KEY：{'已设置（未读取值）' if os.environ.get('DEEPSEEK_API_KEY') else '未设置'}"
           "（这里看到的是探测进程继承的环境，可能和你桌面程序的环境不同）")

    rep.h("2. 数据目录")
    rep.li(f"`{redact(dsh)}`：{'存在' if dsh.is_dir() else '**不存在**'}")
    rep.data["found"] = dsh.is_dir()
    if not dsh.is_dir():
        rep.li("**未找到** —— 本机没有 DeepSeek Harness 数据（不是零用量）")
        rep.save()
        return
    for ln in list_top(dsh):
        rep.p(f"  - {ln}")
    for sub in ("storages", "profiles", "profiles/desktop", "profiles/headless", "llm-deepseek", "cache"):
        d = dsh / sub
        if d.is_dir():
            rep.li(f"`{sub}/`：")
            for ln in list_top(d, limit=30):
                rep.p(f"  - {ln}")
    llm = walk_files([dsh / "llm-deepseek"], lambda p: True)
    if llm:
        rep.li("`llm-deepseek/` 下全部文件：" + "；".join(inventory_lines(llm)))
        exts = Counter(os.path.splitext(p)[1] or "（无扩展名）" for p, _s, _m in llm)
        rep.li("按扩展名：" + "，".join(f"`{k}` {v}" for k, v in exts.most_common(8)))
    zst = walk_files([dsh / "sessions"], lambda p: p.endswith(".zstd"))
    rep.li("会话正文（zstd 压缩，不读）：" + "；".join(inventory_lines(zst)))

    cache_dir = dsh / "storages" / "session_projcache" / "sessions"
    caches = walk_files([cache_dir], lambda p: os.path.basename(p).startswith("session-") and p.endswith(".json"))
    rep.h("3. 会话缓存里的 token（每个会话只有累计值）")
    rep.li(f"`storages/session_projcache/sessions/`：" + "；".join(inventory_lines(caches)))
    total, kp, models, cwds = T(), set(), Counter(), set()
    tu_paths = set()
    per = []
    for p, _s, mtime in caches:
        try:
            with open_shared(p) as f:
                doc = json.loads(f.read())
        except (OSError, ValueError):
            continue
        rec = doc.get("record") if isinstance(doc, dict) else None
        if not isinstance(rec, dict):
            continue
        kp |= {k for k in key_paths(rec, depth=3)}
        ident = rec.get("identity") or {}
        rows = rec.get("rows") or {}
        tu = rows.get("tokenUsage") if isinstance(rows, dict) else None
        if tu is not None:
            tu_paths |= key_paths(tu, depth=6)
        find_models(rec, models)
        totals = (((tu or {}).get("val") or {}).get("totals")) or {}
        t = T(inp=totals.get("uncachedInputTokens") or 0, cw=totals.get("cacheWriteTokens") or 0,
              cr=totals.get("cacheReadTokens") or 0, out=totals.get("outputTokens") or 0)
        total.add(t)
        if isinstance(ident.get("cwd"), str):
            cwds.add(ident["cwd"].lower())
        created = ident.get("createdAt")
        per.append((created / 1000 if isinstance(created, (int, float)) else None, mtime, t.total))
    rep.li(f"会话 {len(per)} 个，工作目录 {len(cwds)} 个（只计数）；全部会话累计 **{fmt_tok(total.total)}**"
           f"（未缓存输入 {fmt_tok(total.inp)}，缓存写入 {fmt_tok(total.cw)}，缓存读取 {fmt_tok(total.cr)}，输出 {fmt_tok(total.out)}）")
    now = time.time()
    for label, days in (("1 天", 1), ("7 天", 7), ("30 天", 30)):
        sel = [x for x in per if x[0] and x[0] >= now - days * 86400]
        rep.li(f"近 {label}内新建的会话：{len(sel)} 个，累计 {fmt_tok(sum(x[2] for x in sel))}（跨天会话没法按天拆）")
    if per:
        rep.li(f"最早创建 {fmt_ts(min((x[0] for x in per if x[0]), default=None))}，缓存最近改动 {fmt_ts(max(x[1] for x in per))}")
    rep.li("缓存里出现的模型名：" + ("，".join(f"`{m}` ×{c}" for m, c in models.most_common(8)) or "没有"))
    rep.li("`rows.tokenUsage` 的键名：" + "；".join(f"`{k}`" for k in sorted(tu_paths)[:40]))
    rep.li("`record` 的键名（3 层）：" + "；".join(f"`{k}`" for k in sorted(kp)[:60]))
    rep.data["all_time"] = total.as_dict()
    rep.data["sessions"] = len(per)

    rep.h("4. 余额 / 额度")
    rep.li("DeepSeek 是按量付费，没有周额度；本机文件里没有余额。")
    rep.li("余额要用你的 DeepSeek API key 调官方接口 `GET https://api.deepseek.com/user/balance`（要先征得你同意）。")
    rep.save()


if __name__ == "__main__":
    main()
