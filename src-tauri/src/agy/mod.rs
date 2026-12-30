//! Antigravity 用量：增量扫描 `~/.gemini/antigravity{,-cli}/brain/<会话>/.system_generated/logs/transcript.jsonl`
//! 每一步的 token（只取 created_at、step_index、model 和三个 token 数，不读正文）；额度见 quota.rs。
//! 口径（与 M0 探测一致）：按 会话 id + step_index 去重；input_tokens 已不含缓存读取。

pub mod pricing;
pub mod quota;
mod workspace;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::common::days::day_key;
use crate::common::import;
use crate::common::ledger::{task_rows, DayLedger, Dup, FilePos, QuotaCache, TaskRef, TaskRow};
use crate::common::reader::{scan_lines, Throttle};
use crate::common::service::{ScanOutcome, Source};
use crate::common::snapshot::{day_views, Cumulative, PlatformSnapshot, QuotaState};
use crate::common::tok::Tok;
use crate::common::{walk_files, FileInfo};

/// 打开面板、手动刷新时，至少隔这么久才再问一次本机服务。
const QUOTA_MIN_INTERVAL_MS: i64 = 30_000;

pub fn homes() -> Vec<(PathBuf, &'static str)> {
    let Some(h) = dirs::home_dir() else { return Vec::new() };
    let g = h.join(".gemini");
    vec![(g.join("antigravity"), "app:"), (g.join("antigravity-cli"), "cli:")]
}

