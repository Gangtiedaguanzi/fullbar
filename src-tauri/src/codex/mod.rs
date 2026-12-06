//! Codex 用量：增量扫描本机会话日志，维护 App 自己的逐日账本（格式沿用 M1），转成统一快照。
//! 不联网、不读对话正文。额度来自日志里的 rate_limits。

pub mod ledger;
pub mod parse;
pub mod pricing;
pub mod scan;

use std::path::PathBuf;

use crate::common::days::{day_key, day_start_ms};
use crate::common::import;
use crate::common::ledger::{task_rows, TaskRow};
use crate::common::reader::Throttle;
use crate::common::service::{ScanOutcome, Source};
use crate::common::snapshot::{day_views, Cumulative, Limit, PlatformSnapshot};

use ledger::Ledger;
use parse::RateWindow;
use scan::Scanner;

/// 额度记录超过这么久没更新就标"待刷新"（照旧显示上次的数）。日志里的额度只在这台电脑用 Codex 时更新，
/// 别的电脑、网页、云端任务用掉的这里看不到，记录越旧越可能不准。前端 view.ts 的 CODEX_QUOTA_STALE_MS 和这里一致。
pub const QUOTA_STALE_MS: i64 = 12 * 3_600_000;

fn home_label(home: &Option<PathBuf>) -> String {
    if std::env::var_os("CODEX_HOME").is_some() {
        return "$CODEX_HOME".into();
    }
    match home {
        Some(_) => "~/.codex".into(),
        None => "（找不到用户目录）".into(),
    }
}

/// 窗口长度 → 显示名：10080 分钟 → 本周，300 → 5 小时
pub fn window_label(min: Option<u64>) -> String {
    match min {
        Some(m) if m >= 7 * 1440 => "本周".into(),
        Some(m) if m >= 1440 => format!("{} 天", m / 1440),
        Some(m) => format!("{} 小时", (m as f64 / 60.0).round() as u64),
        None => "额度".into(),
    }
}

fn limit_of(w: &RateWindow) -> Limit {
    let weekly = w.window_minutes.is_some_and(|m| m >= 7 * 1440);
    Limit {
        id: if weekly { "weekly".into() } else { "short".into() },
        label: window_label(w.window_minutes),
        used_percent: w.used_percent,
        window_minutes: w.window_minutes,
        resets_at_ms: w.resets_at_ms,
    }
}

pub fn build_snapshot(l: &Ledger, status: &str, label: &str, progress: Option<[usize; 2]>, scanned_at: Option<i64>, failed: usize, now: i64) -> PlatformSnapshot {
    let q = l.quota.as_ref();
    let mut limits: Vec<Limit> = q.map(|q| [&q.primary, &q.secondary].into_iter().flatten().map(limit_of).collect()).unwrap_or_default();
    limits.sort_by_key(|x| std::cmp::Reverse(x.window_minutes.unwrap_or(0)));
    // 累计：线程累计（含账本起点之前的老线程）和账本逐日合计（含导入的历史）取较大
    let threads = l.cumulative();
    let mut days_sum = crate::common::tok::Tok::default();
    for m in l.days.values().flat_map(|m| m.values()) {
        days_sum.add(&m.tok);
    }
    let cov_ms = l.coverage_start.as_deref().and_then(day_start_ms);
    let cumulative = match threads {
        Some((t, since, n)) if t.total() >= days_sum.total() => Some(Cumulative { tok: t, since_ms: since.min(cov_ms.unwrap_or(since)), threads: n }),
        Some((_, since, n)) => Some(Cumulative { tok: days_sum, since_ms: since.min(cov_ms.unwrap_or(since)), threads: n }),
        None => cov_ms.map(|c| Cumulative { tok: days_sum, since_ms: c, threads: 0 }),
    };
    PlatformSnapshot {
        platform: "codex",
        status: status.into(),
        home_label: label.into(),
        progress,
        scanned_at_ms: scanned_at,
        failed_files: failed,
        quota_state: match q {
            None => "loading",
            Some(q) if now - q.observed_ms > QUOTA_STALE_MS => "expired",
            Some(_) => "ok",
        },
        quota_observed_ms: q.map(|q| q.observed_ms),
        limits,
        plan: q.and_then(|q| q.plan_type.clone()),
        credits: q.and_then(|q| q.credits_balance),
        unlimited_credits: q.and_then(|q| q.unlimited_credits).unwrap_or(false),
        balance: None,
        key_saved: false,
        key_source: None,
        latest_model: l.latest_model.clone(),
        coverage_start: l.coverage_start.clone(),
        today: day_key(now),
        days: day_views(&l.days, l.coverage_start.as_deref(), now),
        cumulative,
        price_checked_at: pricing::PRICE_CHECKED_AT.into(),
    }
}

pub struct CodexSource {
    sc: Scanner,
    path: PathBuf,
    label: String,
}

impl CodexSource {
    pub fn new(ledger_path: PathBuf) -> Self {
        let home = scan::codex_home();
        let label = home_label(&home);
        let sc = Scanner::new(home.unwrap_or_default(), Ledger::load(&ledger_path), Throttle::new(20.0));
        Self { sc, path: ledger_path, label }
    }

