//! 扫描 Codex 会话日志并更新账本。增量：每个文件记住读到的字节偏移，下次只读新追加的部分。
//! 首次运行按读盘上限决定补多少天的历史（90 / 30 / 7 / 1 天），用二分定位日界，不从头读大文件。
//! 新版 Codex 的会话文件是 zstd 压缩的（`rollout-*.jsonl.zst`）：没法按偏移续读，变了就整份解压重读（见 ingest_zst）。
//!
//! 计数口径（与 M0 探测一致）：每个线程的累计值（token_count 的 total_token_usage 或
//! token_usage_record 的 thread_token_usage）只增不减；一次事件计入"本次累计 − 已计入的最高累计"。
//! 同一次响应的两种记录、重复上报、Codex 续接会话时复制过来的旧记录，累计值都不超过已计入的最高值，自然只算一次。

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::ledger::{day_key, day_start_ms, local_midnight_days_ago, FileState, Ledger, ThreadState};
use super::parse::{self, Event, Tok};
use super::pricing;
use crate::common::ledger::folder_name;
use crate::common::reader::{first_offset_before, open_shared, read_head, scan_backward, scan_lines, Throttle};

#[derive(Clone, Debug)]
pub struct FileInfo {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub mtime_ms: i64,
}

pub fn codex_home() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("CODEX_HOME").map(PathBuf::from) {
        if p.is_absolute() {
            return Some(p);
        }
    }
    dirs::home_dir().map(|h| h.join(".codex"))
}

pub fn list_files(home: &Path) -> Vec<FileInfo> {
    let mut out = Vec::new();
    for sub in ["sessions", "archived_sessions"] {
        walk(&home.join(sub), &mut out, 0);
    }
    out.sort_by(|a, b| a.mtime_ms.cmp(&b.mtime_ms).then_with(|| a.name.cmp(&b.name)));
    out
}

fn walk(dir: &Path, out: &mut Vec<FileInfo>, depth: u32) {
    if depth > 6 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        let path = e.path();
        if ft.is_dir() {
            walk(&path, out, depth + 1);
        } else if ft.is_file() {
            let name = e.file_name().to_string_lossy().to_string();
            if !(name.ends_with(".jsonl") || is_zst(&name)) {
                continue;
            }
            let Ok(md) = e.metadata() else { continue };
            let mtime_ms = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            out.push(FileInfo { path, name, size: md.len(), mtime_ms });
        }
    }
}

fn is_zst(name: &str) -> bool {
    name.ends_with(".jsonl.zst")
}

/// 压缩文件解压后大约多大：zstd 帧头里写了就用它（只读文件开头 18 字节），没写按 8 倍估
fn zst_plain_size(path: &Path, size: u64) -> u64 {
    read_head(path, 18).ok().and_then(|h| zst_frame_content_size(&h)).unwrap_or(size.saturating_mul(8))
}

/// zstd 帧头里的原始大小（没写、或不是 zstd 帧返回 None）
fn zst_frame_content_size(h: &[u8]) -> Option<u64> {
    if h.get(..4)? != [0x28, 0xB5, 0x2F, 0xFD] {
        return None;
    }
    let d = *h.get(4)?;
    let (fcs, single, dict) = (d >> 6, d & 0x20 != 0, d & 3);
    let off = 5 + usize::from(!single) + [0usize, 1, 2, 4][dict as usize];
    let le = |n: usize| h.get(off..off + n).map(|b| b.iter().rev().fold(0u64, |a, &x| (a << 8) | u64::from(x)));
    match fcs {
        0 if single => le(1),
        0 => None,
        1 => le(2).map(|v| v + 256),
        2 => le(4),
        _ => le(8),
    }
}

fn uuid_in_name(name: &str) -> Option<String> {
    let stem = name.strip_suffix(".jsonl.zst").or_else(|| name.strip_suffix(".jsonl"))?;
    let tail = stem.get(stem.len().checked_sub(36)?..)?;
    let ok = tail.len() == 36
        && tail.chars().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_hexdigit() });
    ok.then(|| tail.to_ascii_lowercase())
}

pub struct ScanOutcome {
    pub found: bool,
    pub changed: bool,
    pub failed_files: usize,
}

pub struct Scanner {
    pub home: PathBuf,
    pub ledger: Ledger,
    pub th: Throttle,
    /// 首次补历史的读盘上限
    pub first_cap_bytes: u64,
    /// 只读这些文件、每个只读到给定的偏移（补读任务明细用：和主账本已读的部分对齐，之后的部分由主账本照常记）
    pub read_limits: Option<HashMap<String, u64>>,
}

impl Scanner {
    pub fn new(home: PathBuf, ledger: Ledger, th: Throttle) -> Self {
        Self { home, ledger, th, first_cap_bytes: 1536 << 20, read_limits: None }
    }

