"""探测脚本公共部分（只用 Python 标准库）。

所有探测脚本共同遵守：
- 只读：不在被探测的目录里创建、修改、删除任何文件；报告只写到 probes/reports/（不入库）。
- 不联网；不读其他进程的命令行；凭据、密钥、浏览器配置类文件只看是否存在，不打开。
- 会话日志只取白名单字段（时间、模型、token 数、会话 id）；正文不打印、不保存。
- 低负载：进程进入后台模式（CPU / 磁盘低优先级），按字节限速，文件之间停顿，有总量和时长上限。
"""
from __future__ import annotations

import ctypes
import json
import os
import re
import sys
import time
from datetime import datetime, timedelta, timezone
from pathlib import Path

HOME = Path.home()
IS_WIN = os.name == "nt"
REPORT_DIR = Path(__file__).resolve().parent / "reports"

if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")

# 只看是否存在、绝不打开的文件（按文件名匹配，宁可多拦）
_SENSITIVE = re.compile(
    r"(^auth\.json$|credential|oauth|google_accounts|^\.env|secret|api[-_]?key|"
    r"(access|refresh|id|auth|bearer)[-_]?token|\.key$|\.pem$|\.p12$|\.pfx$|^id_(rsa|ed25519)|"
    r"keychain|^cookies|^login data|^local state$|^web data$|\.vscdb|^\.claude\.json$)",
    re.I,
)


def is_sensitive(path) -> bool:
    return bool(_SENSITIVE.search(Path(path).name))


def enter_background_mode() -> str:
    """把本进程放进后台模式：CPU、磁盘、内存优先级都降低，不跟前台抢资源。"""
    if IS_WIN:
        k32 = ctypes.WinDLL("kernel32", use_last_error=True)
        k32.GetCurrentProcess.restype = ctypes.c_void_p
        k32.SetPriorityClass.argtypes = [ctypes.c_void_p, ctypes.c_uint32]
        ok = k32.SetPriorityClass(k32.GetCurrentProcess(), 0x00100000)  # PROCESS_MODE_BACKGROUND_BEGIN
        return "Windows 后台模式（CPU / 磁盘低优先级）" if ok else "后台模式设置失败，普通优先级"
    try:
        os.nice(10)
        return "nice +10"
    except OSError:
        return "普通优先级"


# ---------------------------------------------------------------- 只读打开（允许对方同时写、改名、删除）
if IS_WIN:
    import msvcrt
    from ctypes import wintypes

    _k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    _k32.CreateFileW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, ctypes.c_void_p,
                                 wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE]
    _k32.CreateFileW.restype = wintypes.HANDLE
    _k32.CloseHandle.argtypes = [wintypes.HANDLE]
    _INVALID = wintypes.HANDLE(-1).value


def open_shared(path):
    if is_sensitive(path):
        raise PermissionError(f"拒绝打开敏感文件：{Path(path).name}")
    if not IS_WIN:
        return open(path, "rb")
    h = _k32.CreateFileW(os.fspath(path), 0x80000000, 0x7, None, 3, 0x80, None)  # GENERIC_READ, SHARE_ALL
    if h is None or h == _INVALID:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        fd = msvcrt.open_osfhandle(h, os.O_RDONLY | os.O_BINARY)
    except Exception:
        _k32.CloseHandle(h)
        raise
    return os.fdopen(fd, "rb")


class Budget:
    """读盘限速 + 总量 / 时长上限。到上限后 stop 为真，调用方尽快收手并在报告里注明"未读完"。"""

    def __init__(self, rate_mb: float = 20, pause_s: float = 0.03, cap_gb: float = 2, max_seconds: float = 240):
        self.rate = rate_mb * (1 << 20)
        self.pause_s = pause_s
        self.cap = int(cap_gb * (1 << 30))
        self.max_seconds = max_seconds
        self.t0 = time.monotonic()
        self.bytes = 0
        self.files = 0
        self.slept = 0.0
        self._chunk = 0
        self.exhausted: str | None = None

    def read(self, n: int) -> None:
        self.bytes += n
        self._chunk += n
        if self._chunk >= 4 << 20:
            s = self._chunk / self.rate
            self._chunk = 0
            self.slept += s
            time.sleep(s)
        if self.bytes >= self.cap:
            self.exhausted = "读盘总量上限"
        elif time.monotonic() - self.t0 >= self.max_seconds:
            self.exhausted = "时长上限"

    def next_file(self) -> None:
        self.files += 1
        if self.pause_s:
            self.slept += self.pause_s
            time.sleep(self.pause_s)

    @property
    def stop(self) -> bool:
        return self.exhausted is not None

    def summary(self) -> str:
        el = time.monotonic() - self.t0
        s = f"读了 {fmt_bytes(self.bytes)}、{self.files} 个文件，用时 {el:.1f} 秒（其中限速停顿 {self.slept:.1f} 秒）"
        return s + (f"；**提前收手：{self.exhausted}**" if self.exhausted else "")