pub fn list_files(homes: &[(PathBuf, &'static str)]) -> Vec<FileInfo> {
    let mut out = Vec::new();
    for (h, tag) in homes {
        let brain = h.join("brain");
        walk_files(&brain, &brain, tag, &|n: &str| n == "transcript.jsonl", &mut out, 0);
    }
    out
}

/// 键里的第一段就是会话 id（brain/<cid>/…）
fn conversation_id(key: &str) -> &str {
    let rest = key.split_once(':').map_or(key, |(_, r)| r);
    rest.split('/').next().unwrap_or(rest)
}

#[derive(Deserialize)]
struct Step {
    created_at: Option<String>,
    step_index: Option<i64>,
    model: Option<String>,
    input_tokens: Option<u64>,
    cache_read_tokens: Option<u64>,
    output_tokens: Option<u64>,
}

fn any_line(_: &[u8]) -> bool {
    true
}

fn has_tokens(line: &[u8]) -> bool {
    line.windows(15).any(|w| w == br#""output_tokens""#) || line.windows(14).any(|w| w == br#""input_tokens""#)
}

/// 读一个 transcript 文件从 `start` 起（最多到 `limit_end`）的部分，记进账本 `l`。返回下次接着读的位置。
fn read_file(l: &mut DayLedger, th: &mut Throttle, f: &FileInfo, start: u64, limit_end: Option<u64>) -> std::io::Result<u64> {
    let cid = conversation_id(&f.key).to_string();
    let want = limit_end.map(|e| e.saturating_sub(start));
    if want == Some(0) {
        return Ok(start);
    }
    scan_lines(&f.path, start, want, th, any_line, |_, line| {
            if !has_tokens(line) {
                return true;
            }
            let Ok(s) = serde_json::from_slice::<Step>(line) else { return true };
            let Some(ts) = s.created_at.as_deref().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).map(|d| d.timestamp_millis()) else {
                return true;
            };
            let tok = Tok { inp: s.input_tokens.unwrap_or(0), cr: s.cache_read_tokens.unwrap_or(0), cache_missing: crate::common::tok::cache_mask(s.cache_read_tokens, None), out: s.output_tokens.unwrap_or(0), ..Default::default() };
            let key = match s.step_index {
                Some(i) => format!("{cid}:{i}"),
                None => format!("{cid}:{}", s.created_at.as_deref().unwrap_or("")),
            };
            let model = s.model.unwrap_or_default();
            let day = day_key(ts);
            // 子 agent 对话（索引库里查到过父对话）的用量直接记到主对话
            let tid = l.task_root(&cid);
            l.add(Some(key), ts, &model, tok, Dup::First, Some(TaskRef { id: &tid, project: "" }), |d| pricing::cost_usd(&model, d, &day));
            true
    })
}

pub struct AgySource {
    homes: Vec<(PathBuf, &'static str)>,
    pub l: DayLedger,
    path: PathBuf,
    th: Throttle,
    finder: quota::Finder,
    quota_state: QuotaState,
    /// 对话索引库上次读时的修改时间（只在有没查过的对话时才读，见 sync_index）
    ws_seen: HashMap<PathBuf, i64>,
    /// 已经在索引库里查过的对话
    ws_checked: HashSet<String>,
}

impl AgySource {
    pub fn new(ledger_path: PathBuf) -> Self {
        let l = DayLedger::load(&ledger_path);
        Self { homes: homes(), l, path: ledger_path, th: Throttle::new(20.0), finder: quota::Finder::default(), quota_state: "loading", ws_seen: HashMap::new(), ws_checked: HashSet::new() }
    }

    #[cfg(test)]
    fn with_homes(homes: Vec<(PathBuf, &'static str)>) -> Self {
        Self { homes, l: DayLedger::new(), path: PathBuf::new(), th: Throttle::unlimited(), finder: quota::Finder::default(), quota_state: "loading", ws_seen: HashMap::new(), ws_checked: HashSet::new() }
    }

    fn quota_throttled(&self, now: i64) -> bool {
        self.l.quota.as_ref().is_some_and(|q| {
            (0..QUOTA_MIN_INTERVAL_MS).contains(&now.saturating_sub(q.last_attempt_ms))
        })
    }

    fn record_quota(&mut self, now: i64, result: quota::Fetch) {
        let q = self.l.quota.get_or_insert_with(QuotaCache::default);
        q.last_attempt_ms = now;
        self.quota_state = match result {
            quota::Fetch::Ok(limits, plan) if !limits.is_empty() => {
                q.limits = limits;
                q.plan = plan;
                q.observed_ms = now;
                "ok"
            }
            quota::Fetch::NotRunning => "not-running",
            quota::Fetch::NoToken => "unsupported",
            quota::Fetch::Login => {
                // 登录已失效，重启后也不能把旧账号的读数当成当前账号的缓存。
                *q = QuotaCache { last_attempt_ms: now, ..Default::default() };
                "login"
            }
            quota::Fetch::Error | quota::Fetch::Ok(..) => "error",
        };
    }

    pub fn build(&self, status: &str, scanned_at: Option<i64>, failed: usize, now: i64) -> PlatformSnapshot {
        let q = self.l.quota.as_ref().filter(|q| q.observed_ms > 0 && !q.limits.is_empty());
        // 冷启动到首次查询之间只知道上次读数。loading 会被菜单栏当作可用新值。
        let quota_state = if self.quota_state == "loading" && q.is_some() { "waiting" } else { self.quota_state };
        let cov = self.l.coverage_start.as_deref();
        PlatformSnapshot {
            platform: "agy",
            status: status.into(),
            home_label: "~/.gemini/antigravity".into(),
            progress: None,
            scanned_at_ms: scanned_at,
            failed_files: failed,
            quota_state,
            quota_observed_ms: q.map(|q| q.observed_ms),
            limits: q.map(|q| q.limits.clone()).unwrap_or_default(),
            plan: q.and_then(|q| q.plan.clone()),
            credits: None,
            unlimited_credits: false,
            balance: None,
            key_saved: false,
            key_source: None,
            latest_model: self.l.latest_model.clone(),
            coverage_start: cov.map(String::from),
            today: day_key(now),
            days: day_views(&self.l.days, cov, now),
            cumulative: self.l.cumulative().map(|(tok, since_ms)| Cumulative { tok, since_ms, threads: 0 }),
            price_checked_at: pricing::PRICE_CHECKED_AT.into(),
        }
    }

    fn ingest(&mut self, f: &FileInfo) -> std::io::Result<bool> {
        let mut pos = match self.l.files.get(&f.key) {
            Some(p) if p.size == f.size && p.mtime_ms == f.mtime_ms => return Ok(false),
            Some(p) if f.size < p.offset => FilePos::default(),
            Some(p) => p.clone(),
            None => FilePos::default(),
        };
        let end = read_file(&mut self.l, &mut self.th, f, pos.offset, None)?;
        pos.offset = end;
        pos.size = f.size;
        pos.mtime_ms = f.mtime_ms;
        self.l.files.insert(f.key.clone(), pos);
        Ok(true)
    }

    /// M3 之前的账本没有任务明细：把现存记录从头读一遍（每个文件只读到主账本已读的位置），整个替换任务表。只做一次。
    /// 新出现的对话去对话索引库查一次：工作区文件夹名（项目名）、父对话（子 agent 对话并进主对话）。
    /// 只在"有没查过的对话"且"索引库改过"时才读；索引库改动晚于对话最后活动、仍查不到的，记为查过不再查
    fn sync_index(&mut self) -> bool {
        let mut changed = self.l.merge_child_tasks();
        let need: Vec<String> = self.l.tasks.keys().filter(|k| !self.ws_checked.contains(*k)).cloned().collect();
        if need.is_empty() {
            return changed;
        }
        let mut newest = 0;
        for (h, _) in &self.homes {
            let db = h.join("conversation_summaries.db");
            let Some(mt) = std::fs::metadata(&db).ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64) else { continue };
            newest = newest.max(mt);
            if self.ws_seen.get(&db) == Some(&mt) {
                continue;
            }
            self.ws_seen.insert(db.clone(), mt);
            let rows = workspace::index(&db);
            for k in &need {
                let Some(row) = rows.get(k) else { continue };
                self.ws_checked.insert(k.clone());
                if let (Some(n), Some(t)) = (&row.folder, self.l.tasks.get_mut(k)) {
                    if t.project.is_empty() {
                        t.project = n.clone();
                        changed = true;
                    }
                }
                if let Some(p) = &row.parent {
                    self.l.task_parent.insert(k.clone(), p.clone());
                    changed = true;
                }
            }
        }
        for k in need {
            if self.l.tasks.get(&k).is_some_and(|t| t.last_ms < newest) {
                self.ws_checked.insert(k);
            }
        }
        changed |= self.l.merge_child_tasks();
        changed
    }

    fn rebuild_tasks(&mut self, files: &[FileInfo]) {
        let mut fresh = DayLedger::new();
        for f in files {
            if let Some(end) = self.l.files.get(&f.key).map(|p| p.offset) {
                let _ = read_file(&mut fresh, &mut self.th, f, 0, Some(end));
            }
        }
        self.l.tasks = fresh.tasks;
    }


    fn import_once(&mut self, files: &[FileInfo], now: i64) -> bool {
        if self.l.imported.is_some() {
            return false;
        }
        let Some(p) = std::env::var_os(import::IMPORT_ENV) else { return false };
        let Some(rows) = import::read_rows(Path::new(&p), "antigravity") else { return false };
        let trusted = files.iter().map(|f| f.mtime_ms).min().map(day_key);
        import::merge(&mut self.l.days, &mut self.l.coverage_start, &rows, trusted.as_deref(), &day_key(now), |m, t, d| pricing::cost_usd(m, t, d));
        self.l.imported = Some(day_key(now));
        true
    }
}

impl Source for AgySource {
    fn id(&self) -> &'static str {
        "agy"
    }

    fn scan(&mut self, now: i64, _emit: &mut dyn FnMut(PlatformSnapshot)) -> ScanOutcome {
        let mut files = list_files(&self.homes);
        if files.is_empty() {
            return ScanOutcome { found: false, changed: false, failed_files: 0, more: false };
        }
        files.sort_by_key(|f| f.mtime_ms);
        let mut changed = false;
        let first = self.l.coverage_start.is_none();
        if first {
            // 文件很小（全部十几 MB），首次直接全读；起点 = 最早一步的日期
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
        changed |= self.import_once(&files, now);
        changed |= self.l.freeze(now);
        // 任务明细：首次运行时已经边读边记；M3 之前的账本补读一次
        if self.l.rebuilt.is_none() {
            if !first {
                self.rebuild_tasks(&files);
            }
            self.l.rebuilt = Some(day_key(now));
            changed = true;
        }
        changed |= self.sync_index();
        ScanOutcome { found: true, changed, failed_files: failed, more: false }
    }

    fn snapshot(&self, status: &str, scanned_at: Option<i64>, failed: usize, now: i64) -> PlatformSnapshot {
        self.build(status, scanned_at, failed, now)
    }

    fn save(&mut self) {
        let _ = self.l.save(&self.path);
    }

    fn tasks(&self) -> Vec<TaskRow> {
        task_rows("agy", &self.l.tasks)
    }

    fn poll_quota(&mut self, now: i64, force: bool) -> bool {
        if !force && self.quota_throttled(now) {
            return false;
        }
        let result = self.finder.fetch();
        self.record_quota(now, result);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{SecondsFormat, TimeZone, Utc};
    use std::io::Write;

    fn sample_quota(used: f64, now: i64) -> quota::Fetch {
        let limit = crate::common::snapshot::Limit {
            id: "weekly".into(), label: "本周".into(), used_percent: used,
            window_minutes: Some(10080), resets_at_ms: Some(now + 3_600_000),
        };
        quota::Fetch::Ok(vec![limit], Some("Sample".into()))
    }

    #[test]
    fn menu_requires_fresh_quota_but_not_a_usage_file() {
        let now = 1_760_000_000_000;
        let mut src = AgySource::with_homes(Vec::new());
        src.record_quota(now, sample_quota(31.0, now));
        let mut s = src.snapshot("missing", None, 0, now);
        assert_eq!(s.menu_remaining(false, now), Some(69));
        s.platform = "codex";
        assert_eq!(s.menu_remaining(false, now), None);
        s.platform = "agy";
        s.quota_observed_ms = None;
        assert_eq!(s.menu_remaining(false, now), None);
        assert_eq!(src.snapshot("off", None, 0, now).menu_remaining(false, now), None);
        for state in ["loading", "waiting", "not-running", "unsupported", "error", "off"] {
            let mut stale = src.snapshot("ready", None, 0, now);
            stale.quota_state = state;
            assert_eq!(stale.menu_remaining(false, now + 86_400_000), None);
        }
    }

    #[test]
    fn cached_quota_in_a_new_process_without_usage_files() {
        const READER: &str = "FULLBAR_TEST_AGY_READER";
        let yesterday = 1_760_000_000_000;
        let today = yesterday + 86_400_000;
        if std::env::var_os(READER).is_some() {
            // 子进程只读临时账本，不扫描用户目录，也不连接本机服务。
            let mut src = AgySource::new(PathBuf::from("sample-ledger.json"));
            assert_eq!(src.snapshot("starting", None, 0, today).quota_state, "waiting");
            src.record_quota(today, quota::Fetch::NotRunning);
            let s = src.snapshot("missing", None, 0, today);
            assert_eq!(s.quota_observed_ms, Some(yesterday));
            assert_eq!(s.limits[0].used_percent, 31.0);
            assert_eq!(s.menu_remaining(false, today), None);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut src = AgySource::new(dir.path().join("sample-ledger.json"));
        src.record_quota(yesterday, sample_quota(31.0, yesterday));
        src.save();
        drop(src);
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap()])
            .env(READER, "1")
            .current_dir(dir.path())
            .output().unwrap();
        let report = String::from_utf8_lossy(&result.stdout);
        assert!(result.status.success() && report.contains("1 passed"), "{report}");
    }

    #[test]
    fn last_quota_survives_restart_and_failed_attempts_until_new_reading() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample-ledger.json");
        let yesterday = 1_760_000_000_000;
        let today = yesterday + 86_400_000;
        let mut src = AgySource::new(path.clone());
        src.record_quota(yesterday, sample_quota(31.0, yesterday));
        src.save();
        let mut src = AgySource::new(path.clone());
        assert_eq!(src.snapshot("starting", None, 0, today).quota_state, "waiting");
        for response in [quota::Fetch::NotRunning, quota::Fetch::Error, quota::Fetch::NoToken] {
            src.record_quota(today, response);
            let mut snap = src.snapshot("ready", None, 0, today);
            assert_eq!(snap.limits[0].used_percent, 31.0);
            assert_eq!(snap.quota_observed_ms, Some(yesterday));
            assert!(!matches!(snap.quota_state, "ok" | "loading"));
            let grants: crate::common::consent::Consent = serde_json::from_str(r#"{"agy":true,"agyQuota":false}"#).unwrap();
            grants.apply(&mut snap);
            assert!(snap.limits.is_empty() && snap.plan.is_none() && snap.quota_observed_ms.is_none());
        }
        src.save();
        let mut src = AgySource::new(path);
        assert!(src.quota_throttled(today + 1));
        assert!(!src.quota_throttled(today + QUOTA_MIN_INTERVAL_MS));
        assert!(!src.quota_throttled(yesterday));
        assert_eq!(src.snapshot("starting", None, 0, today).limits[0].used_percent, 31.0);
        src.record_quota(today, sample_quota(100.0, today));
        let live = src.snapshot("ready", None, 0, today);
        assert_eq!((live.quota_state, live.quota_observed_ms, live.limits[0].used_percent), ("ok", Some(today), 100.0));
    }

    #[test]
    fn missing_observation_or_signed_out_does_not_reveal_cached_account() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample-ledger.json");
        let now = 1_760_000_000_000;
        let mut src = AgySource::new(path.clone());
        src.record_quota(now, quota::Fetch::NotRunning);
        assert!(src.snapshot("ready", None, 0, now).limits.is_empty());
        src.record_quota(now, sample_quota(31.0, now));
        src.record_quota(now + 1, quota::Fetch::Login);
        assert_eq!(src.snapshot("ready", None, 0, now).quota_state, "login");
        src.save();
        let restart = AgySource::new(path).snapshot("starting", None, 0, now + 2);
        assert!(restart.limits.is_empty() && restart.plan.is_none() && restart.quota_observed_ms.is_none());
    }

    fn step(ms: i64, i: i64, model: &str, inp: u64, cr: u64, out: u64) -> String {
        format!(
            r#"{{"type":"PLANNER_RESPONSE","status":"DONE","step_index":{i},"created_at":"{}","model":"{model}","content":"synthetic","input_tokens":{inp},"cache_read_tokens":{cr},"output_tokens":{out}}}"#,
            Utc.timestamp_millis_opt(ms).unwrap().to_rfc3339_opts(SecondsFormat::Millis, true)
        )
    }

    #[test]
    fn counts_each_step_once_per_conversation() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("antigravity");
        let now = Utc::now().timestamp_millis();
        let p = home.join("brain/c-111/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let mut f = std::fs::File::create(&p).unwrap();
        for l in [step(now - 5000, 1, "gemini-4-neon-high", 100, 900, 10), step(now - 4000, 1, "gemini-4-neon-high", 100, 900, 10), step(now - 3000, 2, "", 5, 0, 5)] {
            writeln!(f, "{l}").unwrap();
        }
        writeln!(f, r#"{{"type":"USER_INPUT","content":"synthetic question"}}"#).unwrap();
        drop(f);
        // 另一个会话同样的步骤号不算重复
        let q = home.join("brain/c-222/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(q.parent().unwrap()).unwrap();
        std::fs::write(&q, format!("{}\n", step(now - 2000, 1, "gemini-4-neon-high", 1, 1, 1))).unwrap();
        // c-333 是 c-111 派出的子 agent 对话：用量算进 c-111
        let k = home.join("brain/c-333/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(k.parent().unwrap()).unwrap();
        std::fs::write(&k, format!("{}\n", step(now - 1500, 1, "gemini-4-neon-high", 2, 0, 2))).unwrap();
        // 对话索引库：c-111 有工作区，c-222 没有，c-333 的父对话是 c-111
        {
            let c = rusqlite::Connection::open(home.join("conversation_summaries.db")).unwrap();
            c.execute_batch(
                "CREATE TABLE conversation_summaries (conversation_id TEXT, title TEXT, workspace_uris TEXT, parent_conversation_id TEXT);
                 INSERT INTO conversation_summaries VALUES ('c-111', 't', '[\"file:///c%3A/work/demo-app\"]', '');
                 INSERT INTO conversation_summaries VALUES ('c-222', 't', '', '');
                 INSERT INTO conversation_summaries VALUES ('c-333', 't', '[\"file:///c%3A/work/demo-app\"]', 'c-111');",
            )
            .unwrap();
        }
        let mut s = AgySource::with_homes(vec![(home, "app:")]);
        let out = s.scan(now, &mut |_| {});
        assert!(out.found);
        assert_eq!(s.l.tasks["c-111"].project, "demo-app");
        assert_eq!(s.l.tasks["c-222"].project, "");
        let total: u64 = s.l.days.values().flat_map(|m| m.values()).map(|d| d.tok.total()).sum();
        assert_eq!(total, 1010 + 10 + 3 + 4);
        let snap = s.snapshot("ready", None, 0, now);
        assert_eq!(snap.latest_model.as_deref(), Some("gemini-4-neon-high"));
        assert!(snap.limits.is_empty());
        // 任务：一个对话一个任务，子 agent 对话并进主对话；首次运行边读边记，不用再补读
        assert_eq!(s.l.tasks["c-111"].total(), 1020 + 4);
        assert_eq!(s.l.tasks["c-222"].total(), 3);
        assert!(!s.l.tasks.contains_key("c-333"));
        // 子对话之后再有用量：直接记到主对话
        let mut f = std::fs::OpenOptions::new().append(true).open(&k).unwrap();
        writeln!(f, "{}", step(now - 1200, 2, "gemini-4-neon-high", 1, 0, 1)).unwrap();
        drop(f);
        s.scan(now, &mut |_| {});
        assert_eq!(s.l.tasks["c-111"].total(), 1020 + 4 + 2);
        assert!(!s.l.tasks.contains_key("c-333"));
        assert!(s.l.rebuilt.is_some());
        // M3 之前的账本（没有任务明细）：补读一次，结果和边读边记的一样；之后追加的照常记进任务
        let before = s.l.tasks.clone();
        s.l.tasks.clear();
        s.l.rebuilt = None;
        let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        writeln!(f, "{}", step(now - 1000, 3, "gemini-4-neon-high", 7, 0, 0)).unwrap();
        drop(f);
        s.scan(now, &mut |_| {});
        assert_eq!(s.l.tasks["c-111"].total(), before["c-111"].total() + 7);
        assert_eq!(s.l.tasks["c-222"].total(), 3);
        let total2: u64 = s.l.days.values().flat_map(|m| m.values()).map(|d| d.tok.total()).sum();
        assert_eq!(total2, s.l.tasks.values().map(|t| t.total()).sum::<u64>());
    }
}
