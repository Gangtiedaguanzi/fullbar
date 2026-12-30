//! Claude Code 用量：增量扫描 `projects/**/*.jsonl` 里 assistant 行的 usage（只取元数据：时间、模型、
//! message.id、requestId、token 数；不读、不存正文），记进 App 自己的逐日账本；额度见 quota.rs。
//!
//! 口径（与 M0 探测一致）：按 message.id + requestId 去重，流式输出的重复行各字段取最大；跳过 `<synthetic>`；
//! 未缓存输入 = input_tokens，缓存写入 = cache_creation_input_tokens，缓存读取 = cache_read_input_tokens。
//! 不打开 `~/.claude.json`。

mod backfill;
pub mod connect;
pub mod pricing;
pub mod quota;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::Deserialize;

use crate::common::days::{day_key, Days};
use crate::common::import;
use crate::common::ledger::{folder_name, task_rows, DayLedger, Dup, FilePos, QuotaCache, TaskRef, TaskRow};
use crate::common::reader::{scan_lines_head, Throttle};
use crate::common::service::{ScanOutcome, Source};
use crate::common::snapshot::{day_views, Cumulative, PlatformSnapshot, QuotaState};
use crate::common::tok::Tok;
use crate::common::{walk_files, FileInfo};

use backfill::Backfill;

/// 全量补读每批最多读这么多（20 MB/s 限速下约 13 秒），批与批之间处理额度请求、推进度
const BACKFILL_STEP_BYTES: u64 = 256 << 20;
/// 额度接口最多每 10 分钟一次
const QUOTA_MIN_INTERVAL_MS: i64 = 10 * 60_000;
/// 上次是连不上（不是被限频）：隔 1 分钟就可以再试。合盖唤醒后网络还没好时取失败，不用干等 10 分钟
const QUOTA_RETRY_MS: i64 = 60_000;
/// 后台续期（跑一次 `claude --init-only`）最多每 30 分钟试一次。默认关（12-05 用户定）：令牌过期时显示上次的额度，
/// 过了重置时间按已重置算；用户用一次 Claude Code，它自己就续上了。只有设置里打开才在后台续。
const RENEW_MIN_INTERVAL_MS: i64 = 30 * 60_000;

/// 数据目录：`$CLAUDE_CONFIG_DIR`（可逗号分隔多个），否则 `~/.claude` 和 `~/.config/claude`
pub fn roots() -> Vec<PathBuf> {
    if let Some(d) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        let v: Vec<PathBuf> = d.to_string_lossy().split(',').map(|s| PathBuf::from(s.trim())).filter(|p| p.is_absolute()).collect();
        if !v.is_empty() {
            return v;
        }
    }
    let Some(h) = dirs::home_dir() else { return Vec::new() };
    vec![h.join(".claude"), h.join(".config").join("claude")]
}

pub fn list_files(roots: &[PathBuf]) -> Vec<FileInfo> {
    let mut out = Vec::new();
    for (i, r) in roots.iter().enumerate() {
        let projects = r.join("projects");
        walk_files(&projects, &projects, &format!("{i}:"), &|n: &str| n.ends_with(".jsonl"), &mut out, 0);
    }
    out
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    ty: Option<String>,
    timestamp: Option<String>,
    #[serde(rename = "requestId")]
    request_id: Option<String>,
    uuid: Option<String>,
    #[serde(rename = "sessionId")]
    session_id: Option<String>,
    cwd: Option<String>,
    message: Option<Msg>,
}