def iter_lines(path, start: int = 0, budget: Budget | None = None, block: int = 1 << 20):
    """从 start 往后逐行读，产出 (行首偏移, 行)。"""
    with open_shared(path) as f:
        f.seek(start)
        pos, buf = start, b""
        while True:
            chunk = f.read(block)
            if not chunk:
                if buf:
                    yield pos, buf.rstrip(b"\r")
                return
            if budget:
                budget.read(len(chunk))
            buf += chunk
            parts = buf.split(b"\n")
            buf = parts.pop()
            for line in parts:
                yield pos, line.rstrip(b"\r")
                pos += len(line) + 1
            if budget and budget.stop:
                return


def iter_lines_backward(path, end: int | None = None, budget: Budget | None = None,
                        block: int = 1 << 16, max_bytes: int = 32 << 20):
    """从 end（默认文件尾）往前逐行读，产出 (行首偏移, 行)。end 必须是行首或文件尾。"""
    with open_shared(path) as f:
        f.seek(0, 2)
        size = f.tell()
        pos = size if end is None else min(end, size)
        buf, done = b"", 0
        while pos > 0 and done < max_bytes:
            n = min(block, pos)
            pos -= n
            f.seek(pos)
            chunk = f.read(n)
            done += n
            if budget:
                budget.read(n)
            buf = chunk + buf
            parts = buf.split(b"\n")
            buf = parts[0]
            off = pos + len(buf) + 1
            got = []
            for line in parts[1:]:
                got.append((off, line))
                off += len(line) + 1
            for o, line in reversed(got):
                if line.strip():
                    yield o, line.rstrip(b"\r")
            block = min(block * 2, 1 << 20)
        if pos == 0 and buf.strip():
            yield 0, buf.rstrip(b"\r")


def first_offset_before(path, size: int, target: float, ts_of, budget: Budget | None = None) -> int | None:
    """行按时间排序时，二分找一个行首偏移 lo：lo 处那行时间 < target（或 lo=0），且 target 之后的行都在 lo 之后。
    调用方从 lo 往后读、跳过 target 之前的行即可。首行没有时间戳返回 None。"""
    with open_shared(path) as f:
        def read(n):
            data = f.read(n)
            if budget:
                budget.read(len(data))
            return data

        def line_start_from(p):
            if p <= 0:
                return 0
            f.seek(p - 1)
            n = 4096
            while True:
                chunk = read(n)
                if not chunk:
                    return size
                i = chunk.find(b"\n")
                if i >= 0:
                    return f.tell() - len(chunk) + i + 1
                n = min(n * 4, 1 << 20)

        def ts_at(off):
            f.seek(off)
            return ts_of(read(160))

        t0 = ts_at(0)
        if t0 is None:
            return None
        if t0 >= target:
            return 0
        lo, hi = 0, size
        while hi - lo > (1 << 16):
            mid = (lo + hi) // 2
            s = line_start_from(mid)
            if s >= hi:
                break
            t = ts_at(s)
            if t is None:
                break
            if t < target:
                lo = s
            else:
                hi = s
        return lo


# ---------------------------------------------------------------- 时间与格式
def parse_iso(s) -> float | None:
    if not isinstance(s, str) or not s:
        return None
    s = re.sub(r"(\.\d{6})\d+", r"\1", s.strip().replace("Z", "+00:00"))
    try:
        dt = datetime.fromisoformat(s)
    except ValueError:
        return None
    if dt.year < 1971:
        return None
    if dt.tzinfo is None:
        dt = dt.replace(tzinfo=timezone.utc)
    return dt.timestamp()


def day_of(ts: float) -> str:
    return datetime.fromtimestamp(ts).strftime("%Y-%m-%d")


def local_midnight(days_ago: int = 0) -> float:
    d = datetime.now().replace(hour=0, minute=0, second=0, microsecond=0) - timedelta(days=days_ago)
    return d.timestamp()


