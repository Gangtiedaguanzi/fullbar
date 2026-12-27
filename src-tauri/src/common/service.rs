//! 每个平台一个后台线程（低优先级）：定时增量扫描本机日志、按需取额度，把快照推给前端。
//! 打开面板或指定的用户操作才取额度，频率由各平台自己限。

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter};

use super::consent;
use super::ledger::TaskRow;
use super::snapshot::PlatformSnapshot;

const SCAN_INTERVAL: Duration = Duration::from_secs(60);
const MIN_MANUAL_REFRESH: Duration = Duration::from_secs(10);

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub struct ScanOutcome {
    pub found: bool,
    pub changed: bool,
    pub failed_files: usize,
    /// 还没读完（全量补读分批进行）：不等下一轮，处理完额度请求后马上接着读
    pub more: bool,
}

pub trait Source: Send + 'static {
    fn id(&self) -> &'static str;
    /// 自有账本加载后，先迁移授权，再允许读取额度相关的状态。
    fn quota_enabled_at_start(&mut self) {}
    /// 读本机日志、更新账本。首次补历史时可以通过 `emit` 推中间进度。
    fn scan(&mut self, now: i64, emit: &mut dyn FnMut(PlatformSnapshot)) -> ScanOutcome;
    /// 显示偏好只管界面，后台扫描只看当下的用量授权。
    fn scan_if_allowed(&mut self, grants: &consent::Consent, now: i64, emit: &mut dyn FnMut(PlatformSnapshot)) -> ScanOutcome {
        if grants.usage(self.id()) {
            self.scan(now, emit)
        } else {
            ScanOutcome { found: false, changed: false, failed_files: 0, more: false }
        }
    }
    fn snapshot(&self, status: &str, scanned_at: Option<i64>, failed: usize, now: i64) -> PlatformSnapshot;
    fn save(&mut self);
    /// 取额度 / 余额（只在打开面板或用户操作后调用）。`force` 表示用户刚改过设置，不受限频。返回是否有变化。
    fn poll_quota(&mut self, _now: i64, _force: bool) -> bool {
        false
    }
    /// 仅用户手动刷新平台页时调用，不能发网络请求。返回是否有旧缓存需要清除。
    fn refresh_plan(&mut self) -> bool {
        false
    }
    /// 任务页：按任务（会话）× 模型的累计
    fn tasks(&self) -> Vec<TaskRow> {
        Vec::new()
    }
}

#[derive(Default)]
struct Wake {
    scan: bool,
    quota: bool,
    force: bool,
    plan: bool,
}

impl Wake {
    fn manual(id: &str, platform_page: bool, grants: &consent::Consent) -> Self {
        let enabled = platform_page && grants.quota(id);
        Self { quota: enabled && id == "agy", plan: enabled && id == "claude", ..Self::default() }
    }

    fn needs_plan(&self, polled: bool, grants: &consent::Consent) -> bool {
        self.plan && !polled && grants.quota("claude")
    }
}

pub struct Service {
    pub id: &'static str,
    snap: Mutex<PlatformSnapshot>,
    tasks: Mutex<Arc<Vec<TaskRow>>>,
    wake: (Mutex<Wake>, Condvar),
    last_manual: Mutex<Option<Instant>>,
}

impl PlatformSnapshot {
    pub(crate) fn menu_remaining(&self, alternate: bool, now: i64) -> Option<u8> {
        // Antigravity 可以先取得实时额度，之后才产生第一份用量日志。
        if self.status == "off" || (self.status == "missing" && self.platform != "agy") {
            return None;
        }
        if self.platform == "agy" {
            if self.quota_state != "ok" || !self.quota_observed_ms.is_some_and(|ms| ms > 0) {
                return None;
            }
        } else if !matches!(self.quota_state, "ok" | "loading") {
            return None;
        }
        crate::desktop::remaining(&self.limits, alternate, now)
    }
}

impl Service {
    pub fn start(app: AppHandle, src: Box<dyn Source>, mut initial: PlatformSnapshot) -> Arc<Self> {
        consent::get().apply(&mut initial);
        let svc = Arc::new(Self {
            id: src.id(),
            snap: Mutex::new(initial),
            tasks: Mutex::new(Arc::new(src.tasks())),
            wake: (Mutex::new(Wake::default()), Condvar::new()),
            last_manual: Mutex::new(None),
        });
        let worker = svc.clone();
        std::thread::Builder::new()
            .name(format!("{}-scan", svc.id))
            .spawn(move || worker.run(app, src))
            .expect("spawn scanner");
        svc
    }

    /// 菜单栏只需要窗口，不复制逐日历史。后台计时仍能反映隐藏窗口期间的重置。
    pub fn menu_remaining(&self, alternate: bool, now: i64) -> Option<u8> {
        self.snap.lock().ok()?.menu_remaining(alternate, now)
    }

    pub fn snapshot(&self) -> PlatformSnapshot {
        let mut s = self.snap.lock().map(|s| s.clone()).unwrap_or_else(|e| e.into_inner().clone());
        consent::get().apply(&mut s);
        s
    }