    pub fn scan_once(&mut self, now_ms: i64, mut progress: impl FnMut(usize, usize, &Ledger)) -> ScanOutcome {
        let files = if self.home.is_dir() { list_files(&self.home) } else { Vec::new() };
        if files.is_empty() {
            return ScanOutcome { found: false, changed: false, failed_files: 0 };
        }
        let mut changed = false;
        if self.ledger.coverage_start.is_none() {
            self.peek_latest(&files);
            progress(0, files.len(), &self.ledger);
            let start = self.choose_backfill_start(&files, now_ms);
            self.ledger.coverage_start = Some(day_key(start));
            self.ledger.zst_from_ms = Some(start);
            changed = true;
        }
        // 从不认压缩文件的旧版升级上来：已有的压缩文件不补读，只读这以后变动的。旧压缩文件可能有好几个 GB，
        // 而且它们那些天的数可能已经从别处导入过（import_once），再读一遍会重复计数。
        if self.ledger.zst_from_ms.is_none() {
            self.ledger.zst_from_ms = Some(now_ms);
            changed = true;
        }
        let cov_ms = self
            .ledger
            .coverage_start
            .as_deref()
            .and_then(day_start_ms)
            .unwrap_or(now_ms);
        let mut failed = 0;
        let n = files.len();
        for (i, f) in files.iter().enumerate() {
            // 首次读取很长（可能一两分钟）：用户中途在设置里关掉 Codex 就停（按文件停，账本里的偏移仍然一致）
            if crate::common::consent::revoked("codex") {
                break;
            }
            match self.ingest(f, cov_ms) {
                Ok(true) => {
                    changed = true;
                    progress(i + 1, n, &self.ledger);
                }
                Ok(false) => {}
                Err(_) => failed += 1,
            }
        }
        ScanOutcome { found: true, changed, failed_files: failed }
    }

    /// 首次运行：在读盘上限内尽量多补几天。
    fn choose_backfill_start(&mut self, files: &[FileInfo], now_ms: i64) -> i64 {
        for days in [90i64, 30, 7] {
            let start = local_midnight_days_ago(now_ms, days - 1);
            let mut need = 0u64;
            for f in files.iter().filter(|f| f.mtime_ms >= start) {
                // 压缩文件要整份解压，按解压后的大小算进上限（用得多的电脑上压缩文件有好几个 GB）
                if is_zst(&f.name) {
                    need += zst_plain_size(&f.path, f.size);
                    if need > self.first_cap_bytes {
                        break;
                    }
                    continue;
                }
                let lo = first_offset_before(&f.path, f.size, start, &mut self.th, parse::ts_of)
                    .ok()
                    .flatten()
                    .unwrap_or(0);
                need += f.size - lo.min(f.size);
                if need > self.first_cap_bytes {
                    break;
                }
            }
            if need <= self.first_cap_bytes {
                return start;
            }
        }
        local_midnight_days_ago(now_ms, 0)
    }