#[derive(Deserialize)]
struct Msg {
    id: Option<String>,
    model: Option<String>,
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Usage {
    input_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_creation: Option<CacheCreation>,
}

#[derive(Deserialize)]
struct CacheCreation {
    ephemeral_1h_input_tokens: Option<u64>,
}

pub struct Event {
    pub key: Option<String>,
    pub ts_ms: i64,
    pub model: String,
    pub tok: Tok,
    /// 缓存写入里 1 小时缓存的比例
    pub cw_1h: f64,
    /// 会话 id（子 agent 文件里是父会话的 id，所以子 agent 的用量算进父任务）
    pub task: Option<String>,
    /// 工作目录（只取最后一段当项目名）
    pub cwd: Option<String>,
}

/// 行首 1 KB 里有 `"role":"assistant"` 才整行读（实测都在前 300 字节内）；用户行、工具结果整行跳过
pub fn interesting(head: &[u8]) -> bool {
    head.windows(18).any(|w| w == br#""role":"assistant""#)
}

pub fn parse(line: &[u8]) -> Option<Event> {
    let l: Line = serde_json::from_slice(line).ok()?;
    if l.ty.as_deref() != Some("assistant") {
        return None;
    }
    let m = l.message?;
    let u = m.usage?;
    let model = m.model.unwrap_or_default();
    if model == "<synthetic>" {
        return None;
    }
    let ts_ms = chrono::DateTime::parse_from_rfc3339(l.timestamp.as_deref()?).ok()?.timestamp_millis();
    let cw = u.cache_creation_input_tokens.unwrap_or(0);
    let cw1 = u.cache_creation.and_then(|c| c.ephemeral_1h_input_tokens).unwrap_or(0);
    let key = match (m.id, l.request_id) {
        (Some(id), Some(r)) => Some(format!("{id}:{r}")),
        (Some(id), None) => Some(id),
        (None, _) => l.uuid,
    };
    Some(Event {
        key,
        ts_ms,
        model,
        tok: Tok { inp: u.input_tokens.unwrap_or(0), cw, cr: u.cache_read_input_tokens.unwrap_or(0), cache_missing: crate::common::tok::cache_mask(u.cache_read_input_tokens, u.cache_creation_input_tokens), out: u.output_tokens.unwrap_or(0), rsn: 0 },
        cw_1h: if cw > 0 { cw1.min(cw) as f64 / cw as f64 } else { 0.0 },
        task: l.session_id,
        cwd: l.cwd,
    })
}

pub struct ClaudeSource {
    roots: Vec<PathBuf>,
    pub l: DayLedger,
    path: PathBuf,
    th: Throttle,
    label: String,
    quota_state: QuotaState,
    /// 只显示本次运行中确认过的套餐，手动读取的结果不写进账本。
    live_plan: Option<String>,
    /// 上次取额度是连不上（可以早点重试），见 QUOTA_RETRY_MS
    quota_retry_soon: bool,
    /// 上次尝试续期的时间（只在内存里）
    last_renew_ms: i64,
    /// 设置里的"后台续期"开关
    renew_on: Arc<AtomicBool>,
    /// 正在进行的全量补读（只在内存里；中途退出下次从头读）
    bf: Option<Backfill>,
    step_bytes: u64,
}

impl ClaudeSource {
    pub fn new(ledger_path: PathBuf, renew_on: Arc<AtomicBool>) -> Self {
        let l = DayLedger::load(&ledger_path);
        let label = if std::env::var_os("CLAUDE_CONFIG_DIR").is_some() { "$CLAUDE_CONFIG_DIR".into() } else { "~/.claude".into() };
        // Mac 的登录在钥匙串里，只看登录文件会一启动就显示"未登录"
        let quota_state = "loading";
        Self { roots: roots(), l, path: ledger_path, th: Throttle::new(20.0), label, quota_state, live_plan: None, quota_retry_soon: false, last_renew_ms: 0, renew_on, bf: None, step_bytes: BACKFILL_STEP_BYTES }
    }

    #[cfg(test)]
    fn with_roots(roots: Vec<PathBuf>) -> Self {
        Self { roots, l: DayLedger::new(), path: PathBuf::new(), th: Throttle::unlimited(), label: "~/.claude".into(), quota_state: "loading", live_plan: None, quota_retry_soon: false, last_renew_ms: 0, renew_on: Arc::new(AtomicBool::new(false)), bf: None, step_bytes: BACKFILL_STEP_BYTES }
    }

    pub fn build(&self, status: &str, scanned_at: Option<i64>, failed: usize, now: i64) -> PlatformSnapshot {
        let q = self.l.quota.as_ref();
        // 补读进度按字节算（MB），界面在平台页"累计"格、胶囊、总览卡、任务页显示百分比
        let progress = self.bf.as_ref().map(Backfill::progress);
        // 账本还是空的（首次运行）：显示补读里已经读完的日子；否则照旧显示账本
        let partial: Option<(Days, Option<String>)> = match &self.bf {
            Some(b) if self.l.coverage_start.is_none() => {
                let d = b.days();
                let cov = b.complete_from().or_else(|| d.keys().next().cloned());
                Some((d, cov))
            }
            _ => None,
        };
        let (days, cov) = match &partial {
            Some((d, c)) => (d, c.as_deref()),
            None => (&self.l.days, self.l.coverage_start.as_deref()),
        };
        let cumulative = cov.map(|c| {
            let mut t = Tok::default();
            for m in days.values().flat_map(|m| m.values()) {
                t.add(&m.tok);
            }
            Cumulative { tok: t, since_ms: crate::common::days::day_start_ms(c).unwrap_or(0), threads: 0 }
        });
        PlatformSnapshot {
            platform: "claude",
            status: status.into(),
            home_label: self.label.clone(),
            progress,
            scanned_at_ms: scanned_at,
            failed_files: failed,
            quota_state: self.quota_state,
            quota_observed_ms: q.map(|q| q.observed_ms).filter(|&t| t > 0),
            limits: q.map(|q| q.limits.clone()).unwrap_or_default(),
            plan: self.live_plan.clone(),
            credits: None,
            unlimited_credits: false,
            balance: None,
            key_saved: false,
        key_source: None,
            latest_model: self.l.latest_model.clone(),
            coverage_start: cov.map(String::from),
            today: day_key(now),
            days: day_views(days, cov, now),
            cumulative,
            price_checked_at: pricing::PRICE_CHECKED_AT.into(),
        }
    }

    fn ingest(&mut self, f: &FileInfo) -> std::io::Result<bool> {
        let mut pos = match self.l.files.get(&f.key) {
            Some(p) if p.size == f.size && p.mtime_ms == f.mtime_ms => return Ok(false),
            // 文件变小了：被重写，从头读（去重和冻结保证不重复计）
            Some(p) if f.size < p.offset => FilePos::default(),
            Some(p) => p.clone(),
            None => FilePos::default(),
        };
        let l = &mut self.l;
        let end = scan_lines_head(&f.path, pos.offset, None, &mut self.th, 1024, interesting, |_, line| {
            if let Some(e) = parse(line) {
                let cw_1h = e.cw_1h;
                let m = e.model.clone();
                let project = e.cwd.as_deref().map(folder_name).unwrap_or_default();
                let task = e.task.as_deref().map(|id| TaskRef { id, project: &project });
                l.add(e.key, e.ts_ms, &e.model, e.tok, Dup::Max, task, |d| pricing::cost_usd(&m, d, cw_1h, true));
            }
            true
        })?;
        pos.offset = end;
        pos.size = f.size;
        pos.mtime_ms = f.mtime_ms;
        self.l.files.insert(f.key.clone(), pos);
        Ok(true)
    }

    fn import_once(&mut self, files: &[FileInfo], now: i64) -> bool {
        if self.l.imported.is_some() {
            return false;
        }
        let Some(p) = std::env::var_os(import::IMPORT_ENV) else { return false };
        let Some(rows) = import::read_rows(Path::new(&p), "claude") else { return false };
        let trusted = files.iter().map(|f| f.mtime_ms).min().map(day_key);
        import::merge(&mut self.l.days, &mut self.l.coverage_start, &rows, trusted.as_deref(), &day_key(now), |m, t, _| pricing::cost_usd(m, t, 0.0, false));
        self.l.imported = Some(day_key(now));
        true
    }
}

impl ClaudeSource {
    fn set_local_plan(&mut self, plan: Option<String>) -> bool {
        self.live_plan = plan;
        if self.live_plan.is_some() && matches!(self.quota_state, "login" | "loading") {
            self.quota_state = "waiting";
        }
        let Some(q) = self.l.quota.as_mut() else { return false };
        // 旧额度不能挂在新套餐下。保留请求时间，防止换套餐绕过接口限频。
        if q.plan != self.live_plan && (q.plan.is_some() || !q.limits.is_empty()) {
            q.plan = None;
            q.limits.clear();
            q.observed_ms = 0;
            self.quota_state = "waiting";
            return true;
        }
        false
    }

    fn apply_quota(&mut self, now: i64, (result, plan): (quota::Fetch, Option<String>)) {
        self.set_local_plan(plan);
        let q = self.l.quota.get_or_insert_with(QuotaCache::default);
        if !matches!(result, quota::Fetch::Login) {
            q.last_attempt_ms = now;
        }
        self.quota_retry_soon = matches!(result, quota::Fetch::Error);
        match result {
            quota::Fetch::Ok(limits) => {
                q.limits = limits;
                q.plan = self.live_plan.clone();
                q.observed_ms = now;
                self.quota_state = "ok";
            }
            quota::Fetch::Login => {
                q.limits.clear();
                q.observed_ms = 0;
                self.quota_state = "login";
            }
            quota::Fetch::Expired => self.quota_state = "expired",
            quota::Fetch::Error | quota::Fetch::RateLimited => self.quota_state = "error",
        }
    }
}

impl Source for ClaudeSource {
    fn id(&self) -> &'static str {
        "claude"
    }

    fn quota_enabled_at_start(&mut self) {
        self.quota_state = if !quota::has_login() { "login" }
            else if self.l.quota.as_ref().is_some_and(|q| !q.limits.is_empty()) { "ok" }
            else if self.l.quota.as_ref().is_some_and(|q| q.last_attempt_ms > 0) { "waiting" }
            else { "loading" };
    }

    fn scan(&mut self, now: i64, _emit: &mut dyn FnMut(PlatformSnapshot)) -> ScanOutcome {
        let mut files = list_files(&self.roots);
        if files.is_empty() && self.bf.is_none() {
            return ScanOutcome { found: false, changed: false, failed_files: 0, more: false };
        }
        let mut changed = false;
        // 首次运行，或 M3 之前按 2 GB 上限读的账本：全量补读一次，分批进行
        if self.l.rebuilt.is_none() {
            let bf = self.bf.get_or_insert_with(|| Backfill::new(files.clone()));
            bf.step(&mut self.th, self.step_bytes);
            if !bf.is_done() {
                return ScanOutcome { found: true, changed: false, failed_files: 0, more: true };
            }
            if let Some(bf) = self.bf.take() {
                bf.finish(&mut self.l, now);
                changed = true;
            }
        }
        // 增量：只读新写的部分（补读刚结束时，补上读的过程中新写的）
        files.sort_by_key(|f| f.mtime_ms);
        let mut failed = 0;
        for f in &files {
            match self.ingest(f) {
                Ok(true) => {
                    changed = true;
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Ok(false) => {}
                Err(_) => failed += 1,
            }
        }
        changed |= self.import_once(&files, now);
        changed |= self.l.freeze(now);
        ScanOutcome { found: true, changed, failed_files: failed, more: false }
    }

    fn snapshot(&self, status: &str, scanned_at: Option<i64>, failed: usize, now: i64) -> PlatformSnapshot {
        self.build(status, scanned_at, failed, now)
    }

    fn save(&mut self) {
        let _ = self.l.save(&self.path);
    }

    fn tasks(&self) -> Vec<TaskRow> {
        task_rows("claude", &self.l.tasks)
    }

    fn refresh_plan(&mut self) -> bool {
        self.set_local_plan(quota::local_plan())
    }

    fn poll_quota(&mut self, now: i64, force: bool) -> bool {
        let q = self.l.quota.get_or_insert_with(QuotaCache::default);
        // 清除旧套餐的额度后，即使重启又回到 loading，也要遵守上一次联网的限频。
        let min_gap = if self.quota_retry_soon { QUOTA_RETRY_MS } else { QUOTA_MIN_INTERVAL_MS };
        if !force && q.last_attempt_ms > 0 && now.saturating_sub(q.last_attempt_ms) < min_gap {
            return false;
        }
        // 令牌快过期就先让 Claude Code 自己续期；请求时才发现过期 / 401，再试一次（都受 30 分钟限频）
        let mut may_renew = self.renew_on.load(Ordering::SeqCst) && now - self.last_renew_ms >= RENEW_MIN_INTERVAL_MS;
        if may_renew && quota::expires_soon(now) {
            self.last_renew_ms = now;
            may_renew = false;
            quota::renew(now);
        }
        let mut r = quota::fetch(now);
        if may_renew && matches!(r.0, quota::Fetch::Expired) {
            self.last_renew_ms = now;
            if quota::renew(now) {
                r = quota::fetch(now);
            }
        }
        self.apply_quota(now, r);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{SecondsFormat, TimeZone, Utc};
    use std::io::Write;

    #[test]
    fn changed_plan_invalidates_old_limits_even_if_network_is_unavailable() {
        for outcome in [quota::Fetch::Error, quota::Fetch::RateLimited, quota::Fetch::Expired] {
            let mut s = ClaudeSource::with_roots(Vec::new());
            let limits = quota::parse_usage(&serde_json::json!({"seven_day":{"utilization":12}}));
            assert_eq!(limits.len(), 1);
            s.apply_quota(100, (quota::Fetch::Ok(limits), Some("max 5x".into())));
            s.l.quota.as_mut().unwrap().last_attempt_ms = 100;
            s.apply_quota(110, (outcome, Some("pro".into())));
            let snap = s.build("ready", None, 0, 120);
            assert_eq!(snap.plan.as_deref(), Some("pro"));
            assert!(snap.limits.is_empty() && snap.quota_observed_ms.is_none());
            assert_eq!(s.l.quota.as_ref().unwrap().last_attempt_ms, 110);
            s.apply_quota(120, (quota::Fetch::Login, None));
            assert!(s.build("ready", None, 0, 120).plan.is_none());
        }
    }

    #[test]
    fn cached_plan_is_not_live_and_manual_check_never_persists_new_label() {
        let mut s = ClaudeSource::with_roots(Vec::new());
        s.quota_state = "login";
        s.set_local_plan(Some("pro".into()));
        assert_eq!(s.quota_state, "waiting");
        s.live_plan = None;
        s.l.quota = Some(QuotaCache { plan: Some("max 5x".into()), last_attempt_ms: 100, ..Default::default() });
        assert!(s.build("ready", None, 0, 120).plan.is_none());
        s.quota_state = "ok";
        assert!(s.set_local_plan(Some("pro".into())));
        assert_eq!(s.quota_state, "waiting");
        assert_eq!(s.build("ready", None, 0, 120).plan.as_deref(), Some("pro"));
        assert_eq!(s.l.quota.as_ref().unwrap().plan, None);
        assert_eq!(s.l.quota.as_ref().unwrap().last_attempt_ms, 100);
        s.apply_quota(120, (quota::Fetch::Ok(Vec::new()), None));
        assert!(s.build("ready", None, 0, 120).plan.is_none());
    }

    fn iso(ms: i64) -> String {
        Utc.timestamp_millis_opt(ms).unwrap().to_rfc3339_opts(SecondsFormat::Millis, true)
    }
    fn assistant(ms: i64, id: &str, req: &str, model: &str, inp: u64, cw: u64, cr: u64, out: u64) -> String {
        assistant_in("s1", "/synthetic/project", ms, id, req, model, inp, cw, cr, out)
    }
    #[allow(clippy::too_many_arguments)]
    fn assistant_in(sid: &str, cwd: &str, ms: i64, id: &str, req: &str, model: &str, inp: u64, cw: u64, cr: u64, out: u64) -> String {
        format!(
            r#"{{"parentUuid":null,"isSidechain":false,"cwd":"{cwd}","sessionId":"{sid}","message":{{"id":"{id}","type":"message","role":"assistant","model":"{model}","content":[{{"type":"text","text":"synthetic"}}],"usage":{{"input_tokens":{inp},"cache_creation_input_tokens":{cw},"cache_read_input_tokens":{cr},"output_tokens":{out}}}}},"requestId":"{req}","type":"assistant","uuid":"u-{id}","timestamp":"{}"}}"#,
            iso(ms)
        )
    }
    fn user(ms: i64) -> String {
        format!(r#"{{"parentUuid":null,"message":{{"role":"user","content":"synthetic question"}},"type":"user","uuid":"x","timestamp":"{}"}}"#, iso(ms))
    }
    fn write(path: &Path, lines: &[String], append: bool) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut f = std::fs::OpenOptions::new().create(true).append(append).write(true).truncate(!append).open(path).unwrap();
        for l in lines {
            writeln!(f, "{l}").unwrap();
        }
    }
    fn total(l: &DayLedger) -> u64 {
        l.days.values().flat_map(|m| m.values()).map(|d| d.tok.total()).sum()
    }
    fn day_total(l: &DayLedger, d: &str) -> u64 {
        l.days.get(d).map_or(0, |m| m.values().map(|x| x.tok.total()).sum())
    }
    fn set_mtime(path: &Path, ms: i64) {
        let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms as u64)).unwrap();
    }
    /// 一直扫到补读结束
    fn scan_all(s: &mut ClaudeSource, now: i64) -> usize {
        let mut rounds = 1;
        while s.scan(now, &mut |_| {}).more {
            rounds += 1;
        }
        rounds
    }
    fn import_into(l: &mut DayLedger, day: &str, n: u64) {
        crate::common::days::record(&mut l.days, day.to_string(), "claude-opus-5-5", &Tok { cr: n, ..Default::default() }, Some(0.0));
    }

    #[test]
    fn dedups_streaming_lines_resumed_copies_and_reads_incrementally() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(".claude");
        let now = Utc::now().timestamp_millis();
        let t = now - 60_000;
        let a = root.join("projects/-synthetic-project/s1.jsonl");
        write(&a, &[
            user(t),
            // 流式输出：同一条回复两行，第二行输出更多，各字段取最大
            assistant(t + 1, "msg_1", "req_1", "claude-opus-5-5", 3, 100, 1000, 5),
            assistant(t + 2, "msg_1", "req_1", "claude-opus-5-5", 3, 100, 1000, 40),
            assistant(t + 3, "msg_2", "req_2", "<synthetic>", 9, 9, 9, 9),
        ], false);
        let mut s = ClaudeSource::with_roots(vec![root.clone()]);
        let out = s.scan(now, &mut |_| {});
        assert!(out.found && out.changed);
        assert_eq!(total(&s.l), 1143);
        // 续接会话：新文件复制了旧消息，再加一条新的
        let b = root.join("projects/-synthetic-project/s2.jsonl");
        write(&b, &[assistant(t + 2, "msg_1", "req_1", "claude-opus-5-5", 3, 100, 1000, 40), assistant(t + 4, "msg_3", "req_3", "claude-sonnet-5-5", 1, 0, 10, 2)], false);
        s.scan(now, &mut |_| {});
        assert_eq!(total(&s.l), 1156);
        // 追加：只读新的部分
        write(&a, &[assistant(t + 5, "msg_4", "req_4", "claude-opus-5-5", 1, 0, 0, 1)], true);
        s.scan(now, &mut |_| {});
        assert_eq!(total(&s.l), 1158);
        assert_eq!(s.l.latest_model.as_deref(), Some("claude-opus-5-5"));
        let snap = s.snapshot("ready", None, 0, now);
        assert_eq!(snap.days.last().unwrap().tok.unwrap().total(), 1158);
        assert!(snap.days.last().unwrap().cost.unwrap() > 0.0);
    }

