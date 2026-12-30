//! DeepSeek 用量：DeepSeek Harness 的会话文件 `~/.dsh/sessions/**/session.v4.jsonl.zstd`（用户 2026-12-04 授权 D）。
//! 流式解压，只看含 usage 的行，只取 time（毫秒）、data.message.id、data.message.source.model 和 data.usage 的 token 数；
//! 正文不读、不存。实测（probes/reports/deepseek-sessions.md）：totalTokens = 输入 + 输出 + 缓存读 + 缓存写，
//! inputTokens 不含缓存；message.id 跨文件唯一。余额见 balance.rs。
//!
//! 压缩文件没法按偏移增量读：大小或修改时间变了就整个重读，靠去重（message.id）和冻结防止重复计数。

pub mod balance;
pub mod pricing;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::common::days::day_key;
use crate::common::ledger::{folder_name, task_rows, DayLedger, Dup, FilePos, QuotaCache, TaskRef, TaskRow};
use crate::common::reader::{open_shared, Throttle};
use crate::common::service::{ScanOutcome, Source};
use crate::common::snapshot::{day_views, Cumulative, PlatformSnapshot, QuotaState};
use crate::common::tok::Tok;
use crate::common::{walk_files, FileInfo};

/// 余额接口最多每 30 分钟一次
const BALANCE_MIN_INTERVAL_MS: i64 = 30 * 60_000;

/// DeepSeek Harness 的数据目录：`$DSH_HOME`（Harness 自己也认这个变量），否则 `~/.dsh`
pub fn home() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("DSH_HOME").map(PathBuf::from).filter(|p| p.is_absolute()) {
        return Some(d);
    }
    dirs::home_dir().map(|h| h.join(".dsh"))
}

pub fn list_files(home: &Path) -> Vec<FileInfo> {
    let mut out = Vec::new();
    let s = home.join("sessions");
    walk_files(&s, &s, "", &|n: &str| n == "session.v4.jsonl.zstd", &mut out, 0);
    out
}

#[derive(Deserialize)]
struct Line {
    time: Option<i64>,
    data: Option<Data>,
}

#[derive(Deserialize)]
struct Data {
    usage: Option<Usage>,
    message: Option<Msg>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Usage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_read_tokens: Option<u64>,
    cache_write_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct Msg {
    id: Option<String>,
    source: Option<MsgSource>,
}

#[derive(Deserialize)]
struct MsgSource {
    model: Option<String>,
}

/// 会话头（第一行 type=session）：会话 id、工作目录、父会话（子 agent 会话才有）
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Header {
    #[serde(rename = "type")]
    kind: Option<String>,
    id: Option<String>,
    cwd: Option<String>,
    parent_session: Option<String>,
}

/// 会话头：(会话 id, 工作目录, 父会话)。只认 type=session 的行
fn header_of(line: &[u8]) -> Option<(Option<String>, Option<String>, Option<String>)> {
    let pat = br#""type":"session""#;
    if !line.windows(pat.len()).any(|w| w == pat) {
        return None;
    }
    let h: Header = serde_json::from_slice(line).ok()?;
    (h.kind.as_deref() == Some("session")).then_some((h.id, h.cwd, h.parent_session))
}

/// 旧格式：工作目录记在 data.meta.cwd，只取最后一段当项目名
#[derive(Deserialize)]
struct MetaLine {
    data: Option<MetaData>,
}
#[derive(Deserialize)]
struct MetaData {
    meta: Option<MetaCwd>,
}
#[derive(Deserialize)]
struct MetaCwd {
    cwd: Option<String>,
}

fn cwd_of(line: &[u8]) -> Option<String> {
    if !line.windows(6).any(|w| w == br#""cwd":"#) {
        return None;
    }
    serde_json::from_slice::<MetaLine>(line).ok()?.data?.meta?.cwd
}

pub struct Event {
    pub id: Option<String>,
    pub ts_ms: i64,
    pub model: String,
    pub tok: Tok,
}

pub fn parse(line: &[u8]) -> Option<Event> {
    if !line.windows(7).any(|w| w == br#""usage""#) {
        return None;
    }
    let l: Line = serde_json::from_slice(line).ok()?;
    let d = l.data?;
    let u = d.usage?;
    let msg = d.message;
    Some(Event {
        id: msg.as_ref().and_then(|m| m.id.clone()),
        ts_ms: l.time?,
        model: msg.and_then(|m| m.source).and_then(|s| s.model).unwrap_or_default(),
        tok: Tok {
            inp: u.input_tokens.unwrap_or(0),
            cw: u.cache_write_tokens.unwrap_or(0),
            cr: u.cache_read_tokens.unwrap_or(0),
            cache_missing: crate::common::tok::cache_mask(u.cache_read_tokens, u.cache_write_tokens),
            out: u.output_tokens.unwrap_or(0),
            rsn: 0,
        },
    })
}

pub struct DsSource {
    home: Option<PathBuf>,
    pub l: DayLedger,
    path: PathBuf,
    th: Throttle,
    quota_state: QuotaState,
    key_source: Option<&'static str>,
}

impl DsSource {
    pub fn new(ledger_path: PathBuf) -> Self {
        let l = DayLedger::load(&ledger_path);
        Self { home: home(), l, path: ledger_path, th: Throttle::new(20.0), quota_state: "no-key", key_source: None }
    }

