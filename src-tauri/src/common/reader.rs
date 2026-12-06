//! 低负载读文件：共享打开（允许对方程序同时写、改名、删除）、按字节限速、
//! 只把"感兴趣"的行完整读进内存，其余行按字节跳过。各平台的扫描共用。

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

/// 读盘限速：每读满一块就按速率停顿。
pub struct Throttle {
    rate: f64,
    chunk: u64,
    pub bytes: u64,
}

impl Throttle {
    pub fn new(mb_per_sec: f64) -> Self {
        Self { rate: mb_per_sec * 1024.0 * 1024.0, chunk: 0, bytes: 0 }
    }

    #[cfg(test)]
    pub fn unlimited() -> Self {
        Self { rate: 0.0, chunk: 0, bytes: 0 }
    }

    pub fn on_read(&mut self, n: usize) {
        self.bytes += n as u64;
        if self.rate <= 0.0 {
            return;
        }
        self.chunk += n as u64;
        if self.chunk >= 4 << 20 {
            sleep(Duration::from_secs_f64(self.chunk as f64 / self.rate));
            self.chunk = 0;
        }
    }
}

pub fn open_shared(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE
        opts.share_mode(0x1 | 0x2 | 0x4);
    }
    opts.open(path)
}

pub fn read_head(path: &Path, n: usize) -> io::Result<Vec<u8>> {
    let mut f = open_shared(path)?;
    let mut v = vec![0u8; n];
    let mut got = 0;
    while got < n {
        let k = f.read(&mut v[got..])?;
        if k == 0 {
            break;
        }
        got += k;
    }
    v.truncate(got);
    Ok(v)
}

const HEAD: usize = 256;
const MAX_KEPT_LINE: usize = 16 << 20;

/// 从 `start` 往后逐行读，只对 `interested(行首)` 为真的行调用 `on_line(行首偏移, 整行)`。
/// `on_line` 返回 false 时提前结束。`limit` 是最多读多少字节（None 不限）。
/// 返回值：下次应该从哪里接着读——最后一个完整行之后（文件末尾的半行不算，下次重读）。
pub fn scan_lines(
    path: &Path,
    start: u64,
    limit: Option<u64>,
    th: &mut Throttle,
    interested: fn(&[u8]) -> bool,
    on_line: impl FnMut(u64, &[u8]) -> bool,
) -> io::Result<u64> {
    scan_lines_head(path, start, limit, th, HEAD, interested, on_line)
}

/// 同 `scan_lines`，行首判断看前 `head` 字节（关键字段离行首较远的日志用）。
pub fn scan_lines_head(
    path: &Path,
    start: u64,
    limit: Option<u64>,
    th: &mut Throttle,
    head: usize,
    interested: fn(&[u8]) -> bool,
    mut on_line: impl FnMut(u64, &[u8]) -> bool,
) -> io::Result<u64> {
    let mut f = open_shared(path)?;
    f.seek(SeekFrom::Start(start))?;
    let mut r = BufReader::with_capacity(1 << 20, f);
    let mut pos = start;
    let mut line_start = start;
    let mut acc: Vec<u8> = Vec::new();
    #[derive(PartialEq)]
    enum Mode {
        Head,
        Keep,
        Skip,
    }
    let mut mode = Mode::Head;
    loop {
        if let Some(l) = limit {
            if pos - start >= l {
                return Ok(line_start);
            }
        }
        let buf = r.fill_buf()?;
        if buf.is_empty() {
            return Ok(line_start);
        }
        let n = buf.len();
        match buf.iter().position(|&b| b == b'\n') {
            Some(i) => {
                if mode != Mode::Skip {
                    acc.extend_from_slice(&buf[..i]);
                }
                let keep = match mode {
                    Mode::Head => interested(&acc),
                    Mode::Keep => true,
                    Mode::Skip => false,
                };
                let consumed = i + 1;
                r.consume(consumed);
                th.on_read(consumed);
                pos += consumed as u64;
                let this_start = line_start;
                line_start = pos;
                if keep {
                    let line = acc.strip_suffix(b"\r").unwrap_or(&acc);
                    if !on_line(this_start, line) {
                        return Ok(line_start);
                    }
                }
                acc.clear();
                mode = Mode::Head;
            }
            None => {
                match mode {
                    Mode::Head => {
                        acc.extend_from_slice(buf);
                        if acc.len() >= head {
                            if interested(&acc) {
                                mode = Mode::Keep;
                            } else {
                                acc.clear();
                                mode = Mode::Skip;
                            }
                        }
                    }
                    Mode::Keep => {
                        acc.extend_from_slice(buf);
                        if acc.len() > MAX_KEPT_LINE {
                            acc.clear();
                            mode = Mode::Skip;
                        }
                    }
                    Mode::Skip => {}
                }
                r.consume(n);
                th.on_read(n);
                pos += n as u64;
            }
        }
    }
}