    #[test]
    fn backfill_replaces_capped_ledger_where_logs_are_complete() {
        use crate::common::days::local_midnight_days_ago as ago;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(".claude");
        let now = Utc::now().timestamp_millis();
        let noon = |n: i64| ago(now, n) + 12 * 3_600_000;
        let d = |n: i64| day_key(ago(now, n));
        // 最老的文件：6 天前改过（更早的文件已被清掉，所以 6 天前及以前的日志可能不全）
        let a = root.join("projects/-synthetic-alpha/s-old.jsonl");
        write(&a, &[
            assistant_in("s-old", "/synthetic/alpha", noon(7), "m1", "r1", "claude-opus-5-5", 0, 0, 100, 0),
            assistant_in("s-old", "/synthetic/alpha", noon(6), "m2", "r2", "claude-opus-5-5", 0, 0, 50, 0),
        ], false);
        set_mtime(&a, noon(6));
        let b = root.join("projects/-synthetic-beta/s-mid.jsonl");
        write(&b, &[
            assistant_in("s-mid", "/synthetic/beta", noon(3), "m3", "r3", "claude-sonnet-5-5", 0, 0, 200, 0),
            assistant_in("s-mid", "/synthetic/beta", noon(2), "m4", "r4", "claude-sonnet-5-5", 0, 0, 300, 0),
        ], false);
        set_mtime(&b, noon(2));
        // 分叉会话：复制了 m4（时间晚几秒，挂在新会话下）——只算一次，归最早那条的会话
        let c = root.join("projects/-synthetic-beta/s-new.jsonl");
        write(&c, &[
            assistant_in("s-new", "/synthetic/beta", noon(2) + 5_000, "m4", "r4", "claude-sonnet-5-5", 0, 0, 300, 0),
            assistant_in("s-new", "/synthetic/beta", now - 60_000, "m5", "r5", "claude-opus-5-5", 0, 0, 40, 0),
        ], false);
        // M2 留下的账本：按上限只读了最近的，更早的日子来自导入
        let mut s = ClaudeSource::with_roots(vec![root.clone()]);
        s.l.coverage_start = Some(d(9));
        s.l.frozen_through = Some(d(1));
        s.l.imported = Some(d(1));
        import_into(&mut s.l, &d(8), 77); // 日志里早没了：保留
        import_into(&mut s.l, &d(7), 500); // 日志可能不全的日子：取较大
        import_into(&mut s.l, &d(6), 10); // 同上，日志更大
        import_into(&mut s.l, &d(4), 123); // 日志完整、日志里没有：去掉
        import_into(&mut s.l, &d(3), 999); // 日志完整：以日志为准
        s.step_bytes = 1; // 每批一个文件
        let rounds = scan_all(&mut s, now);
        assert_eq!(rounds, 3);
        assert!(s.l.rebuilt.is_some() && s.bf.is_none());
        assert_eq!(day_total(&s.l, &d(8)), 77);
        assert_eq!(day_total(&s.l, &d(7)), 500);
        assert_eq!(day_total(&s.l, &d(6)), 50);
        assert_eq!(day_total(&s.l, &d(4)), 0);
        assert_eq!(day_total(&s.l, &d(3)), 200);
        assert_eq!(day_total(&s.l, &d(2)), 300);
        assert_eq!(day_total(&s.l, &d(0)), 40);
        assert_eq!(s.l.coverage_start, Some(d(9)));
        // 任务：项目名取工作目录最后一段；分叉复制的那条算在原会话
        assert_eq!(s.l.tasks["s-mid"].total(), 500);
        assert_eq!(s.l.tasks["s-mid"].project, "beta");
        assert_eq!(s.l.tasks["s-new"].total(), 40);
        assert_eq!(s.l.tasks["s-old"].total(), 150);
        // 读完之后照常增量：追加的只读新的部分；冻结的日子不再变
        write(&c, &[assistant_in("s-new", "/synthetic/beta", now - 30_000, "m6", "r6", "claude-opus-5-5", 0, 0, 5, 0)], true);
        let before = day_total(&s.l, &d(3));
        let out = s.scan(now, &mut |_| {});
        assert!(!out.more);
        assert_eq!(day_total(&s.l, &d(0)), 45);
        assert_eq!(day_total(&s.l, &d(3)), before);
        assert_eq!(s.l.tasks["s-new"].total(), 45);
    }

