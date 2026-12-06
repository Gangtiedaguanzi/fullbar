//! App 自己的 Codex 逐日账本（Codex 会清掉旧会话文件，所以要自己记）。
//! 只增不减：已记下的日子不会因为源文件被删而变少。原子写：先写 .tmp，旧文件留作 .bak，再改名。

use std::collections::HashMap;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub use crate::common::days::{day_key, day_start_ms, local_midnight_days_ago};
use super::parse::{QuotaSnapshot, Tok};

pub const LEDGER_VERSION: u32 = 1;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ThreadState {
    /// 线程在第一个看得到的事件之前已累计的量（继承值）
    pub base: Tok,
    /// 已计入的最高累计值
    pub hw: Tok,
    pub first_ms: i64,
    pub last_ms: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FileState {
    pub offset: u64,
    pub size: u64,
    pub mtime_ms: i64,
    pub thread: String,
    pub model: String,
    pub prev: Option<Tok>,
    #[serde(default)]
    pub old_format: bool,
    /// 线程的项目文件夹名（session_meta 里工作目录的最后一段）
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub project: String,
    /// 记到哪个任务：主会话 id（子 agent 线程的用量算进主会话）；空 = 用线程 id
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub task: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Ledger {
    pub version: u32,
    /// 账本从哪天起是完整的（本地日期）；更早的日子显示"无记录"
    pub coverage_start: Option<String>,
    /// 日期 → 模型 → 用量
    pub days: crate::common::days::Days,
    pub threads: HashMap<String, ThreadState>,
    /// 键是文件名（不含目录），Codex 把文件从 sessions 挪到 archived_sessions 时状态不丢
    pub files: HashMap<String, FileState>,
    pub quota: Option<QuotaSnapshot>,
    pub latest_model: Option<String>,
    #[serde(default)]
    pub latest_model_ms: i64,
    /// 一次性导入外部账本的日期（导过就不再导）
    #[serde(default)]
    pub imported: Option<String>,
    /// 按任务（线程）× 模型的累计（任务页用），规则和逐日一样
    #[serde(default)]
    pub tasks: crate::common::ledger::Tasks,
    /// 任务明细补读完成的日期（M3 之前的账本没有任务明细，要把现存日志补读一遍）
    #[serde(default)]
    pub tasks_rebuilt: Option<String>,
    /// 压缩会话文件（.jsonl.zst）的起读线：修改时间早于它的不读。新账本 = 账本起点；
    /// 从不认压缩文件的旧版升级上来 = 升级那一刻（旧压缩文件不补读，见 scan.rs 的 scan_once）
    #[serde(default)]
    pub zst_from_ms: Option<i64>,
}

impl Ledger {
    pub fn new() -> Self {
        Self { version: LEDGER_VERSION, ..Default::default() }
    }

    pub fn load(path: &Path) -> Self {
        crate::common::store::load_json(path, |l: &Ledger| l.version == LEDGER_VERSION).unwrap_or_else(Self::new)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        crate::common::store::save_json(path, self)
    }

    pub fn record(&mut self, day: String, model: &str, delta: &Tok, cost: Option<f64>) {
        crate::common::days::record(&mut self.days, day, model, delta, cost);
    }

    /// 全部线程的累计（最高累计 − 继承值），以及最早看到的时间。
    pub fn cumulative(&self) -> Option<(Tok, i64, usize)> {
        if self.threads.is_empty() {
            return None;
        }
        let mut t = Tok::default();
        let mut since = i64::MAX;
        for th in self.threads.values() {
            t.add(&th.hw.minus(&th.base));
            since = since.min(th.first_ms);
        }
        Some((t, since, self.threads.len()))
    }
}