    /// 授权刚改过：马上按新授权重推一次当前快照（后台可能正在一轮很长的首次读取里，等它推要很久）
    pub fn reapply(&self, app: &AppHandle) {
        let s = self.snapshot();
        let _ = app.emit("snapshot", &s);
        if let Ok(mut cur) = self.snap.lock() {
            *cur = s;
        }
    }

    pub fn tasks(&self) -> Arc<Vec<TaskRow>> {
        self.tasks.lock().map(|t| t.clone()).unwrap_or_default()
    }

    fn poke(&self, request: Wake) {
        let (lock, cv) = &self.wake;
        if let Ok(mut w) = lock.lock() {
            w.scan = true;
            w.quota |= request.quota;
            w.force |= request.force;
            w.plan |= request.plan;
            cv.notify_one();
        }
    }

    /// 手动刷新（10 秒内只认一次）：重读日志，指定平台页还可重试已授权的本机来源。
    pub fn refresh(&self, platform_page: bool) {
        if let Ok(mut last) = self.last_manual.lock() {
            if last.is_some_and(|t| t.elapsed() < MIN_MANUAL_REFRESH) {
                return;
            }
            *last = Some(Instant::now());
        }
        self.poke(Wake::manual(self.id, platform_page, &consent::get()));
    }

    /// 打开面板：重读日志，额度到期了就取一次
    pub fn panel_opened(&self) {
        self.poke(Wake { quota: true, ..Wake::default() });
    }

    /// 用户刚改了设置（例如保存了 API key）：立即取一次额度
    pub fn settings_changed(&self) {
        self.poke(Wake { quota: true, force: true, ..Wake::default() });
    }

    fn publish(&self, app: &AppHandle, mut s: PlatformSnapshot) {
        consent::get().apply(&mut s);
        let _ = app.emit("snapshot", &s);
        if let Ok(mut cur) = self.snap.lock() {
            *cur = s;
        }
    }

    fn run(self: Arc<Self>, app: AppHandle, mut src: Box<dyn Source>) {
        crate::winfx::lower_current_thread_priority();
        let mut last_scan: Option<i64> = None;
        let mut wake = Wake { scan: true, ..Wake::default() };
        loop {
            // 用户没同意（欢迎页还开着，或在设置里关了）：不读日志、不取额度，只推一个"关闭"的快照，等设置变化再醒
            let mut last_emit = Instant::now();
            let out = src.scan_if_allowed(&consent::get(), now_ms(), &mut |mut s| {
                if last_emit.elapsed() > Duration::from_millis(1500) {
                    last_emit = Instant::now();
                    s.scanned_at_ms = last_scan;
                    self.publish(&app, s);
                }
            });
            let mut dirty = out.changed;
            // 首轮补读可能持续数分钟，期间用户可能已经撤回额度授权。
            if wake.quota || wake.plan {
                let polled = wake.quota && consent::get().quota(self.id) && src.poll_quota(now_ms(), wake.force);
                dirty |= polled;
                if wake.needs_plan(polled, &consent::get()) {
                    dirty |= src.refresh_plan();
                }
            }
            if dirty {
                src.save();
            }
            if out.changed {
                if let Ok(mut t) = self.tasks.lock() {
                    *t = Arc::new(src.tasks());
                }
            }
            if !out.more {
                last_scan = Some(now_ms());
            }
            let status = if out.more { "scanning" } else if out.found { "ready" } else { "missing" };
            self.publish(&app, src.snapshot(status, last_scan, out.failed_files, now_ms()));
            let (lock, cv) = &self.wake;
            let Ok(mut w) = lock.lock() else { return };
            if !w.scan && !out.more {
                w = match cv.wait_timeout(w, SCAN_INTERVAL) {
                    Ok((g, _)) => g,
                    Err(_) => return,
                };
            }
            wake = std::mem::take(&mut *w);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agy_retry_requires_its_page_and_grant_and_respects_throttle() {
        let on = consent::Consent::welcome_defaults();
        let click = Wake::manual("agy", true, &on);
        assert!(click.quota && !click.force && !click.plan);
        assert!(!Wake::manual("agy", false, &on).quota);
        assert!(!Wake::manual("agy", true, &consent::Consent::default()).quota);
        assert!(!Wake::manual("ds", true, &on).quota);
    }

    #[test]
    fn manual_plan_check_requires_claude_page_and_consent_before_and_after_scan() {
        let off = consent::Consent::default();
        let on: consent::Consent = serde_json::from_str(r#"{"claudeQuota":true}"#).unwrap();
        let click = Wake::manual("claude", true, &on);
        assert!(!click.quota && !click.force);
        assert!(click.needs_plan(false, &on));
        assert!(!click.needs_plan(false, &off));
        assert!(!click.needs_plan(true, &on));
        assert!(!Wake::manual("claude", true, &off).needs_plan(false, &on));
        assert!(!Wake::manual("claude", false, &on).needs_plan(false, &on));
        assert!(!Wake::manual("codex", true, &on).needs_plan(false, &on));
        assert!(!Wake::default().needs_plan(false, &on));
    }
}