    #[test]
    fn first_run_shows_completed_days_while_backfilling() {
        use crate::common::days::local_midnight_days_ago as ago;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(".claude");
        let now = Utc::now().timestamp_millis();
        let noon = |n: i64| ago(now, n) + 12 * 3_600_000;
        let old = root.join("projects/-synthetic-alpha/a.jsonl");
        write(&old, &[assistant_in("a", "/synthetic/alpha", noon(5), "m1", "r1", "claude-opus-5-5", 0, 0, 70, 0)], false);
        set_mtime(&old, noon(5));
        let new = root.join("projects/-synthetic-alpha/b.jsonl");
        write(&new, &[assistant_in("b", "/synthetic/alpha", now - 60_000, "m2", "r2", "claude-opus-5-5", 0, 0, 30, 0)], false);
        let mut s = ClaudeSource::with_roots(vec![root]);
        s.step_bytes = 1;
        // 第一批只读了最新的文件：今天已出数，5 天前那天还没读到，显示"无记录"而不是 0
        assert!(s.scan(now, &mut |_| {}).more);
        let snap = s.snapshot("scanning", None, 0, now);
        let n = snap.days.len();
        assert_eq!(snap.days[n - 1].tok.unwrap().total(), 30);
        assert!(snap.days[n - 6].tok.is_none());
        let [done, total] = snap.progress.unwrap();
        assert!(done <= total && total >= 1);
        assert!(!s.scan(now, &mut |_| {}).more);
        let snap = s.snapshot("ready", None, 0, now);
        assert_eq!(snap.days[n - 6].tok.unwrap().total(), 70);
        assert_eq!(snap.cumulative.unwrap().tok.total(), 100);
        assert!(snap.progress.is_none());
    }

    #[test]
    fn backfill_progress_is_in_mb_and_never_past_total() {
        assert_eq!(backfill::mb_progress(0, 0), [0, 1]);
        assert_eq!(backfill::mb_progress(1603 << 20, 3818 << 20), [1603, 3818]);
        assert_eq!(backfill::mb_progress(3 << 20, 2 << 20), [2, 2]);
        assert_eq!(backfill::mb_progress(500, 900), [0, 1]);
    }

    #[test]
    fn missing_dir_is_not_zero_usage() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = ClaudeSource::with_roots(vec![dir.path().join("nope")]);
        let out = s.scan(Utc::now().timestamp_millis(), &mut |_| {});
        assert!(!out.found);
        assert!(s.l.coverage_start.is_none());
    }

    #[test]
    fn head_filter_skips_user_lines() {
        assert!(interesting(assistant(0, "m", "r", "x", 1, 1, 1, 1).as_bytes()));
        assert!(!interesting(user(0).as_bytes()));
    }
}