    #[cfg(test)]
    fn with_home(home: PathBuf) -> Self {
        Self { home: Some(home), l: DayLedger::new(), path: PathBuf::new(), th: Throttle::unlimited(), quota_state: "no-key", key_source: None }
    }

    pub fn build(&self, status: &str, scanned_at: Option<i64>, failed: usize, now: i64) -> PlatformSnapshot {
        let q = self.l.quota.as_ref();
        let cov = self.l.coverage_start.as_deref();
        PlatformSnapshot {
            platform: "ds",
            status: status.into(),
            home_label: "~/.dsh".into(),
            progress: None,
            scanned_at_ms: scanned_at,
            failed_files: failed,
            quota_state: self.quota_state,
            quota_observed_ms: q.map(|q| q.observed_ms).filter(|&t| t > 0),
            limits: Vec::new(),
            plan: None,
            credits: None,
            unlimited_credits: false,
            // key 无效或被移除时不显示旧余额
            balance: if self.key_source.is_some() && self.quota_state != "expired" { q.and_then(|q| q.balance.clone()) } else { None },
            key_saved: self.key_source.is_some(),
            key_source: self.key_source,
            latest_model: self.l.latest_model.clone(),
            coverage_start: cov.map(String::from),
            today: day_key(now),
            days: day_views(&self.l.days, cov, now),
            cumulative: self.l.cumulative().map(|(tok, since_ms)| Cumulative { tok, since_ms, threads: 0 }),
            price_checked_at: pricing::PRICE_CHECKED_AT.into(),
        }
    }

    fn ingest(&mut self, f: &FileInfo) -> std::io::Result<bool> {
        if self.l.files.get(&f.key).is_some_and(|p| p.size == f.size && p.mtime_ms == f.mtime_ms) {
            return Ok(false);
        }
        read_file(&mut self.l, &mut self.th, f)?;
        self.l.files.insert(f.key.clone(), FilePos { offset: f.size, size: f.size, mtime_ms: f.mtime_ms });
        Ok(true)
    }

    /// M3 之前的账本没有任务明细：把现存会话文件全读一遍，整个替换任务表（压缩文件本来就整个重读，去重和冻结保证不重复）。只做一次。
    fn rebuild_tasks(&mut self, files: &[FileInfo]) {
        let mut fresh = DayLedger::new();
        for f in files {
            let _ = read_file(&mut fresh, &mut self.th, f);
        }
        self.l.tasks = fresh.tasks;
    }
}

/// 会话 id = 会话文件所在的目录名（sessions/<工作目录编码>/<会话 id>/session.v4.jsonl.zstd）
fn session_of(f: &FileInfo) -> String {
    f.path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| f.key.clone())
}

/// 解压读一个会话文件，记进账本 `l`（按 message.id 去重）
fn read_file(l: &mut DayLedger, th: &mut Throttle, f: &FileInfo) -> std::io::Result<()> {
    {
        // 任务 = 会话；子 agent 会话（会话头带 parentSession）的用量算进父会话，和 Claude Code 一样
        let mut task = session_of(f);
        let mut project = String::new();
        let mut head = true;
        let dec = zstd::stream::read::Decoder::new(open_shared(&f.path)?)?;
        let mut r = BufReader::with_capacity(1 << 20, dec);
        let mut line = Vec::new();
        loop {
            line.clear();
            let n = r.read_until(b'\n', &mut line)?;
            if n == 0 {
                break;
            }
            th.on_read(n);
            if head {
                head = false;
                if let Some((_, cwd, parent)) = header_of(&line) {
                    if let Some(p) = parent.filter(|p| !p.is_empty()) {
                        task = p;
                    }
                    if let Some(c) = cwd.filter(|c| !c.is_empty()) {
                        project = folder_name(&c);
                    }
                }
            }
            if project.is_empty() {
                if let Some(c) = cwd_of(&line) {
                    project = folder_name(&c);
                }
            }
            if let Some(e) = parse(&line) {
                let (m, ts) = (e.model.clone(), e.ts_ms);
                l.add(e.id, e.ts_ms, &e.model, e.tok, Dup::First, Some(TaskRef { id: &task, project: &project }), |d| pricing::cost_usd(&m, d, ts));
            }
        }
    }
    Ok(())
}

