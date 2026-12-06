//! 全量补读：把现存的 Claude Code 日志从新到旧全部读一遍，结果先放在内存里，读完一次性并进账本。
//!
//! 两种情况会走这里：
//! - 首次运行（账本是空的）：读的过程中界面显示已经读完的日子，最近几天先出数。
//! - M3 之前的账本（首次读盘有 2 GB 上限，跳过的旧文件只靠导入的账本补）：读的过程中界面照旧显示账本里的数，
//!   读完再按下面的规则替换。账本里"昨天及以前已冻结"挡不住这次补读，因为结果不经过逐条记账。
//!
//! 归属：同一条回复（message.id + requestId）出现在多个文件里时（续接、分叉会话，实测都在一小时内），
//! token 各字段取最大，日期和任务按时间最早的那一条算，和读文件的先后无关。
//!
//! 并账规则（`trusted_day` = 现存最早日志文件的修改日；更早的日志可能已被 Claude Code 清掉）：
//! - 晚于 `trusted_day` 的日子：以日志为准（导入值、旧的上限读法留下的数都换掉）。
//! - `trusted_day` 及以前：日志可能不全，取日志和账本里较大的一边。
//! - 有文件打不开时，所有日子都只取较大的一边，不让读不全的结果把账本变小。

use std::collections::HashMap;

use crate::common::days::{day_key, next_day, prev_day, record, Days};
use crate::common::ledger::{folder_name, DayLedger, FilePos, Seen, TaskAcc, Tasks};
use crate::common::reader::{scan_lines_head, Throttle};
use crate::common::tok::Tok;
use crate::common::FileInfo;

use super::{interesting, parse, pricing};

struct Msg {
    ts: i64,
    model: String,
    tok: Tok,
    cw_1h: f64,
    task: Option<String>,
}

pub struct Backfill {
    /// 从新到旧
    queue: Vec<FileInfo>,
    next: usize,
    /// 打不开的文件，最后再试一次
    retry: Vec<FileInfo>,
    files: HashMap<String, FilePos>,
    msgs: HashMap<String, Msg>,
    /// 任务 id → (最早时间, 项目文件夹名)
    projects: HashMap<String, (i64, String)>,
    pub total_bytes: u64,
    pub done_bytes: u64,
    pub failed: usize,
    trusted_day: Option<String>,
}

/// [已读 MB, 总 MB]：总量至少 1（日志不到 1 MB 时显示 0%，读完快照就不带进度了），已读不超过总量
pub fn mb_progress(done: u64, total: u64) -> [usize; 2] {
    [(done.min(total) >> 20) as usize, ((total >> 20) as usize).max(1)]
}

impl Backfill {
    pub fn new(mut files: Vec<FileInfo>) -> Self {
        files.sort_by_key(|f| std::cmp::Reverse(f.mtime_ms));
        let total_bytes = files.iter().map(|f| f.size).sum();
        let trusted_day = files.iter().map(|f| f.mtime_ms).min().map(day_key);
        Self {
            queue: files,
            next: 0,
            retry: Vec::new(),
            files: HashMap::new(),
            msgs: HashMap::new(),
            projects: HashMap::new(),
            total_bytes,
            done_bytes: 0,
            failed: 0,
            trusted_day,
        }
    }

    /// 读取进度（界面显示"正在读取 42%"）：[已读 MB, 总 MB]。只用读的时候本来就在记的字节数，不为进度多读文件
    pub fn progress(&self) -> [usize; 2] {
        mb_progress(self.done_bytes, self.total_bytes)
    }

    pub fn is_done(&self) -> bool {
        self.next >= self.queue.len() && self.retry.is_empty()
    }