def fmt_ts(ts: float | None) -> str:
    return datetime.fromtimestamp(ts).strftime("%Y-%m-%d %H:%M") if ts else "—"


def fmt_bytes(n: float) -> str:
    for unit in ("B", "KB", "MB", "GB", "TB"):
        if n < 1024 or unit == "TB":
            return f"{n:.0f} {unit}" if unit == "B" else f"{n:.1f} {unit}"
        n /= 1024
    return f"{n:.1f} TB"


def fmt_tok(n: int) -> str:
    if n >= 100_000_000:
        return f"{n / 100_000_000:.2f} 亿"
    if n >= 10_000:
        return f"{n / 10_000:.1f} 万"
    return f"{n:,}"


def fmt_left(seconds: float) -> str:
    if seconds <= 0:
        return "已过"
    d, r = divmod(int(seconds), 86400)
    h, r = divmod(r, 3600)
    m = r // 60
    return (f"{d} 天 " if d else "") + (f"{h} 小时 " if h or d else "") + f"{m} 分"


def redact(p) -> str:
    s, h = str(p), str(HOME)
    return "~" + s[len(h):] if s.lower().startswith(h.lower()) else s


# ---------------------------------------------------------------- token 计数
class T:
    """inp=未缓存输入，cw=缓存写入，cr=缓存读取，out=输出（含推理），rsn=其中推理。"""
    __slots__ = ("inp", "cw", "cr", "out", "rsn")

    def __init__(self, inp=0, cw=0, cr=0, out=0, rsn=0):
        self.inp, self.cw, self.cr, self.out, self.rsn = int(inp), int(cw), int(cr), int(out), int(rsn)

    def add(self, o: "T") -> "T":
        self.inp += o.inp; self.cw += o.cw; self.cr += o.cr; self.out += o.out; self.rsn += o.rsn
        return self

    def minus(self, o: "T") -> "T":
        return T(max(0, self.inp - o.inp), max(0, self.cw - o.cw), max(0, self.cr - o.cr),
                 max(0, self.out - o.out), max(0, self.rsn - o.rsn))

    def maxed(self, o: "T") -> "T":
        return T(max(self.inp, o.inp), max(self.cw, o.cw), max(self.cr, o.cr), max(self.out, o.out), max(self.rsn, o.rsn))

    @property
    def total(self) -> int:
        return self.inp + self.cw + self.cr + self.out

    def sig(self) -> tuple:
        return (self.inp, self.cw, self.cr, self.out)

    def as_dict(self) -> dict:
        return {"input": self.inp, "cache_write": self.cw, "cache_read": self.cr, "output": self.out,
                "reasoning": self.rsn, "total": self.total}


Rows = dict  # 日期 → 模型 → T


def add_row(rows: Rows, day: str, model: str, t: T) -> None:
    if t.total > 0:
        rows.setdefault(day, {}).setdefault(model or "（未知模型）", T()).add(t)


def window_sum(rows: Rows, since_day: str) -> tuple[T, dict[str, T]]:
    total, by_model = T(), {}
    for d, models in rows.items():
        if d < since_day:
            continue
        for m, t in models.items():
            total.add(t)
            by_model.setdefault(m, T()).add(t)
    return total, by_model


def token_section(rep: "Report", rows: Rows, scanned_from: str | None, note: str = "") -> dict:
    """把按日按模型的结果写进报告：今天 / 近 7 天 / 近 30 天，30 天按模型，30 天逐日。"""
    today = day_of(time.time())
    out = {}
    lines = []
    for label, days in (("今天", 0), ("近 7 天", 6), ("近 30 天", 29)):
        since = day_of(local_midnight(days))
        if scanned_from and since < scanned_from:
            lines.append(f"| {label} | 没扫到这么早（只扫了 {scanned_from} 起） | | | | |")
            continue
        t, _ = window_sum(rows, since)
        out[label] = t.as_dict()
        lines.append(f"| {label} | {fmt_tok(t.total)} | {fmt_tok(t.inp)} | {fmt_tok(t.cw)} | {fmt_tok(t.cr)} | {fmt_tok(t.out)} |")
    rep.p("| 时段 | 合计 | 未缓存输入 | 缓存写入 | 缓存读取 | 输出 |")
    rep.p("|---|---:|---:|---:|---:|---:|")
    for ln in lines:
        rep.p(ln)
    if note:
        rep.p("")
        rep.p(note)
    since30 = max(day_of(local_midnight(29)), scanned_from or "")
    _, by_model = window_sum(rows, since30)
    if by_model:
        rep.p("")
        rep.p(f"按模型（{since30} 起）：")
        rep.p("")
        rep.p("| 模型 | 合计 | 未缓存输入 | 缓存写入 | 缓存读取 | 输出 | 其中推理 |")
        rep.p("|---|---:|---:|---:|---:|---:|---:|")
        for m, t in sorted(by_model.items(), key=lambda kv: -kv[1].total)[:12]:
            rep.p(f"| `{m}` | {fmt_tok(t.total)} | {fmt_tok(t.inp)} | {fmt_tok(t.cw)} | {fmt_tok(t.cr)} | {fmt_tok(t.out)} | {fmt_tok(t.rsn)} |")
        out["by_model_30d"] = {m: t.as_dict() for m, t in by_model.items()}
    daily = {d: sum(t.total for t in ms.values()) for d, ms in sorted(rows.items()) if d >= since30}
    if daily:
        rep.p("")
        rep.p("逐日合计（热力图原料）：" + "，".join(f"{d[5:]} {fmt_tok(v)}" for d, v in daily.items()))
        out["daily"] = daily
    out["today_key"] = today
    return out


