//! Claude Code / Antigravity / DeepSeek 共用的逐日账本（App 数据目录里各存一份）。
//!
//! - 过去的日子冻结：每轮扫描结束后把"昨天及以前"标为冻结，之后落在冻结日子里的记录一律不计
//!   （续接会话复制过来的旧消息、被重写的旧文件都不会让历史变多）。
//! - 去重：同一条回复（Claude 的 message.id + requestId、Antigravity 的 会话 + 步骤号、DeepSeek 的 message.id）
//!   只算一次；Claude 流式输出的重复行各字段取最大，只把多出来的部分补记进去。
//!   去重表只留没冻结的日子，账本不会越存越大。
//! - 增量：每个文件记住读到的字节偏移（DeepSeek 是压缩文件，记大小和修改时间，变了重读、靠去重和冻结防重复）。
//! - 按任务（会话）累计：任务 id → 项目文件夹名、起止时间、按模型的用量。各平台的日志会被清掉，这份累计要自己存；
//!   计入规则和逐日一样（冻结的日子不计、去重），所以任务合计和逐日合计对得上。

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::days::{day_key, day_start_ms, prev_day, record, DayModel, Days};
use super::snapshot::{Balance, Limit};
use super::store;
use super::tok::Tok;

pub const DAY_LEDGER_VERSION: u32 = 1;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FilePos {
    pub offset: u64,
    pub size: u64,
    pub mtime_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Seen {
    pub day: String,
    pub model: String,
    pub tok: Tok,
    /// 记到了哪个任务（流式重复行补差时记到同一个任务）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
}

/// 一个任务（会话）的累计。只有元数据：项目文件夹名、起止时间、按模型的 token 和估算成本。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TaskAcc {
    /// 工作目录的最后一段；平台不记工作目录时为空
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub project: String,
    pub first_ms: i64,
    pub last_ms: i64,
    pub models: BTreeMap<String, DayModel>,
}

impl TaskAcc {
    pub fn record(&mut self, ts_ms: i64, model: &str, delta: &Tok, cost: Option<f64>) {
        if self.first_ms == 0 || ts_ms < self.first_ms {
            self.first_ms = ts_ms;
        }
        self.last_ms = self.last_ms.max(ts_ms);
        let e = self.models.entry(model.to_string()).or_default();
        e.tok.add(delta);
        match cost {
            Some(c) => e.cost += c,
            None => e.unpriced += delta.total(),
        }
    }

    pub fn total(&self) -> u64 {
        self.models.values().map(|m| m.tok.total()).sum()
    }

    /// 把另一个任务（子 agent）的累计并进来
    pub fn merge(&mut self, o: &TaskAcc) {
        if o.first_ms != 0 && (self.first_ms == 0 || o.first_ms < self.first_ms) {
            self.first_ms = o.first_ms;
        }
        self.last_ms = self.last_ms.max(o.last_ms);
        if self.project.is_empty() {
            self.project = o.project.clone();
        }
        for (m, d) in &o.models {
            let e = self.models.entry(m.clone()).or_default();
            e.tok.add(&d.tok);
            e.cost += d.cost;
            e.unpriced += d.unpriced;
        }
    }
}

/// 任务 id → 累计
pub type Tasks = HashMap<String, TaskAcc>;

/// 记一条用量时所属的任务
#[derive(Clone, Copy, Debug)]
pub struct TaskRef<'a> {
    pub id: &'a str,
    /// 项目文件夹名（不知道时为空）；只在任务还没有名字时采用
    pub project: &'a str,
}