    /// 读一批，最多 `budget` 字节（至少读一个文件）。
    pub fn step(&mut self, th: &mut Throttle, budget: u64) {
        let mut used = 0u64;
        while self.next < self.queue.len() && (used == 0 || used < budget) {
            let f = self.queue[self.next].clone();
            self.next += 1;
            match self.read_file(&f, th) {
                Ok(()) => {}
                Err(_) => self.retry.push(f.clone()),
            }
            used += f.size.max(1);
            self.done_bytes += f.size;
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if self.next >= self.queue.len() {
            for f in std::mem::take(&mut self.retry) {
                if self.read_file(&f, th).is_err() {
                    self.failed += 1;
                }
            }
        }
    }

    fn read_file(&mut self, f: &FileInfo, th: &mut Throttle) -> std::io::Result<()> {
        let Self { msgs, projects, .. } = self;
        let end = scan_lines_head(&f.path, 0, None, th, 1024, interesting, |off, line| {
            let Some(e) = parse(line) else { return true };
            if let (Some(t), Some(p)) = (e.task.as_ref(), e.cwd.as_deref().map(folder_name)) {
                let cur = projects.entry(t.clone()).or_insert((e.ts_ms, p.clone()));
                if e.ts_ms < cur.0 && !p.is_empty() {
                    *cur = (e.ts_ms, p);
                }
            }
            let key = e.key.unwrap_or_else(|| format!("{}@{off}", f.key));
            match msgs.get_mut(&key) {
                Some(m) => {
                    if e.tok.cw > m.tok.cw {
                        m.cw_1h = e.cw_1h;
                    }
                    m.tok = m.tok.max(&e.tok);
                    if e.ts_ms < m.ts {
                        m.ts = e.ts_ms;
                        m.task = e.task;
                    }
                }
                None => {
                    let model = if e.model.is_empty() { "unknown".to_string() } else { e.model };
                    msgs.insert(key, Msg { ts: e.ts_ms, model, tok: e.tok, cw_1h: e.cw_1h, task: e.task });
                }
            }
            true
        })?;
        self.files.insert(f.key.clone(), FilePos { offset: end, size: f.size, mtime_ms: f.mtime_ms });
        Ok(())
    }

    /// 已经读完的日子从哪天起：从新到旧读，还没读的文件修改时间都不晚于下一个文件，
    /// 所以比它的修改日更晚的日子已经完整。全部读完返回 None（由调用方取最早有记录的一天）。
    pub fn complete_from(&self) -> Option<String> {
        self.queue.get(self.next).map(|f| next_day(&day_key(f.mtime_ms)))
    }

    fn cost(m: &Msg) -> Option<f64> {
        pricing::cost_usd(&m.model, &m.tok, m.cw_1h, true)
    }

    pub fn days(&self) -> Days {
        let mut d = Days::new();
        for m in self.msgs.values().filter(|m| m.tok.total() > 0) {
            record(&mut d, day_key(m.ts), &m.model, &m.tok, Self::cost(m));
        }
        d
    }

    pub fn tasks(&self) -> Tasks {
        let mut out = Tasks::new();
        for m in self.msgs.values().filter(|m| m.tok.total() > 0) {
            let Some(t) = &m.task else { continue };
            out.entry(t.clone()).or_insert_with(TaskAcc::default).record(m.ts, &m.model, &m.tok, Self::cost(m));
        }
        for (id, acc) in out.iter_mut() {
            if let Some((_, p)) = self.projects.get(id) {
                acc.project = p.clone();
            }
        }
        out
    }

    /// 读完：并进账本（规则见文件头）。之后由调用方照常增量读一轮（补上读的过程中新写的部分）再冻结。
    pub fn finish(self, l: &mut DayLedger, now: i64) {
        let fresh = self.days();
        let strict = self.failed == 0;
        let trusted = self.trusted_day.clone().unwrap_or_else(|| day_key(now));
        let total = |m: Option<&std::collections::BTreeMap<String, crate::common::days::DayModel>>| -> u64 {
            m.map_or(0, |m| m.values().map(|x| x.tok.total()).sum())
        };
        if strict {
            // 日志完整的日子：日志里没有的，账本里也不该有
            l.days.retain(|d, _| d.as_str() <= trusted.as_str() || fresh.contains_key(d));
        }
        for (d, models) in &fresh {
            let logs_win = strict && d.as_str() > trusted.as_str();
            if logs_win || total(Some(models)) > total(l.days.get(d)) {
                l.days.insert(d.clone(), models.clone());
            }
        }
        if let Some(first) = fresh.keys().next() {
            if l.coverage_start.as_deref().is_none_or(|c| first.as_str() < c) {
                l.coverage_start = Some(first.clone());
            }
        }
        if l.coverage_start.is_none() {
            l.coverage_start = Some(day_key(now));
        }
        for (id, acc) in self.tasks() {
            l.tasks.insert(id, acc);
        }
        // 去重表：留最近两天的回复，接下来的增量读遇到流式重复行还能补差
        let keep_from = prev_day(&prev_day(&day_key(now)));
        l.seen.clear();
        let mut newest: Option<&Msg> = None;
        for (k, m) in &self.msgs {
            if newest.is_none_or(|n| m.ts > n.ts) && m.model != "unknown" {
                newest = Some(m);
            }
            let day = day_key(m.ts);
            if day >= keep_from {
                l.seen.insert(k.clone(), Seen { day, model: m.model.clone(), tok: m.tok, task: m.task.clone() });
            }
        }
        if let Some(n) = newest.filter(|n| n.ts >= l.latest_model_ms) {
            l.latest_model_ms = n.ts;
            l.latest_model = Some(n.model.clone());
        }
        l.files = self.files;
        l.rebuilt = Some(day_key(now));
    }
}