    /// 读一个文件的新增部分。返回账本是否有变化。
    fn ingest(&mut self, f: &FileInfo, cov_ms: i64) -> std::io::Result<bool> {
        let limit_end = match &self.read_limits {
            Some(l) => match l.get(&f.name) {
                Some(&end) => Some(end),
                None => return Ok(false),
            },
            None => None,
        };
        if is_zst(&f.name) {
            return self.ingest_zst(f, cov_ms);
        }
        let mut fs = match self.ledger.files.get(&f.name).cloned() {
            // 旧账本在文件头尚未写完时可能永久标错格式。旧标记的 offset 指向末尾，
            // 升级后复核一次。复核过的未知格式保持 offset=0，文件变化时仍会重新识别。
            Some(s) if s.size == f.size && s.mtime_ms == f.mtime_ms && !(s.old_format && s.offset > 0) => return Ok(false),
            Some(s) if s.old_format => self.init_file(f, cov_ms)?,
            Some(mut s) => {
                if f.size <= s.offset {
                    // 文件被截断或重写：从头再读，累计值去重保证不重复计数
                    s.offset = 0;
                    s.prev = None;
                }
                s
            }
            None => self.init_file(f, cov_ms)?,
        };
        let want = limit_end.map(|e| e.saturating_sub(fs.offset));
        if !fs.old_format && fs.offset < f.size && want != Some(0) {
            let Scanner { th, ledger, .. } = self;
            let mut events = Vec::new();
            let end = scan_lines(&f.path, fs.offset, want, th, parse::interesting, |_, line| {
                parse::parse(line, &mut events);
                for ev in events.drain(..) {
                    apply(ledger, &mut fs, ev, cov_ms);
                }
                true
            })?;
            fs.offset = end;
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        fs.size = f.size;
        fs.mtime_ms = f.mtime_ms;
        self.ledger.files.insert(f.name.clone(), fs);
        Ok(true)
    }

    /// 压缩的会话文件：大小或修改时间变了就整份解压重读（和 DeepSeek Harness 的读法一样，限速按解压后的字节算）。
    /// 重读不会重复计数：每个线程只计"超过已计入最高累计"的部分。中途读失败不记文件状态，下次整份重来。
    fn ingest_zst(&mut self, f: &FileInfo, cov_ms: i64) -> std::io::Result<bool> {
        // 早于起读线的不读：里面的记录都早于账本起点，或者是升级前就有的旧压缩文件（见 Ledger::zst_from_ms）
        if f.mtime_ms < self.ledger.zst_from_ms.unwrap_or(cov_ms).max(cov_ms) {
            return Ok(false);
        }
        if self.ledger.files.get(&f.name).is_some_and(|s| s.size == f.size && s.mtime_ms == f.mtime_ms) {
            return Ok(false);
        }
        let mut fs = FileState { thread: uuid_in_name(&f.name).unwrap_or_else(|| f.name.clone()), ..Default::default() };
        let mut meta_seen = false;
        let mut r = BufReader::with_capacity(1 << 20, zstd::stream::read::Decoder::new(open_shared(&f.path)?)?);
        let (mut line, mut events) = (Vec::new(), Vec::new());
        loop {
            line.clear();
            let n = r.read_until(b'\n', &mut line)?;
            if n == 0 {
                break;
            }
            self.th.on_read(n);
            if !parse::interesting(&line) {
                continue;
            }
            parse::parse(&line, &mut events);
            for ev in events.drain(..) {
                if let Event::Meta { thread_id, .. } = &ev {
                    if !meta_seen {
                        meta_seen = true;
                        fs.thread = thread_id.clone();
                    }
                }
                apply(&mut self.ledger, &mut fs, ev, cov_ms);
            }
        }
        fs.offset = f.size;
        fs.size = f.size;
        fs.mtime_ms = f.mtime_ms;
        self.ledger.files.insert(f.name.clone(), fs);
        std::thread::sleep(std::time::Duration::from_millis(20));
        Ok(true)
    }

    /// 第一次见到这个文件：认线程、记继承值；整个文件都早于账本起点时只读尾部（给累计用）。
    fn init_file(&mut self, f: &FileInfo, cov_ms: i64) -> std::io::Result<FileState> {
        let mut fs = FileState { mtime_ms: f.mtime_ms, ..Default::default() };
        if parse::ts_of(&read_head(&f.path, 200)?).is_none() {
            fs.old_format = true;
            fs.thread = f.name.clone();
            return Ok(fs);
        }
        let mut thread = None;
        let mut cwd: Option<String> = None;
        let mut root: Option<String> = None;
        let mut first: Option<(i64, Tok, Option<Tok>)> = None;
        let mut events = Vec::new();
        scan_lines(&f.path, 0, Some(8 << 20), &mut self.th, parse::interesting, |_, line| {
            parse::parse(line, &mut events);
            for ev in events.drain(..) {
                match ev {
                    Event::Meta { thread_id, cwd: c, root: r } if thread.is_none() => {
                        thread = Some(thread_id);
                        cwd = c;
                        root = r;
                    }
                    Event::Usage { ts_ms, total, last } if first.is_none() => first = Some((ts_ms, total, last)),
                    _ => {}
                }
            }
            !(thread.is_some() && first.is_some())
        })?;
        fs.thread = thread.or_else(|| uuid_in_name(&f.name)).unwrap_or_else(|| f.name.clone());
        fs.project = cwd.as_deref().map(folder_name).unwrap_or_default();
        fs.task = root.unwrap_or_default();
        if let Some((ts, total, last)) = first {
            let base = total.minus(&last.unwrap_or_default());
            let th = self.ledger.threads.entry(fs.thread.clone()).or_insert_with(|| ThreadState {
                base,
                hw: base,
                first_ms: ts,
                last_ms: ts,
            });
            if ts < th.first_ms {
                th.first_ms = ts;
                if base.total() < th.base.total() {
                    th.base = base;
                }
            }
        }
        if f.mtime_ms < cov_ms {
            // 整个文件早于账本起点：只看末尾的累计值（计入"累计"，不计入逐日）
            let (prev, model, ts) = self.tail_state(&f.path, f.size, 8 << 20)?;
            fs.prev = prev;
            fs.model = model.unwrap_or_default();
            if let (Some(p), Some(th)) = (prev, self.ledger.threads.get_mut(&fs.thread)) {
                if p.total() > th.hw.total() {
                    th.hw = p;
                }
                th.last_ms = th.last_ms.max(ts.unwrap_or(0));
            }
            fs.offset = f.size;
            return Ok(fs);
        }
        let lo = first_offset_before(&f.path, f.size, cov_ms, &mut self.th, parse::ts_of)?.unwrap_or(0);
        if lo > 0 {
            let (prev, model, _) = self.tail_state(&f.path, lo, 32 << 20)?;
            fs.prev = prev;
            fs.model = model.unwrap_or_default();
            if let (Some(p), Some(th)) = (prev, self.ledger.threads.get_mut(&fs.thread)) {
                if p.total() > th.hw.total() {
                    th.hw = p;
                }
            }
        }
        fs.offset = lo;
        Ok(fs)
    }

    /// 首次运行先从最新的几个文件末尾倒着找最近的额度和模型（只取这两样，不计用量）。
    /// 首次补历史按时间从旧到新读，不这样做的话头一两分钟会显示很早以前的额度（"已重置 100%"）和旧积分。
    fn peek_latest(&mut self, files: &[FileInfo]) {
        // 压缩文件没法倒着读：它们的额度和模型在 ingest_zst 里照常记
        let mut newest: Vec<&FileInfo> = files.iter().filter(|f| !is_zst(&f.name)).collect();
        newest.sort_by_key(|f| std::cmp::Reverse(f.mtime_ms));
        let mut events = Vec::new();
        for f in newest.into_iter().take(3) {
            let (mut quota, mut model) = (None, None);
            let _ = scan_backward(&f.path, f.size, 8 << 20, &mut self.th, |line| {
                if !parse::interesting(line) {
                    return true;
                }
                parse::parse(line, &mut events);
                for ev in events.drain(..) {
                    match ev {
                        Event::Quota(q) if quota.is_none() => quota = Some(q),
                        Event::Turn { model: m } if model.is_none() && !m.is_empty() => model = Some(m),
                        _ => {}
                    }
                }
                !(quota.is_some() && model.is_some())
            });
            if let Some(q) = quota {
                if self.ledger.quota.as_ref().is_none_or(|o| q.observed_ms >= o.observed_ms) {
                    self.ledger.quota = Some(q);
                }
            }
            if let (Some(m), None) = (model, &self.ledger.latest_model) {
                self.ledger.latest_model = Some(m);
                self.ledger.latest_model_ms = f.mtime_ms;
            }
            if self.ledger.quota.is_some() && self.ledger.latest_model.is_some() {
                break;
            }
        }
    }

    /// 从 end 往前找最近的累计值和模型。
    fn tail_state(&mut self, path: &Path, end: u64, max: u64) -> std::io::Result<(Option<Tok>, Option<String>, Option<i64>)> {
        let (mut prev, mut model, mut ts) = (None, None, None);
        let mut events = Vec::new();
        scan_backward(path, end, max, &mut self.th, |line| {
            if !parse::interesting(line) {
                return true;
            }
            parse::parse(line, &mut events);
            for ev in events.drain(..) {
                match ev {
                    Event::Usage { ts_ms, total, .. } if prev.is_none() => {
                        prev = Some(total);
                        ts = Some(ts_ms);
                    }
                    Event::Turn { model: m } if model.is_none() => model = Some(m),
                    _ => {}
                }
            }
            !(prev.is_some() && model.is_some())
        })?;
        Ok((prev, model, ts))
    }
}

fn apply(ledger: &mut Ledger, fs: &mut FileState, ev: Event, cov_ms: i64) {
    match ev {
        Event::Meta { cwd, root, .. } => {
            if fs.project.is_empty() {
                fs.project = cwd.as_deref().map(folder_name).unwrap_or_default();
            }
            if fs.task.is_empty() {
                fs.task = root.unwrap_or_default();
            }
        }
        Event::Turn { model } => fs.model = model,
        Event::Quota(q) => {
            if ledger.quota.as_ref().is_none_or(|o| q.observed_ms >= o.observed_ms) {
                ledger.quota = Some(q);
            }
        }
        Event::Usage { ts_ms, total, last } => {
            let base_guess = total.minus(&last.unwrap_or_default());
            let th = ledger.threads.entry(fs.thread.clone()).or_insert_with(|| ThreadState {
                base: base_guess,
                hw: base_guess,
                first_ms: ts_ms,
                last_ms: ts_ms,
            });
            if let Some(p) = fs.prev {
                if p.total() > th.hw.total() {
                    th.hw = p;
                }
            }
            fs.prev = Some(total);
            th.first_ms = th.first_ms.min(ts_ms);
            th.last_ms = th.last_ms.max(ts_ms);
            if total.total() <= th.hw.total() {
                return;
            }
            let delta = total.minus(&th.hw);
            th.hw = total;
            if ts_ms < cov_ms || delta.total() == 0 {
                return;
            }
            let model = if fs.model.is_empty() { "unknown" } else { fs.model.as_str() };
            let per_request = last == Some(delta);
            let cost = pricing::cost_usd(model, &delta, per_request);
            ledger.record(day_key(ts_ms), model, &delta, cost);
            let key = if fs.task.is_empty() { &fs.thread } else { &fs.task };
            let task = ledger.tasks.entry(key.clone()).or_default();
            task.record(ts_ms, model, &delta, cost);
            if task.project.is_empty() && !fs.project.is_empty() {
                task.project = fs.project.clone();
            }
            if ts_ms >= ledger.latest_model_ms {
                ledger.latest_model_ms = ts_ms;
                ledger.latest_model = Some(model.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{SecondsFormat, TimeZone, Utc};
    use std::io::Write;

    const TID: &str = "0193a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";

    fn iso(ms: i64) -> String {
        Utc.timestamp_millis_opt(ms).unwrap().to_rfc3339_opts(SecondsFormat::Millis, true)
    }
    fn usage(i: u64, c: u64, o: u64) -> String {
        format!(r#"{{"input_tokens":{i},"cached_input_tokens":{c},"output_tokens":{o},"reasoning_output_tokens":0,"total_tokens":{}}}"#, i + o)
    }
    fn meta(ms: i64) -> String {
        format!(r#"{{"timestamp":"{}","type":"session_meta","payload":{{"id":"{TID}","cwd":"/synthetic/project"}}}}"#, iso(ms))
    }
    fn turn(ms: i64, model: &str) -> String {
        format!(r#"{{"timestamp":"{}","type":"turn_context","payload":{{"model":"{model}","cwd":"/synthetic/project"}}}}"#, iso(ms))
    }
    fn count(ms: i64, total: (u64, u64, u64), last: (u64, u64, u64)) -> String {
        format!(
            r#"{{"timestamp":"{}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{},"last_token_usage":{}}},"rate_limits":{{"primary":{{"used_percent":40.0,"window_minutes":10080,"resets_at":{}}},"secondary":null,"plan_type":"plus","credits":{{"has_credits":true,"unlimited":false,"balance":"5"}}}}}}}}"#,
            iso(ms), usage(total.0, total.1, total.2), usage(last.0, last.1, last.2), ms / 1000 + 86400
        )
    }
    fn record(ms: i64, ord: u64, total: (u64, u64, u64), last: (u64, u64, u64)) -> String {
        format!(
            r#"{{"timestamp":"{}","ordinal":{ord},"type":"token_usage_record","payload":{{"response_id":"resp-{ord}","thread_id":"{TID}","usage":{},"thread_token_usage":{}}}}}"#,
            iso(ms), usage(last.0, last.1, last.2), usage(total.0, total.1, total.2)
        )
    }
    fn message(ms: i64) -> String {
        format!(r#"{{"timestamp":"{}","type":"response_item","payload":{{"type":"message","content":"synthetic text"}}}}"#, iso(ms))
    }
    fn write(path: &Path, lines: &[String], append: bool) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut f = fs::OpenOptions::new().create(true).append(append).write(true).truncate(!append).open(path).unwrap();
        for l in lines {
            writeln!(f, "{l}").unwrap();
        }
    }
    fn day_total(l: &Ledger) -> u64 {
        l.days.values().flat_map(|m| m.values()).map(|d| d.tok.total()).sum()
    }

    #[test]
    fn counts_each_response_once_and_reads_incrementally() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join(".codex");
        let name = format!("rollout-2026-01-02T03-04-05-{TID}.jsonl");
        let file = home.join("sessions/2026/01/02").join(&name);
        let now = Utc::now().timestamp_millis();
        let t = now - 60_000;
        write(&file, &[
            meta(t), turn(t, "gpt-6.2-sol"),
            // 第一次响应：两种记录各一条，只算一次（110）
            record(t + 1, 1, (100, 80, 10), (100, 80, 10)),
            count(t + 2, (100, 80, 10), (100, 80, 10)),
            message(t + 3),
            // 重复上报
            count(t + 4, (100, 80, 10), (100, 80, 10)),
            // 第二次响应 +55
            record(t + 5, 2, (150, 100, 15), (50, 20, 5)),
        ], false);
        let mut sc = Scanner::new(home.clone(), Ledger::new(), Throttle::unlimited());
        let out = sc.scan_once(now, |_, _, _| {});
        assert!(out.found && out.changed);
        assert_eq!(day_total(&sc.ledger), 165);
        let q = sc.ledger.quota.as_ref().unwrap();
        assert_eq!(q.plan_type.as_deref(), Some("plus"));
        assert_eq!(sc.ledger.latest_model.as_deref(), Some("gpt-6.2-sol"));

        // 追加：只读新增部分，+30
        write(&file, &[record(t + 6, 3, (175, 105, 20), (25, 5, 5))], true);
        sc.scan_once(now, |_, _, _| {});
        assert_eq!(day_total(&sc.ledger), 195);

        // Codex 把文件挪到 archived_sessions：同名文件不重复计数
        let moved = home.join("archived_sessions").join(&name);
        fs::create_dir_all(moved.parent().unwrap()).unwrap();
        fs::rename(&file, &moved).unwrap();
        sc.scan_once(now, |_, _, _| {});
        assert_eq!(day_total(&sc.ledger), 195);

        // 同一线程的续接文件：复制过来的旧记录不计，新的 +10
        let resumed = home.join("sessions/2026/01/03").join(format!("rollout-2026-01-03T00-00-00-{TID}.jsonl"));
        write(&resumed, &[
            meta(t + 7), turn(t + 7, "gpt-6.2-sol"),
            record(t + 1, 1, (100, 80, 10), (100, 80, 10)),
            record(t + 6, 3, (175, 105, 20), (25, 5, 5)),
            record(t + 8, 4, (185, 110, 20), (10, 5, 0)),
        ], false);
        sc.scan_once(now, |_, _, _| {});
        assert_eq!(day_total(&sc.ledger), 205);

        // 累计 = 最高累计 − 继承值（首条只算本次）
        let (cum, _, threads) = sc.ledger.cumulative().unwrap();
        assert_eq!((cum.total(), threads), (205, 1));

        // 任务：一个线程一个任务，项目名取 session_meta 里工作目录的最后一段
        let task = &sc.ledger.tasks[TID];
        assert_eq!((task.project.as_str(), task.total()), ("project", 205));

        // 补读任务明细（M3 之前的账本）：只读到主账本已读的位置，结果和边读边记的一样
        let limits = sc.ledger.files.iter().map(|(k, s)| (k.clone(), s.offset)).collect();
        let mut fresh = Ledger::new();
        fresh.coverage_start = Some("1970-01-01".into());
        let mut rb = Scanner::new(home.clone(), fresh, Throttle::unlimited());
        rb.read_limits = Some(limits);
        rb.scan_once(now, |_, _, _| {});
        assert_eq!(rb.ledger.tasks[TID].total(), 205);
        assert_eq!(rb.ledger.tasks[TID].project, "project");

        // 账本存盘再读回
        let lp = dir.path().join("data/codex-ledger.json");
        sc.ledger.save(&lp).unwrap();
        sc.ledger.save(&lp).unwrap();
        assert!(lp.with_extension("json.bak").exists());
        assert_eq!(day_total(&Ledger::load(&lp)), 205);
    }

    #[test]
    fn first_event_of_a_thread_counts_only_its_own_usage() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join(".codex");
        let now = Utc::now().timestamp_millis();
        let t = now - 60_000;
        // 线程此前已累计 1000（文件被清掉了），这里第一条事件只算本次 40
        write(&home.join(format!("sessions/x/rollout-a-{TID}.jsonl")), &[
            meta(t), turn(t, "mystery-model"),
            count(t + 1, (1030, 900, 10), (35, 20, 5)),
        ], false);
        let mut sc = Scanner::new(home, Ledger::new(), Throttle::unlimited());
        sc.scan_once(now, |_, _, _| {});
        assert_eq!(day_total(&sc.ledger), 40);
        // 没有价格的模型：成本记"未知"，不当 0
        let d = sc.ledger.days.values().next().unwrap().get("mystery-model").unwrap();
        assert_eq!((d.cost, d.unpriced), (0.0, 40));
    }

    #[test]
    fn missing_home_is_not_zero_usage() {
        let dir = tempfile::tempdir().unwrap();
        let mut sc = Scanner::new(dir.path().join("nope"), Ledger::new(), Throttle::unlimited());
        let out = sc.scan_once(Utc::now().timestamp_millis(), |_, _, _| {});
        assert!(!out.found);
        assert!(sc.ledger.coverage_start.is_none());
    }

    fn write_zst(path: &Path, lines: &[String]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut enc = zstd::stream::write::Encoder::new(fs::File::create(path).unwrap(), 3).unwrap();
        for l in lines {
            writeln!(enc, "{l}").unwrap();
        }
        enc.finish().unwrap();
    }

    #[test]
    fn reads_zstd_compressed_rollouts() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join(".codex");
        let file = home.join("sessions/2026/01/02").join(format!("rollout-2026-01-02T03-04-05-{TID}.jsonl.zst"));
        let now = Utc::now().timestamp_millis();
        let t = now - 60_000;
        let mut lines = vec![
            meta(t), turn(t, "gpt-6.2-sol"),
            record(t + 1, 1, (100, 80, 10), (100, 80, 10)),
            count(t + 2, (100, 80, 10), (100, 80, 10)),
            message(t + 3),
            record(t + 5, 2, (150, 100, 15), (50, 20, 5)),
        ];
        write_zst(&file, &lines);
        let mut sc = Scanner::new(home, Ledger::new(), Throttle::unlimited());
        let out = sc.scan_once(now, |_, _, _| {});
        assert!(out.found && out.changed && out.failed_files == 0);
        assert_eq!(day_total(&sc.ledger), 165);
        assert_eq!(sc.ledger.quota.as_ref().unwrap().plan_type.as_deref(), Some("plus"));
        assert_eq!(sc.ledger.latest_model.as_deref(), Some("gpt-6.2-sol"));
        assert_eq!(sc.ledger.tasks[TID].project, "project");

        // 没变：不重读
        assert!(!sc.scan_once(now, |_, _, _| {}).changed);

        // 文件重写变大：整份重读，已计的不重复，只加新增的 30
        lines.push(record(t + 6, 3, (175, 105, 20), (25, 5, 5)));
        write_zst(&file, &lines);
        sc.scan_once(now, |_, _, _| {});
        assert_eq!(day_total(&sc.ledger), 195);
    }

    #[test]
    fn plan_changes_after_empty_file_and_rewritten_record_without_double_counting() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join(".codex");
        let now = Utc::now().timestamp_millis();
        let t = now - 60_000;
        let path = home.join("sessions").join(format!("rollout-2026-01-02T03-04-05-{TID}.jsonl"));
        let mut sc = Scanner::new(home, Ledger::new(), Throttle::unlimited());
        let plan = |s: &Scanner| crate::codex::build_snapshot(&s.ledger, "ready", "", None, None, 0, now).plan;
        write(&path, &[], false);
        sc.scan_once(now, |_, _, _| {});
        let plus = count(t, (50, 0, 5), (50, 0, 5));
        write(&path, &[meta(t), plus], true);
        sc.scan_once(now, |_, _, _| {});
        assert_eq!(plan(&sc).as_deref(), Some("plus"));
        let pro = count(t + 1, (60, 0, 6), (10, 0, 1)).replace("plus", "pro");
        write(&path, std::slice::from_ref(&pro), true);
        sc.scan_once(now, |_, _, _| {});
        assert_eq!(plan(&sc).as_deref(), Some("pro"));
        // 原位等长重写，随后再收到较旧的事件。模拟系统已经观察到 mtime 变化。
        let text = fs::read_to_string(&path).unwrap().replace(&pro, &pro.replace(r#""pro""#, r#""edu""#));
        fs::write(&path, text).unwrap();
        sc.ledger.files.values_mut().next().unwrap().mtime_ms -= 1;
        sc.scan_once(now, |_, _, _| {});
        assert_eq!(plan(&sc).as_deref(), Some("edu"));
        write(&path, &[count(t, (50, 0, 5), (50, 0, 5))], true);
        sc.scan_once(now, |_, _, _| {});
        assert_eq!(plan(&sc).as_deref(), Some("edu"));
        assert_eq!(day_total(&sc.ledger), 66);
    }

    #[test]
    fn repairs_a_persisted_old_format_flag_without_another_file_write() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join(".codex");
        let path = home.join("sessions").join(format!("rollout-2026-01-02T03-04-05-{TID}.jsonl"));
        let t = Utc::now().timestamp_millis() - 2000;
        write(&path, &[meta(t), count(t, (30, 0, 3), (30, 0, 3)).replace("plus", "pro")], false);
        let mut sc = Scanner::new(home, Ledger::new(), Throttle::unlimited());
        sc.scan_once(t, |_, _, _| {});
        let fs = sc.ledger.files.values_mut().next().unwrap();
        fs.old_format = true;
        fs.offset = fs.size;
        sc.ledger.quota = None;
        sc.ledger = serde_json::from_slice(&serde_json::to_vec(&sc.ledger).unwrap()).unwrap();
        assert!(sc.scan_once(t, |_, _, _| {}).changed);
        assert_eq!(sc.ledger.quota.as_ref().unwrap().plan_type.as_deref(), Some("pro"));
        assert_eq!(day_total(&sc.ledger), 33);
        assert!(!sc.scan_once(t, |_, _, _| {}).changed);
    }

    #[test]
    fn new_local_session_refreshes_stale_quota() {
        // Mac 上用户报"一直待刷新"时的情形：账本里的额度是一个月前的（旧会话都已压缩成 .zst），
        // 之后在这台电脑上新开一个会话、回复一次（正在写的会话是没压缩的 .jsonl），下一次扫描就该更新
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join(".codex");
        let now = Utc::now().timestamp_millis();
        let old = now - 30 * 86_400_000;
        let old_file = home.join("sessions/2026/01/02").join(format!("rollout-2026-01-02T03-04-05-{TID}.jsonl.zst"));
        write_zst(&old_file, &[meta(old), turn(old, "gpt-6.2-sol"), count(old + 1, (100, 80, 10), (100, 80, 10))]);
        let mut sc = Scanner::new(home.clone(), Ledger::new(), Throttle::unlimited());
        sc.scan_once(now, |_, _, _| {});
        let state = |l: &Ledger| crate::codex::build_snapshot(l, "ready", "~/.codex", None, None, 0, now).quota_state;
        assert_eq!(sc.ledger.quota.as_ref().map(|q| q.observed_ms), Some(old + 1));
        assert_eq!(state(&sc.ledger), "expired");

        let tid2 = "0193a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5c";
        let t = now - 60_000;
        let live = home.join("sessions/2026/02/01").join(format!("rollout-2026-02-01T00-00-00-{tid2}.jsonl"));
        let meta2 = format!(r#"{{"timestamp":"{}","type":"session_meta","payload":{{"id":"{tid2}","cwd":"/synthetic/other"}}}}"#, iso(t));
        write(&live, &[meta2, turn(t, "gpt-6.2-sol"), count(t + 1, (50, 0, 5), (50, 0, 5))], false);
        assert!(sc.scan_once(now, |_, _, _| {}).changed);
        assert_eq!(sc.ledger.quota.as_ref().map(|q| q.observed_ms), Some(t + 1));
        assert_eq!(state(&sc.ledger), "ok");
    }

    #[test]
    fn upgraded_ledger_skips_old_compressed_files() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join(".codex");
        let file = home.join("sessions/2026/01/02").join(format!("rollout-2026-01-02T03-04-05-{TID}.jsonl.zst"));
        let now = Utc::now().timestamp_millis();
        let t = now - 60_000;
        write_zst(&file, &[meta(t), turn(t, "gpt-6.2-sol"), record(t + 1, 1, (100, 80, 10), (100, 80, 10))]);
        // 旧版留下的账本：有起点，没有压缩文件起读线
        let old = || {
            let mut l = Ledger::new();
            l.coverage_start = Some(day_key(now - 86_400_000));
            l
        };
        // 升级那一刻已经有的压缩文件不读
        let mut sc = Scanner::new(home.clone(), old(), Throttle::unlimited());
        sc.scan_once(now + 60_000, |_, _, _| {});
        assert_eq!(sc.ledger.zst_from_ms, Some(now + 60_000));
        assert_eq!(day_total(&sc.ledger), 0);
        assert!(sc.ledger.files.is_empty());
        // 升级以后才变动的照常读
        let mut sc = Scanner::new(home, old(), Throttle::unlimited());
        sc.scan_once(now - 3_600_000, |_, _, _| {});
        assert_eq!(day_total(&sc.ledger), 110);
    }

    #[test]
    fn compressed_files_count_toward_first_read_cap() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join(".codex");
        let file = home.join("sessions/2026/01/02").join(format!("rollout-2026-01-02T03-04-05-{TID}.jsonl.zst"));
        let now = Utc::now().timestamp_millis();
        let t = now - 60_000;
        write_zst(&file, &[meta(t), turn(t, "gpt-6.2-sol"), record(t + 1, 1, (100, 80, 10), (100, 80, 10))]);
        let mut sc = Scanner::new(home.clone(), Ledger::new(), Throttle::unlimited());
        sc.scan_once(now, |_, _, _| {});
        assert_eq!(sc.ledger.coverage_start, Some(day_key(local_midnight_days_ago(now, 89))));
        // 放不进上限：只从今天读起
        let mut sc = Scanner::new(home, Ledger::new(), Throttle::unlimited());
        sc.first_cap_bytes = 10;
        sc.scan_once(now, |_, _, _| {});
        assert_eq!(sc.ledger.coverage_start, Some(day_key(now)));
    }

    #[test]
    fn plain_size_from_zstd_frame_header() {
        for n in [10usize, 1000, 100_000] {
            let one_shot = zstd::bulk::compress(&vec![b'a'; n], 3).unwrap();
            assert_eq!(zst_frame_content_size(&one_shot), Some(n as u64), "{n}");
        }
        // 流式压缩没写原始大小；不是 zstd
        let mut enc = zstd::stream::write::Encoder::new(Vec::new(), 3).unwrap();
        enc.write_all(&[b'a'; 1000]).unwrap();
        assert_eq!(zst_frame_content_size(&enc.finish().unwrap()), None);
        assert_eq!(zst_frame_content_size(b"{\"timestamp\":\"2026\"}"), None);
    }

    #[test]
    fn uuid_from_file_name() {
        assert_eq!(uuid_in_name(&format!("rollout-2026-01-02T03-04-05-{TID}.jsonl")).as_deref(), Some(TID));
        assert_eq!(uuid_in_name(&format!("rollout-2026-01-02T03-04-05-{TID}.jsonl.zst")).as_deref(), Some(TID));
        assert_eq!(uuid_in_name("notes.jsonl"), None);
    }
}