# ---------------------------------------------------------------- 目录清点（只看名字、大小、时间）
def list_top(d: Path, limit: int = 60) -> list[str]:
    out = []
    try:
        items = sorted(os.scandir(d), key=lambda e: e.name.lower())
    except OSError as e:
        return [f"（无法列出：{type(e).__name__}）"]
    for e in items[:limit]:
        try:
            st = e.stat(follow_symlinks=False)
        except OSError:
            continue
        flag = " 〔凭据/敏感类，未打开〕" if is_sensitive(e.name) else ""
        if e.is_dir(follow_symlinks=False):
            out.append(f"`{e.name}/`{flag}")
        else:
            out.append(f"`{e.name}`（{fmt_bytes(st.st_size)}，{fmt_ts(st.st_mtime)}）{flag}")
    if len(items) > limit:
        out.append(f"……另有 {len(items) - limit} 项")
    return out


def walk_files(dirs, pred) -> list[tuple[str, int, float]]:
    out = []
    for d in dirs:
        if not os.path.isdir(d):
            continue
        for dp, _dn, fns in os.walk(d):
            for fn in fns:
                p = os.path.join(dp, fn)
                if not pred(p):
                    continue
                try:
                    st = os.stat(p)
                except OSError:
                    continue
                out.append((p, st.st_size, st.st_mtime))
    return out


def inventory_lines(files: list[tuple[str, int, float]]) -> list[str]:
    if not files:
        return ["没有文件"]
    now = time.time()
    total = sum(s for _p, s, _m in files)
    big = max(files, key=lambda x: x[1])
    lines = [f"文件 {len(files):,} 个，合计 {fmt_bytes(total)}；最早修改 {fmt_ts(min(m for *_x, m in files))}，"
             f"最近修改 {fmt_ts(max(m for *_x, m in files))}；最大单个 {fmt_bytes(big[1])}"]
    for label, days in (("1 天", 1), ("7 天", 7), ("30 天", 30)):
        sel = [x for x in files if x[2] >= now - days * 86400]
        lines.append(f"近 {label}内改过：{len(sel):,} 个，{fmt_bytes(sum(s for _p, s, _m in sel))}")
    return lines


_ID_LIKE = [(re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}"), "<uuid>"),
            (re.compile(r"\d{4}-\d{2}-\d{2}(T[\d:.]+Z?)?"), "<date>"),
            (re.compile(r"(?<![A-Za-z])\d{5,}"), "<n>"),
            (re.compile(r"[A-Za-z0-9_-]{24,}"), "<id>")]


_EMAIL = re.compile(r"[^@\s]+@[^@\s]+\.[A-Za-z]{2,}")


def fold_key(k: str) -> str:
    """键名本身可能是邮箱、账号、id、日期：一律折叠，不让它们进报告。"""
    if _EMAIL.search(k):
        return "<email>"
    for rx, rep in _ID_LIKE:
        k = rx.sub(rep, k)
    return k


def norm_paths(paths, limit: int = 40) -> str:
    """去重后拼成一行（key_paths 产出的键名已折叠）。"""
    out = sorted(set(paths))
    more = f"；……共 {len(out)} 种" if len(out) > limit else ""
    return "；".join(f"`{x}`" for x in out[:limit]) + more


