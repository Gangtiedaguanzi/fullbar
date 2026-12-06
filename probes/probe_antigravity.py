"""Antigravity 只读探测：本机会话记录里的 token 用量；看额度能从哪拿。

读：~/.gemini/antigravity（桌面端）和 ~/.gemini/antigravity-cli（CLI）下
    brain/<会话>/.system_generated/logs/transcript.jsonl：只解析含 token 字段的行，
      只取 created_at、step_index、model、input_tokens、cache_read_tokens、output_tokens（content、thinking、工具参数不读）。
    conversation_summaries.db：只读打开（immutable，不加锁不写），只查列名和行数，不查标题、预览、摘要。
    进程：只看名字和 exe 路径，不读命令行（命令行里有本地语言服务的 CSRF 令牌）。
不读：~/.gemini 下的 oauth_creds.json 等登录文件，%APPDATA%\\Antigravity（浏览器式配置目录）。不联网。
用法：probes/.venv/Scripts/python.exe -I probes/probe_antigravity.py [--cap-gb 1] [--max-seconds 180]
"""
from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import sqlite3
import sys
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from _common import (T, Budget, Report, add_row, day_of, fmt_bytes, fmt_tok, inventory_lines, is_sensitive,  # noqa: E402
                     iter_lines, key_paths, list_top, local_midnight, norm_paths, open_shared, parse_iso,
                     process_image, process_list, redact, token_section, walk_files)

NEEDLES = (b'"input_tokens"', b'"output_tokens"', b'"cache_read_tokens"')