impl Source for DsSource {
    fn id(&self) -> &'static str {
        "ds"
    }

    fn quota_enabled_at_start(&mut self) {
        self.key_source = balance::key_source();
        self.quota_state = if self.key_source.is_none() { "no-key" }
            else if self.l.quota.as_ref().is_some_and(|q| q.balance.is_some()) { "ok" } else { "loading" };
    }

    fn scan(&mut self, now: i64, _emit: &mut dyn FnMut(PlatformSnapshot)) -> ScanOutcome {
        let mut files = self.home.as_deref().map(list_files).unwrap_or_default();
        if files.is_empty() {
            return ScanOutcome { found: false, changed: false, failed_files: 0, more: false };
        }
        files.sort_by_key(|f| f.mtime_ms);
        let mut changed = false;
        let first = self.l.coverage_start.is_none();
        if first {
            // 全部才 10 MB 左右，首次全读；起点 = 最早一步的日期
            self.l.coverage_start = Some("1970-01-01".into());
            changed = true;
        }
        let mut failed = 0;
        for f in &files {
            match self.ingest(f) {
                Ok(c) => changed |= c,
                Err(_) => failed += 1,
            }
        }
        if self.l.coverage_start.as_deref() == Some("1970-01-01") {
            self.l.coverage_start = Some(self.l.days.keys().next().cloned().unwrap_or_else(|| day_key(now)));
        }
        changed |= self.l.freeze(now);
        // 任务明细：首次运行时已经边读边记；M3 之前的账本补读一次
        if self.l.rebuilt.is_none() {
            if !first {
                self.rebuild_tasks(&files);
            }
            self.l.rebuilt = Some(day_key(now));
            changed = true;
        }
        ScanOutcome { found: true, changed, failed_files: failed, more: false }
    }

    fn snapshot(&self, status: &str, scanned_at: Option<i64>, failed: usize, now: i64) -> PlatformSnapshot {
        self.build(status, scanned_at, failed, now)
    }

    fn save(&mut self) {
        let _ = self.l.save(&self.path);
    }

    fn tasks(&self) -> Vec<TaskRow> {
        task_rows("ds", &self.l.tasks)
    }

    fn poll_quota(&mut self, now: i64, force: bool) -> bool {
        if force {
            self.key_source = balance::key_source();
        }
        let q = self.l.quota.get_or_insert_with(QuotaCache::default);
        if self.key_source.is_none() {
            self.quota_state = "no-key";
            q.balance = None;
            return true;
        }
        if !force && now - q.last_attempt_ms < BALANCE_MIN_INTERVAL_MS {
            return false;
        }
        q.last_attempt_ms = now;
        self.quota_state = match balance::fetch() {
            balance::Fetch::Ok(b) => {
                q.balance = Some(b);
                q.observed_ms = now;
                "ok"
            }
            balance::Fetch::NoKey => {
                self.key_source = None;
                "no-key"
            }
            balance::Fetch::BadKey => "expired",
            balance::Fetch::Error => "error",
        };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn usage_line(ms: i64, id: &str, model: &str, inp: u64, cr: u64, out: u64) -> String {
        format!(
            r#"{{"type":"x","seq":1,"time":{ms},"data":{{"turn":1,"step":1,"message":{{"id":"{id}","role":"assistant","content":[{{"type":"text","text":"synthetic"}}],"source":{{"kind":"model","model":"{model}"}}}},"usage":{{"inputTokens":{inp},"outputTokens":{out},"cacheReadTokens":{cr},"cacheWriteTokens":0,"totalTokens":{}}}}}}}"#,
            inp + out + cr
        )
    }

    fn write_zst(path: &Path, lines: &[String]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let f = std::fs::File::create(path).unwrap();
        let mut enc = zstd::stream::write::Encoder::new(f, 3).unwrap();
        for l in lines {
            writeln!(enc, "{l}").unwrap();
        }
        enc.finish().unwrap();
    }

    #[test]
    fn hidden_usage_survives_reload_and_revocation_stops_scanning() {
        use crate::common::consent::Consent;
        let dir = tempfile::tempdir().unwrap();
        let now = chrono::Utc::now().timestamp_millis();
        let mut settings = crate::Settings::default();
        settings.confirm(Consent::welcome_defaults(), &["ds".into()], |_| true);
        let mut source = DsSource::with_home(dir.path().to_owned());
        source.path = dir.path().join("synthetic-ledger.json");
        for (session, visible, expected) in [("first", true, 1), ("hidden", false, 2), ("revoked", true, 2)] {
            settings.set_visible("ds", visible).unwrap();
            if session == "revoked" {
                settings.change_permission("ds", &Consent::default()).unwrap();
            }
            let file = dir.path().join(format!("sessions/demo/{session}/session.v4.jsonl.zstd"));
            write_zst(&file, &[usage_line(now - 100, session, "deepseek-flash", 10, 0, 5)]);
            let out = source.scan_if_allowed(settings.consent.as_ref().unwrap(), now, &mut |_| {});
            assert_eq!(out.changed, session != "revoked");
            if out.changed {
                source.save();
            }
            source.l = DayLedger::load(&source.path);
            assert_eq!(source.l.tasks.len(), expected);
        }
        assert_eq!(source.l.tasks["hidden"].total(), 15);
        assert!(!source.l.tasks.contains_key("revoked"));
    }

    #[test]
    fn reads_compressed_sessions_and_dedups_on_rewrite() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join(".dsh");
        let now = chrono::Utc::now().timestamp_millis();
        let p = home.join("sessions/p1/s1/session.v4.jsonl.zstd");
        let a = usage_line(now - 5000, "m1", "deepseek-flash", 10, 1000, 20);
        let meta = r#"{"type":"session","createdAt":1,"data":{"meta":{"cwd":"/synthetic/demo-app"}}}"#.to_string();
        write_zst(&p, &[meta.clone(), a.clone()]);
        let mut s = DsSource::with_home(home.clone());
        assert!(s.scan(now, &mut |_| {}).found);
        let total = |s: &DsSource| -> u64 { s.l.days.values().flat_map(|m| m.values()).map(|d| d.tok.total()).sum() };
        assert_eq!(total(&s), 1030);
        // 文件被重写（追加了一步）：整个重读，旧的一步不重复计
        std::thread::sleep(std::time::Duration::from_millis(20));
        write_zst(&p, &[meta, a, usage_line(now - 1000, "m2", "deepseek-v4-pro", 5, 0, 5)]);
        s.scan(now, &mut |_| {});
        assert_eq!(total(&s), 1040);
        // 任务：会话 id = 会话文件所在目录名，项目名 = 工作目录最后一段；两个模型各一行
        let t = &s.l.tasks["s1"];
        assert_eq!((t.project.as_str(), t.total(), t.models.len()), ("demo-app", 1040, 2));
        // M3 之前的账本：补读一次，结果一样
        s.l.tasks.clear();
        s.l.rebuilt = None;
        s.scan(now, &mut |_| {});
        assert_eq!(s.l.tasks["s1"].total(), 1040);
        assert_eq!(s.tasks().len(), 1);
        // 新格式会话头：工作目录在顶层 cwd；子 agent 会话（parentSession）的用量算进父会话
        let c = home.join("sessions/p1/c1/session.v4.jsonl.zstd");
        let head = r#"{"type":"session","id":"c1","cwd":"/synthetic/demo-app","parentSession":"s1","delegationDepth":1}"#.to_string();
        write_zst(&c, &[head, usage_line(now - 500, "m3", "deepseek-flash", 4, 0, 6)]);
        s.scan(now, &mut |_| {});
        assert_eq!(s.l.tasks["s1"].total(), 1050);
        assert!(!s.l.tasks.contains_key("c1"));
        let n = home.join("sessions/p2/s2/session.v4.jsonl.zstd");
        write_zst(&n, &[r#"{"type":"session","id":"s2","cwd":"C:\\work\\notes-site"}"#.to_string(), usage_line(now - 400, "m4", "deepseek-flash", 1, 0, 1)]);
        s.scan(now, &mut |_| {});
        assert_eq!(s.l.tasks["s2"].project, "notes-site");
        let snap = s.snapshot("ready", None, 0, now);
        assert!(snap.days.last().unwrap().cost.unwrap() > 0.0);
        assert!(!snap.key_saved && snap.balance.is_none());
    }
}