/// 任务页的一行（推给前端）：一个任务 × 各模型
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskModelView {
    pub model: String,
    pub tok: Tok,
    pub cost: f64,
    pub unpriced: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRow {
    pub platform: &'static str,
    pub id: String,
    pub project: String,
    pub first_ms: i64,
    pub last_ms: i64,
    pub models: Vec<TaskModelView>,
}

/// 账本里的任务 → 任务页的行（没有用量的跳过）
pub fn task_rows(platform: &'static str, tasks: &Tasks) -> Vec<TaskRow> {
    tasks
        .iter()
        .filter(|(_, t)| t.total() > 0)
        .map(|(id, t)| TaskRow {
            platform,
            id: id.clone(),
            project: t.project.clone(),
            first_ms: t.first_ms,
            last_ms: t.last_ms,
            models: t
                .models
                .iter()
                .filter(|(_, m)| m.tok.total() > 0)
                .map(|(k, m)| TaskModelView { model: k.clone(), tok: m.tok, cost: m.cost, unpriced: m.unpriced })
                .collect(),
        })
        .collect()
}

/// 工作目录的最后一段（Windows 和 Unix 路径都认）
pub fn folder_name(path: &str) -> String {
    path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("").to_string()
}

/// 最近一次取到的额度 / 余额（不是凭据，可以存盘；重启后先显示它，过了重置时间前端按已重置算）
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct QuotaCache {
    pub observed_ms: i64,
    pub limits: Vec<Limit>,
    pub plan: Option<String>,
    pub balance: Option<Balance>,
    /// 上次尝试联网的时间（成功失败都算），用来限频
    #[serde(default)]
    pub last_attempt_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dup {
    /// 重复记录各字段取最大，补记多出来的部分（Claude 流式输出）
    Max,
    /// 只认第一次（Antigravity、DeepSeek）
    First,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct DayLedger {
    pub version: u32,
    /// 账本从哪天起是完整的（本地日期）；更早的日子显示"无记录"
    pub coverage_start: Option<String>,
    /// 这一天及以前已冻结
    pub frozen_through: Option<String>,
    pub days: Days,
    pub latest_model: Option<String>,
    #[serde(default)]
    pub latest_model_ms: i64,
    /// 键是平台自己定的文件标识（相对路径）
    pub files: HashMap<String, FilePos>,
    /// 去重表：只留没冻结的日子
    pub seen: HashMap<String, Seen>,
    /// 一次性导入外部逐日账本的日期（导过就不再导，见 import.rs）
    #[serde(default)]
    pub imported: Option<String>,
    #[serde(default)]
    pub quota: Option<QuotaCache>,
    /// 按任务（会话）的累计
    #[serde(default)]
    pub tasks: Tasks,
    /// 全量补读完成的日期（Claude：现存日志全部读过一遍；没有这个标记的旧账本会补读一次）
    #[serde(default)]
    pub rebuilt: Option<String>,
    /// 子任务 → 父任务（Antigravity 的子 agent 对话，从对话索引库查到；记下来以后不用再查）
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub task_parent: HashMap<String, String>,
}

impl DayLedger {
    pub fn new() -> Self {
        Self { version: DAY_LEDGER_VERSION, ..Default::default() }
    }

    /// 任务的最上层父任务（没有父任务就是自己；防环）
    pub fn task_root(&self, id: &str) -> String {
        let mut cur = id.to_string();
        for _ in 0..16 {
            match self.task_parent.get(&cur) {
                Some(p) if p != &cur => cur = p.clone(),
                _ => break,
            }
        }
        cur
    }

    /// 把已知是子任务的累计并进最上层父任务。返回是否有变化
    pub fn merge_child_tasks(&mut self) -> bool {
        let kids: Vec<String> = self.tasks.keys().filter(|k| self.task_parent.contains_key(*k)).cloned().collect();
        let mut changed = false;
        for k in kids {
            let root = self.task_root(&k);
            if root == k {
                continue;
            }
            if let Some(acc) = self.tasks.remove(&k) {
                self.tasks.entry(root).or_default().merge(&acc);
                changed = true;
            }
        }
        changed
    }

    pub fn load(path: &Path) -> Self {
        store::load_json(path, |l: &DayLedger| l.version == DAY_LEDGER_VERSION).unwrap_or_else(Self::new)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        store::save_json(path, self)
    }

    fn accepts(&self, day: &str) -> bool {
        self.coverage_start.as_deref().is_none_or(|c| day >= c) && self.frozen_through.as_deref().is_none_or(|f| day > f)
    }

    /// 记一条用量。`key` 用来去重；`task` 是所属任务（会话）；`price(本次计入的部分)` 返回估算成本（None = 没有价格）。
    /// 返回是否有变化。
    #[allow(clippy::too_many_arguments)]
    pub fn add(&mut self, key: Option<String>, ts_ms: i64, model: &str, tok: Tok, dup: Dup, task: Option<TaskRef>, price: impl Fn(&Tok) -> Option<f64>) -> bool {
        let day = day_key(ts_ms);
        if !self.accepts(&day) || tok.total() == 0 {
            return false;
        }
        let model = if model.is_empty() { "unknown" } else { model };
        let (day, model, delta, task_id) = match key {
            None => (day, model.to_string(), tok, task.map(|t| t.id.to_string())),
            Some(k) => match self.seen.get_mut(&k) {
                Some(s) => {
                    if dup == Dup::First {
                        return false;
                    }
                    let m = s.tok.max(&tok);
                    let delta = m.minus(&s.tok);
                    if delta.total() == 0 {
                        return false;
                    }
                    s.tok = m;
                    // 补记到第一次看到它的那天（那天已冻结就不补）
                    if !self.frozen_through.as_deref().is_none_or(|f| s.day.as_str() > f) {
                        return false;
                    }
                    (s.day.clone(), s.model.clone(), delta, s.task.clone())
                }
                None => {
                    let task_id = task.map(|t| t.id.to_string());
                    self.seen.insert(k, Seen { day: day.clone(), model: model.to_string(), tok, task: task_id.clone() });
                    (day, model.to_string(), tok, task_id)
                }
            },
        };
        let cost = price(&delta);
        record(&mut self.days, day, &model, &delta, cost);
        if let Some(id) = task_id {
            let acc = self.tasks.entry(id).or_default();
            acc.record(ts_ms, &model, &delta, cost);
            if let Some(t) = task.filter(|t| !t.project.is_empty() && acc.project.is_empty()) {
                acc.project = t.project.to_string();
            }
        }
        if ts_ms >= self.latest_model_ms && model != "unknown" {
            self.latest_model_ms = ts_ms;
            self.latest_model = Some(model);
        }
        true
    }

    /// 一轮扫描结束：冻结昨天及以前，去重表只留昨天以后的（跨零点的流式重复行还能对上）。
    pub fn freeze(&mut self, now_ms: i64) -> bool {
        let yesterday = prev_day(&day_key(now_ms));
        let keep_from = prev_day(&yesterday);
        let before = self.seen.len();
        self.seen.retain(|_, s| s.day >= keep_from);
        let changed = self.frozen_through.as_deref() != Some(yesterday.as_str()) || self.seen.len() != before;
        if self.frozen_through.as_deref().is_none_or(|f| f < yesterday.as_str()) {
            self.frozen_through = Some(yesterday);
        }
        changed
    }

    /// 累计：账本里全部日子相加；起点是账本起点
    pub fn cumulative(&self) -> Option<(Tok, i64)> {
        let start = self.coverage_start.as_deref()?;
        let mut t = Tok::default();
        for models in self.days.values() {
            for m in models.values() {
                t.add(&m.tok);
            }
        }
        Some((t, day_start_ms(start).unwrap_or(0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::days::local_midnight_days_ago;

    fn t(inp: u64, out: u64) -> Tok {
        Tok { inp, out, ..Default::default() }
    }
    fn total(l: &DayLedger) -> u64 {
        l.days.values().flat_map(|m| m.values()).map(|d| d.tok.total()).sum()
    }

    #[test]
    fn streaming_duplicates_take_max_and_first_only_counts_once() {
        let now = chrono::Utc::now().timestamp_millis();
        let mut l = DayLedger::new();
        l.coverage_start = Some(day_key(local_midnight_days_ago(now, 5)));
        let p = |x: &Tok| Some(x.total() as f64);
        assert!(l.add(Some("m1".into()), now, "model-a", t(10, 1), Dup::Max, None, p));
        assert!(l.add(Some("m1".into()), now, "model-a", t(10, 7), Dup::Max, None, p));
        assert!(!l.add(Some("m1".into()), now, "model-a", t(10, 7), Dup::Max, None, p));
        assert_eq!(total(&l), 17);
        assert!(l.add(Some("s1".into()), now, "model-b", t(3, 3), Dup::First, None, p));
        assert!(!l.add(Some("s1".into()), now, "model-b", t(9, 9), Dup::First, None, p));
        assert_eq!(total(&l), 23);
        assert_eq!(l.latest_model.as_deref(), Some("model-b"));
    }

    #[test]
    fn frozen_and_pre_coverage_days_are_ignored() {
        let now = chrono::Utc::now().timestamp_millis();
        let mut l = DayLedger::new();
        l.coverage_start = Some(day_key(local_midnight_days_ago(now, 3)));
        let three_ago = local_midnight_days_ago(now, 3) + 3_600_000;
        let ten_ago = local_midnight_days_ago(now, 10) + 3_600_000;
        assert!(l.add(Some("a".into()), three_ago, "m", t(5, 0), Dup::First, None, |_| None));
        assert!(!l.add(Some("b".into()), ten_ago, "m", t(5, 0), Dup::First, None, |_| None));
        l.freeze(now);
        // 冻结后，复制过来的旧消息（新键、旧时间）不再计入
        assert!(!l.add(Some("c".into()), three_ago, "m", t(5, 0), Dup::First, None, |_| None));
        assert!(l.add(Some("d".into()), now, "m", t(5, 0), Dup::First, None, |_| None));
        assert_eq!(total(&l), 10);
        // 去重表只留最近两天
        assert!(!l.seen.contains_key("a"));
        let (cum, _) = l.cumulative().unwrap();
        assert_eq!(cum.total(), 10);
    }

    #[test]
    fn tasks_follow_the_same_rules_as_days() {
        let now = chrono::Utc::now().timestamp_millis();
        let mut l = DayLedger::new();
        l.coverage_start = Some(day_key(local_midnight_days_ago(now, 5)));
        let a = Some(TaskRef { id: "task-a", project: "demo-app" });
        let b = Some(TaskRef { id: "task-b", project: "" });
        let p = |x: &Tok| Some(x.total() as f64 / 100.0);
        assert!(l.add(Some("m1".into()), now - 2000, "model-a", t(10, 1), Dup::Max, a, p));
        // 流式重复行补差：记到第一次看到它的任务，哪怕这一行挂在别的任务下
        assert!(l.add(Some("m1".into()), now - 1000, "model-a", t(10, 5), Dup::Max, b, p));
        assert!(l.add(Some("m2".into()), now, "model-b", t(4, 0), Dup::Max, b, p));
        let ta = &l.tasks["task-a"];
        assert_eq!((ta.project.as_str(), ta.total(), ta.first_ms), ("demo-app", 15, now - 2000));
        assert_eq!(l.tasks["task-b"].total(), 4);
        let days: u64 = l.days.values().flat_map(|m| m.values()).map(|d| d.tok.total()).sum();
        assert_eq!(days, l.tasks.values().map(|t| t.total()).sum::<u64>());
        assert_eq!(folder_name("/home/someone/demo-app/"), "demo-app");
        assert_eq!(folder_name(r"C:\work\demo-app"), "demo-app");
    }
}