    pub fn initial(&self, now: i64) -> PlatformSnapshot {
        build_snapshot(&self.sc.ledger, "starting", &self.label, None, None, 0, now)
    }

    /// 一次性导入外部账本（见 core::import）
    fn import_once(&mut self, now: i64) -> bool {
        if self.sc.ledger.imported.is_some() {
            return false;
        }
        let Some(p) = std::env::var_os(import::IMPORT_ENV) else { return false };
        let Some(rows) = import::read_rows(std::path::Path::new(&p), "codex") else { return false };
        let files = scan::list_files(&self.sc.home);
        let trusted = files.iter().map(|f| f.mtime_ms).min().map(day_key);
        let l = &mut self.sc.ledger;
        import::merge(&mut l.days, &mut l.coverage_start, &rows, trusted.as_deref(), &day_key(now), |m, t, _| pricing::cost_usd(m, t, false));
        l.imported = Some(day_key(now));
        true
    }

    /// M3 之前的账本没有任务明细：把现存日志从头读一遍，每个文件只读到主账本已读的位置
    /// （之后新写的部分由主账本照常记进任务），读完整个替换任务表。只做一次。
    fn rebuild_tasks(&mut self) {
        let limits = self.sc.ledger.files.iter().filter(|(_, s)| !s.old_format).map(|(k, s)| (k.clone(), s.offset)).collect();
        let mut fresh = Ledger::new();
        fresh.coverage_start = Some("1970-01-01".into());
        let mut sc = Scanner::new(self.sc.home.clone(), fresh, Throttle::new(20.0));
        sc.read_limits = Some(limits);
        let now = crate::common::service::now_ms();
        sc.scan_once(now, |_, _, _| {});
        self.sc.ledger.tasks = sc.ledger.tasks;
    }
}

impl Source for CodexSource {
    fn id(&self) -> &'static str {
        "codex"
    }

    fn scan(&mut self, now: i64, emit: &mut dyn FnMut(PlatformSnapshot)) -> ScanOutcome {
        let first = self.sc.ledger.coverage_start.is_none();
        let label = self.label.clone();
        let out = self.sc.scan_once(now, |i, n, l| {
            if first {
                emit(build_snapshot(l, "scanning", &label, Some([i, n]), None, 0, now));
            }
        });
        let imported = out.found && self.import_once(now);
        // 任务明细：首次运行时已经边读边记；M3 之前的账本补读一次
        let mut tasks = false;
        if out.found && self.sc.ledger.tasks_rebuilt.is_none() {
            if !first {
                self.rebuild_tasks();
            }
            self.sc.ledger.tasks_rebuilt = Some(day_key(now));
            tasks = true;
        }
        ScanOutcome { found: out.found, changed: out.changed || imported || tasks, failed_files: out.failed_files, more: false }
    }

    fn snapshot(&self, status: &str, scanned_at: Option<i64>, failed: usize, now: i64) -> PlatformSnapshot {
        build_snapshot(&self.sc.ledger, status, &self.label, None, scanned_at, failed, now)
    }

    fn save(&mut self) {
        let _ = self.sc.ledger.save(&self.path);
    }

    fn tasks(&self) -> Vec<TaskRow> {
        task_rows("codex", &self.sc.ledger.tasks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::days::local_midnight_days_ago;

    #[test]
    fn days_before_coverage_are_unknown_not_zero() {
        let now = crate::common::service::now_ms();
        let mut l = Ledger::new();
        l.coverage_start = Some(day_key(local_midnight_days_ago(now, 2)));
        let s = build_snapshot(&l, "ready", "~/.codex", None, None, 0, now);
        let n = s.days.len();
        assert_eq!(s.days[n - 1].day, s.today);
        assert!(s.days[n - 1].tok.is_some_and(|t| t.total() == 0));
        assert!(s.days[n - 3].tok.is_some());
        assert!(s.days[n - 4].tok.is_none());
    }

    #[test]
    fn old_quota_record_is_marked_for_refresh() {
        let now = crate::common::service::now_ms();
        let mut l = Ledger::new();
        let state = |l: &Ledger| build_snapshot(l, "ready", "~/.codex", None, None, 0, now).quota_state;
        assert_eq!(state(&l), "loading");
        l.quota = Some(parse::QuotaSnapshot { observed_ms: now - 60_000, ..Default::default() });
        assert_eq!(state(&l), "ok");
        l.quota = Some(parse::QuotaSnapshot { observed_ms: now - QUOTA_STALE_MS - 60_000, ..Default::default() });
        assert_eq!(state(&l), "expired");
    }

    #[test]
    fn weekly_and_short_windows_by_length() {
        let w = |m| RateWindow { used_percent: 10.0, window_minutes: Some(m), resets_at_ms: None };
        assert_eq!(limit_of(&w(10080)).label, "本周");
        assert_eq!(limit_of(&w(300)).label, "5 小时");
        assert_eq!(limit_of(&w(300)).id, "short");
    }
}