def db_shape(db: Path) -> str:
    try:
        con = sqlite3.connect(db.as_uri() + "?mode=ro&immutable=1", uri=True, timeout=0.5)
    except sqlite3.Error as e:
        return f"打不开：{e}"
    try:
        tables = [r[0] for r in con.execute("SELECT name FROM sqlite_master WHERE type='table'")]
        out = []
        for t in tables[:8]:
            cols = [r[1] for r in con.execute(f'PRAGMA table_info("{t}")')]
            n = con.execute(f'SELECT COUNT(*) FROM "{t}"').fetchone()[0]
            out.append(f"表 `{t}` {n:,} 行，列：" + "、".join(f"`{c}`" for c in cols))
        return "；".join(out) or "没有表"
    except sqlite3.Error as e:
        return f"查询失败：{e}"
    finally:
        con.close()


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--cap-gb", type=float, default=1.0)
    ap.add_argument("--max-seconds", type=float, default=180)
    args = ap.parse_args()

    rep = Report("antigravity", "Antigravity")
    gemini = Path.home() / ".gemini"
    homes = [gemini / "antigravity", gemini / "antigravity-cli"]

    rep.h("1. 安装与进程")
    local = Path(os.environ.get("LOCALAPPDATA", "")) / "Programs" / "Antigravity" / "Antigravity.exe"
    agy = Path.home() / ".local" / "bin" / ("agy.exe" if os.name == "nt" else "agy")
    rep.li(f"桌面端 `{redact(local)}`：{'存在' if local.exists() else '不存在'}")
    rep.li(f"CLI `{redact(agy)}`：{'存在' if agy.exists() else '不存在'}；PATH 里的 agy：{redact(shutil.which('agy') or '无')}")
    appdata = Path(os.environ.get("APPDATA", "")) / "Antigravity"
    rep.li(f"`%APPDATA%\\Antigravity`（桌面端用户配置，未打开）：{'存在' if appdata.exists() else '不存在'}")
    procs = [(pid, n) for pid, n in process_list() if re.search(r"antigravity|language_server|^agy", n, re.I)]
    if procs:
        names = Counter(n for _pid, n in procs)
        rep.li("在跑的相关进程：" + "，".join(f"`{n}` ×{c}" for n, c in names.items()))
        imgs = {redact(process_image(pid) or "?") for pid, _n in procs}
        rep.li("exe 位置：" + "；".join(f"`{x}`" for x in sorted(imgs)))
    else:
        rep.li("没有在跑的 Antigravity / language_server 进程")

    rep.h("2. 数据目录")
    rep.li(f"`{redact(gemini)}`：{'存在' if gemini.is_dir() else '**不存在**'}")
    if gemini.is_dir():
        for ln in list_top(gemini):
            rep.p(f"  - {ln}")
    files = []
    found = False
    for h in homes:
        if not h.is_dir():
            rep.li(f"`{redact(h)}`：不存在")
            continue
        found = True
        rep.li(f"`{redact(h)}` 顶层：")
        for ln in list_top(h):
            rep.p(f"  - {ln}")
        tr = walk_files([h / "brain"], lambda p: p.endswith(os.path.join(".system_generated", "logs", "transcript.jsonl")))
        files += [(p, s, m, h.name) for p, s, m in tr]
        rep.li(f"`{h.name}/brain/*/…/transcript.jsonl`：")
        for ln in inventory_lines(tr):
            rep.p(f"  - {ln}")
        db = h / "conversation_summaries.db"
        if db.exists():
            rep.li(f"`{h.name}/conversation_summaries.db`（{fmt_bytes(db.stat().st_size)}）：{db_shape(db)}")
        for e in os.scandir(h):
            if e.is_file() and not is_sensitive(e.name) and re.search(r"quota|usage|status", e.name, re.I) \
                    and e.name.endswith(".json") and e.stat().st_size < 1 << 20:
                try:
                    with open_shared(e.path) as f:
                        kp = sorted(key_paths(json.loads(f.read()), depth=3))
                    rep.li(f"疑似额度缓存 `{e.name}` 键名：" + "；".join(f"`{k}`" for k in kp[:30]))
                except (OSError, ValueError):
                    pass
    rep.data["found"] = found
    if not found:
        rep.li("**未找到** —— 本机没有 Antigravity 会话数据（不是零用量）")

    # ---------------- 3. token
    rows: dict = {}
    if files:
        total_bytes = sum(x[1] for x in files)
        b = Budget(cap_gb=args.cap_gb, max_seconds=args.max_seconds)
        all_time = total_bytes <= b.cap * 0.9
        start = 0.0 if all_time else local_midnight(29)
        best: dict[str, list] = {}
        st, rkeys, per_home = Counter(), set(), Counter()
        for p, _s, m, hname in sorted(files, key=lambda x: x[2]):
            if b.stop:
                break
            if m < start:
                continue
            parts = os.path.normpath(p).split(os.sep)
            cid = parts[-4] if len(parts) >= 4 else p
            try:
                for _o, line in iter_lines(p, 0, b):
                    if not any(k in line for k in NEEDLES):
                        continue
                    try:
                        rec = json.loads(line)
                    except ValueError:
                        continue
                    if not isinstance(rec, dict):
                        continue
                    ts = parse_iso(rec.get("created_at"))
                    if ts is None or ts < start:
                        continue
                    if len(rkeys) < 300:
                        rkeys |= {k for k in key_paths(rec, depth=1)
                                  if not re.match(r"(content|thinking|text|args|arguments|output)\b", k)}
                    t = T(inp=rec.get("input_tokens") or 0, cr=rec.get("cache_read_tokens") or 0,
                          out=rec.get("output_tokens") or 0)
                    if t.total <= 0:
                        continue
                    step = rec.get("step_index")
                    key = f"{cid}:{step}" if step is not None else f"{cid}:{rec.get('created_at')}"
                    if key in best:
                        st["重复步骤（已去重）"] += 1
                        continue
                    model = rec.get("model") if isinstance(rec.get("model"), str) else ""
                    best[key] = [ts, model, t]
                    per_home[hname] += t.total
                    st["计入的步骤"] += 1
            except OSError:
                st["读不了的文件"] += 1
            b.next_file()
        for ts, model, t in best.values():
            add_row(rows, day_of(ts), model, t)
        rep.h("3. Token 用量（transcript.jsonl 每一步的 token，按本地自然日 × 模型）")
        rep.li(("扫了全部" if all_time else "只扫了 30 天内改过的") + f" transcript；{b.summary()}")
        rep.data["tokens"] = token_section(rep, rows, None if all_time else day_of(start),
                                           "口径：未缓存输入 = input_tokens（实测已不含缓存读取）；缓存读取 = cache_read_tokens；"
                                           "按 会话 id + step_index 去重。")
        if all_time:
            tot = T()
            for ms in rows.values():
                for t in ms.values():
                    tot.add(t)
            rep.p("")
            rep.li(f"**累计**（最早 {min(rows) if rows else '—'}）：{fmt_tok(tot.total)}；按来源：" +
                   "，".join(f"{k} {fmt_tok(v)}" for k, v in per_home.items()))
            rep.data["all_time"] = tot.as_dict()
        rep.li("计数：" + "，".join(f"{k} {v:,}" for k, v in st.items()))
        rep.li("带 token 的记录键名（正文类键已滤掉）：" + "；".join(f"`{k}`" for k in sorted(rkeys)[:40]))

    rep.h("4. 额度")
    rep.li("会话记录里没有额度字段。额度只在 Antigravity 的本地语言服务（GetUserStatus）或 agy CLI 的 `/usage` 里有，"
           "两条路都要先征得你同意（详见 M0 总报告）。")

    # ---------------- 5. 本机现成的统计 / 账本文件：只列键名；逐日合计取数字和上面的结果对照
    rep.h("5. 本机现成的统计 / 账本文件（只列键名，id、日期已折叠）")
    ag = gemini / "antigravity"
    ext = Path.home() / ".antigravity" / "extensions"
    if ext.is_dir():
        names = sorted(e.name for e in os.scandir(ext) if e.is_dir())
        rep.li(f"`~/.antigravity/extensions` 里的扩展（{len(names)} 个）：" + "，".join(f"`{n}`" for n in names[:30]))

    def show_json(p: Path, depth: int = 4) -> dict | None:
        if not p.is_file() or is_sensitive(p.name) or p.stat().st_size > 8 << 20:
            return None
        try:
            with open_shared(p) as f:
                doc = json.loads(f.read())
        except (OSError, ValueError) as e:
            rep.li(f"`{p.name}` 读不了：{type(e).__name__}")
            return None
        rep.li(f"`{p.relative_to(ag)}`（{fmt_bytes(p.stat().st_size)}）键名：{norm_paths(key_paths(doc, depth=depth))}")
        return doc

    for name in ("custom_plan_v1.json", "pricing_ledger_v1.json", "token_usage_archive_v2.json"):
        show_json(ag / name, depth=3)
    v1 = show_json(ag / "token_usage_archive_v1.json", depth=2)
    if isinstance(v1, dict) and isinstance(v1.get("dailyMap"), dict) and files:
        ours = {d: sum(t.total for t in ms.values()) for d, ms in rows.items()}
        cmp = [f"{d[5:]} 文件 {fmt_tok(int(v.get('total') or 0))} / 我们 {fmt_tok(ours.get(d, 0))}"
               for d, v in sorted(v1["dailyMap"].items()) if isinstance(v, dict)]
        rep.li("`token_usage_archive_v1.json` 逐日合计 vs 我们从 transcript 算的：" + "；".join(cmp))
    led = ag / "account_ledgers"
    if led.is_dir():
        rep.li("`account_ledgers/`：")
        for ln in list_top(led, limit=20):
            rep.p(f"  - {ln}")
        for e in list(os.scandir(led))[:10]:
            if e.is_file() and e.name.endswith(".json"):
                show_json(Path(e.path), depth=4)
    st_file = ag / "antigravity_state.pbtxt"
    if st_file.is_file():
        try:
            with open_shared(st_file) as f:
                fields = re.findall(rb"^\s*([A-Za-z_][A-Za-z0-9_]*)\s*[:{]", f.read(), re.M)
            rep.li("`antigravity_state.pbtxt` 字段名（不含值）：" + "、".join(sorted({x.decode() for x in fields})))
        except OSError:
            pass
    rep.save()


if __name__ == "__main__":
    main()