def key_paths(obj, prefix: str = "", depth: int = 4, out: set | None = None) -> set:
    """只取键名和值的类型，不取值。键很多的字典（按 id、日期、账号索引的表）只看前两项、键名记成 <N 个键>。"""
    out = set() if out is None else out
    if depth <= 0:
        return out
    if isinstance(obj, dict):
        items = list(obj.items())
        big = len(items) > 30
        for k, v in (items[:2] if big else items):
            name = f"<{len(items)} 个键>" if big else fold_key(str(k))
            p = f"{prefix}.{name}" if prefix else name
            out.add(f"{p}: {type(v).__name__}")
            key_paths(v, p, depth - 1, out)
    elif isinstance(obj, list) and obj:
        key_paths(obj[0], prefix + "[]", depth - 1, out)
    return out


# ---------------------------------------------------------------- 进程（只取名字、pid、exe 路径；不读命令行）
def process_list() -> list[tuple[int, str]]:
    if not IS_WIN:
        return []
    from ctypes import wintypes

    class PE(ctypes.Structure):
        _fields_ = [("dwSize", wintypes.DWORD), ("cntUsage", wintypes.DWORD), ("th32ProcessID", wintypes.DWORD),
                    ("th32DefaultHeapID", ctypes.c_size_t), ("th32ModuleID", wintypes.DWORD),
                    ("cntThreads", wintypes.DWORD), ("th32ParentProcessID", wintypes.DWORD),
                    ("pcPriClassBase", ctypes.c_long), ("dwFlags", wintypes.DWORD), ("szExeFile", ctypes.c_wchar * 260)]

    k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    k32.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
    k32.CreateToolhelp32Snapshot.argtypes = [wintypes.DWORD, wintypes.DWORD]
    k32.Process32FirstW.argtypes = [wintypes.HANDLE, ctypes.POINTER(PE)]
    k32.Process32NextW.argtypes = [wintypes.HANDLE, ctypes.POINTER(PE)]
    k32.CloseHandle.argtypes = [wintypes.HANDLE]
    snap = k32.CreateToolhelp32Snapshot(0x2, 0)
    out = []
    if not snap or snap == wintypes.HANDLE(-1).value:
        return out
    try:
        e = PE()
        e.dwSize = ctypes.sizeof(PE)
        ok = k32.Process32FirstW(snap, ctypes.byref(e))
        while ok:
            out.append((int(e.th32ProcessID), e.szExeFile))
            ok = k32.Process32NextW(snap, ctypes.byref(e))
    finally:
        k32.CloseHandle(snap)
    return out


def process_image(pid: int) -> str | None:
    """exe 所在路径（不是命令行）。"""
    if not IS_WIN:
        return None
    from ctypes import wintypes
    k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    k32.OpenProcess.restype = wintypes.HANDLE
    k32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    k32.QueryFullProcessImageNameW.argtypes = [wintypes.HANDLE, wintypes.DWORD, wintypes.LPWSTR,
                                               ctypes.POINTER(wintypes.DWORD)]
    k32.CloseHandle.argtypes = [wintypes.HANDLE]
    h = k32.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
    if not h:
        return None
    try:
        buf = ctypes.create_unicode_buffer(1024)
        n = wintypes.DWORD(1024)
        return buf.value if k32.QueryFullProcessImageNameW(h, 0, buf, ctypes.byref(n)) else None
    finally:
        k32.CloseHandle(h)


# ---------------------------------------------------------------- 报告
class Report:
    def __init__(self, key: str, title: str):
        self.key, self.title = key, title
        self.lines: list[str] = []
        self.data: dict = {"generated": datetime.now().isoformat(timespec="seconds")}
        self.mode = enter_background_mode()

    def h(self, text: str) -> None:
        self.lines += ["", f"## {text}", ""]

    def p(self, text: str = "") -> None:
        self.lines.append(text)

    def li(self, text: str) -> None:
        self.lines.append(f"- {text}")

    def save(self) -> Path:
        REPORT_DIR.mkdir(parents=True, exist_ok=True)
        head = [f"# 探测报告：{self.title}", "",
                f"> 生成 {self.data['generated']}；只读、不联网；运行方式：{self.mode}。路径里的用户目录写成 `~`。"]
        md = REPORT_DIR / f"{self.key}.md"
        md.write_text("\n".join(head + self.lines) + "\n", encoding="utf-8")
        (REPORT_DIR / f"{self.key}.json").write_text(
            json.dumps(self.data, ensure_ascii=False, indent=1, default=str), encoding="utf-8")
        print(f"已写入 {md}")
        return md