/// 从 `end`（行首或文件尾）往前逐行读，最多读 `max_bytes`；`on_line` 返回 false 时停止。
pub fn scan_backward(
    path: &Path,
    end: u64,
    max_bytes: u64,
    th: &mut Throttle,
    mut on_line: impl FnMut(&[u8]) -> bool,
) -> io::Result<()> {
    let mut f = open_shared(path)?;
    let size = f.seek(SeekFrom::End(0))?;
    let mut pos = end.min(size);
    let mut buf: Vec<u8> = Vec::new();
    let mut done = 0u64;
    let mut block = 64u64 << 10;
    while pos > 0 && done < max_bytes {
        let n = block.min(pos);
        pos -= n;
        f.seek(SeekFrom::Start(pos))?;
        let mut chunk = vec![0u8; n as usize];
        f.read_exact(&mut chunk)?;
        th.on_read(n as usize);
        done += n;
        chunk.extend_from_slice(&buf);
        buf = chunk;
        // buf[..first_nl] 可能是半行，留到下一轮；其后是完整行
        if let Some(first_nl) = buf.iter().position(|&b| b == b'\n') {
            let tail = buf.split_off(first_nl + 1);
            buf.truncate(first_nl);
            for line in tail.split(|&b| b == b'\n').rev() {
                let line = line.strip_suffix(b"\r").unwrap_or(line);
                if !line.is_empty() && !on_line(line) {
                    return Ok(());
                }
            }
        }
        block = (block * 2).min(1 << 20);
    }
    if pos == 0 && !buf.is_empty() {
        let line = buf.strip_suffix(b"\r").unwrap_or(&buf);
        on_line(line);
    }
    Ok(())
}

/// 行按时间排序时，二分找一个行首偏移 lo：lo 处那行时间 < target（或 lo = 0），
/// 且 target 之后的行都在 lo 之后。首行没有时间戳返回 None（旧格式）。
pub fn first_offset_before(
    path: &Path,
    size: u64,
    target_ms: i64,
    th: &mut Throttle,
    ts_of: fn(&[u8]) -> Option<i64>,
) -> io::Result<Option<u64>> {
    let mut f = open_shared(path)?;
    let read_at = |f: &mut File, off: u64, n: usize, th: &mut Throttle| -> io::Result<Vec<u8>> {
        f.seek(SeekFrom::Start(off))?;
        let mut v = vec![0u8; n];
        let got = f.read(&mut v)?;
        v.truncate(got);
        th.on_read(got);
        Ok(v)
    };
    let line_start_from = |f: &mut File, p: u64, th: &mut Throttle| -> io::Result<u64> {
        if p == 0 {
            return Ok(0);
        }
        let mut off = p - 1;
        loop {
            f.seek(SeekFrom::Start(off))?;
            let mut v = vec![0u8; 64 << 10];
            let got = f.read(&mut v)?;
            th.on_read(got);
            if got == 0 {
                return Ok(size);
            }
            if let Some(i) = v[..got].iter().position(|&b| b == b'\n') {
                return Ok(off + i as u64 + 1);
            }
            off += got as u64;
        }
    };
    let head = read_at(&mut f, 0, 200, th)?;
    let Some(t0) = ts_of(&head) else { return Ok(None) };
    if t0 >= target_ms {
        return Ok(Some(0));
    }
    let (mut lo, mut hi) = (0u64, size);
    while hi - lo > (64 << 10) {
        let mid = lo + (hi - lo) / 2;
        let s = line_start_from(&mut f, mid, th)?;
        if s >= hi {
            break;
        }
        let h = read_at(&mut f, s, 200, th)?;
        let Some(t) = ts_of(&h) else { break };
        if t < target_ms {
            lo = s;
        } else {
            hi = s;
        }
    }
    Ok(Some(lo))
}
