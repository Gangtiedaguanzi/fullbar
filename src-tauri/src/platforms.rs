//! 平台顺序、ID 和授权键来自前后端共用的登记表。只在这里绑定 Rust 的探测和读取函数。
//! 登记表编进程序，加载时不探测本机，也不创建读取器。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{atomic::AtomicBool, Arc, LazyLock};

use crate::common::service::Source;
use crate::{agent_db, agy, claude, codex, ds, grok, workbuddy};

#[derive(serde::Deserialize)]
struct Entry<'a> {
    order: u16,
    #[serde(borrow)]
    quota: Option<&'a str>,
}

pub struct Platform {
    pub id: &'static str,
    /// 与 id 相同表示额度随本机记录授权，None 表示只支持用量。
    pub quota: Option<&'static str>,
    pub installed: fn() -> bool,
    pub create: fn(PathBuf, Arc<AtomicBool>) -> Box<dyn Source>,
}

impl Platform {
    pub fn ledger(&self) -> String {
        format!("{}-ledger.json", self.id)
    }

    fn bind(id: &'static str, entry: Entry<'static>) -> Self {
        let quota = entry.quota;
        match id {
            "codex" => Self {
                id, quota,
                installed: || codex::scan::codex_home().is_some_and(|p| p.is_dir()),
                create: |path, _| Box::new(codex::CodexSource::new(path)),
            },
            "claude" => Self {
                id, quota,
                installed: || claude::roots().iter().any(|p| p.is_dir()),
                create: |path, renew| Box::new(claude::ClaudeSource::new(path, renew)),
            },
            "agy" => Self {
                id, quota,
                installed: || agy::homes().iter().any(|(p, _)| p.is_dir()),
                create: |path, _| Box::new(agy::AgySource::new(path)),
            },
            "ds" => Self {
                id, quota,
                installed: || ds::home().is_some_and(|p| p.is_dir()),
                create: |path, _| Box::new(ds::DsSource::new(path)),
            },
            "grok" => Self {
                id, quota,
                installed: grok::installed,
                create: |path, _| Box::new(grok::GrokSource::new(path)),
            },
            "zcode" => Self {
                id, quota,
                installed: || agent_db::Kind::ZCode.installed(),
                create: |path, _| Box::new(agent_db::AgentDb::new(agent_db::Kind::ZCode, path)),
            },
            "minimax" => Self {
                id, quota,
                installed: || agent_db::Kind::MiniMax.installed(),
                create: |path, _| Box::new(agent_db::AgentDb::new(agent_db::Kind::MiniMax, path)),
            },
            "workbuddy" => Self {
                id, quota,
                installed: workbuddy::installed,
                create: |path, _| Box::new(workbuddy::WorkBuddy::new(path)),
            },
            _ => panic!("missing platform adapter: {id}"),
        }
    }
}

pub static PLATFORMS: LazyLock<Vec<Platform>> = LazyLock::new(|| {
    let entries: BTreeMap<&str, Entry> = serde_json::from_str(include_str!("../../src/platforms.json"))
        .expect("invalid platform registry");
    let mut entries: Vec<_> = entries.into_iter().collect();
    entries.sort_by_key(|(_, e)| e.order);
    entries.into_iter().map(|(id, e)| Platform::bind(id, e)).collect()
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v010_platforms_keep_their_order_ledgers_and_permissions() {
        let rows: Vec<_> = PLATFORMS.iter().map(|p| (p.id, p.ledger(), p.quota)).collect();
        assert_eq!(rows, [
            ("codex", "codex-ledger.json".into(), Some("codex")),
            ("claude", "claude-ledger.json".into(), Some("claudeQuota")),
            ("agy", "agy-ledger.json".into(), Some("agyQuota")),
            ("ds", "ds-ledger.json".into(), Some("dsBalance")),
            ("grok", "grok-ledger.json".into(), None),
            ("workbuddy", "workbuddy-ledger.json".into(), None),
            ("zcode", "zcode-ledger.json".into(), None),
            ("minimax", "minimax-ledger.json".into(), None),
        ]);
    }
}
