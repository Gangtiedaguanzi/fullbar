//! 授权：每个平台读什么、连什么，由用户在首次启动的欢迎页里一次同意（也可以单独关掉某项），设置里随时能改。
//! 存在 App 自己的 settings.json 里。还没同意之前（欢迎页还开着）任何平台都不读、不联网。
//!
//! 升级上来的老用户（M4 之前就装过、已经在用）：之前用过的各项视为已同意，不再弹欢迎页；
//! 只有"读 DeepSeek Harness 保存的 key"这一项默认关（这台开发机的用户说过不读那个文件）。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{LazyLock, RwLock};

use serde::de::{Error, IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Serialize};

use super::snapshot::PlatformSnapshot;
use crate::platforms::PLATFORMS;

/// 设置文件和前端继续使用 0.1.0 的扁平键。没有授权时、设置缺项时一律关闭。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Consent {
    #[serde(flatten, deserialize_with = "read_grants")]
    grants: BTreeMap<&'static str, bool>,
    /// 读 DeepSeek Harness 保存的 API key
    pub ds_harness_key: bool,
    /// 检查更新：github.com
    pub updates: bool,
}

fn grant_keys() -> impl Iterator<Item = &'static str> {
    PLATFORMS.iter().flat_map(|p| std::iter::once(p.id).chain(p.quota.filter(|&q| q != p.id)))
}

fn read_grants<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<&'static str, bool>, D::Error> {
    // 不能先收进普通 Map，重复键会静默覆盖之前的拒绝。与旧版一样，重复或类型错误时走坏设置处理。
    struct Grants;
    impl<'de> Visitor<'de> for Grants {
        type Value = BTreeMap<&'static str, bool>;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("platform permissions")
        }

        fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            let mut grants = BTreeMap::new();
            while let Some(name) = map.next_key::<String>()? {
                let Some(key) = grant_keys().find(|&k| k == name) else {
                    map.next_value::<IgnoredAny>()?;
                    continue;
                };
                if grants.insert(key, map.next_value::<bool>()?).is_some() {
                    return Err(M::Error::duplicate_field(key));
                }
            }
            for key in grant_keys() {
                grants.entry(key).or_insert(false);
            }
            Ok(grants)
        }
    }
    d.deserialize_map(Grants)
}

impl Consent {
    /// 固定 0.1.0 的预选项，和前端示例共用。新增平台不要追加到旧版文件，缺项按关闭解析。
    pub fn welcome_defaults() -> Self {
        static DEFAULTS: LazyLock<Consent> = LazyLock::new(|| {
            serde_json::from_str(include_str!("../../../src/consent-v010.json")).expect("invalid 0.1.0 consent defaults")
        });
        DEFAULTS.clone()
    }

    /// M4 之前的老用户只继承当时已有的权限，不启用 Harness 的 key 文件。
    pub fn upgraded() -> Self {
        Self { ds_harness_key: false, ..Self::welcome_defaults() }
    }

    pub fn usage(&self, platform: &str) -> bool {
        PLATFORMS.iter().any(|p| p.id == platform) && self.grants.get(platform).copied().unwrap_or(false)
    }

    pub fn quota(&self, platform: &str) -> bool {
        PLATFORMS.iter().find(|p| p.id == platform).and_then(|p| p.quota)
            .and_then(|key| self.grants.get(key)).copied().unwrap_or(false)
    }

    /// 未确认的工具即使带着旧版的预选值，也不能触发日志、额度或子权限。
    pub fn restrict_to(&mut self, reviewed: &BTreeSet<String>, standalone_balance: bool) {
        for p in PLATFORMS.iter().filter(|p| !reviewed.contains(p.id)) {
            self.grants.insert(p.id, false);
            if !(p.id == "ds" && standalone_balance) {
                if let Some(key) = p.quota {
                    self.grants.insert(key, false);
                }
            }
        }
        // 关掉余额时一并撤销子权限，重新开启余额不能自动恢复读取 Harness 的授权。
        if !reviewed.contains("ds") || !self.quota("ds") {
            self.ds_harness_key = false;
        }
    }

    /// 只更新点击的权限，避免较早打开的表单覆盖其他平台的选择。
    pub fn copy_key(&mut self, key: &str, choice: &Self) -> Result<(), String> {
        match key {
            "dsHarnessKey" => self.ds_harness_key = choice.ds_harness_key,
            "updates" => self.updates = choice.updates,
            _ => {
                let name = grant_keys().find(|&k| k == key).ok_or("未知权限")?;
                self.grants.insert(name, choice.grants.get(name).copied().unwrap_or(false));
            }
        }
        Ok(())
    }

    pub fn copy_platform(&mut self, p: &crate::platforms::Platform, choice: &Self) {
        self.grants.insert(p.id, choice.usage(p.id));
        if let Some(key) = p.quota {
            self.grants.insert(key, choice.quota(p.id));
        }
        if p.id == "ds" {
            self.ds_harness_key = choice.ds_harness_key;
        }
    }

    pub fn changed(&self, old: &Self, id: &str) -> bool {
        self.usage(id) != old.usage(id) || self.quota(id) != old.quota(id)
            || (id == "ds" && self.ds_harness_key != old.ds_harness_key)
    }

    /// 推给前端之前：关掉的部分不显示（本机记录关了 → status=off；额度关了 → quotaState=off，不带旧额度）
    pub fn apply(&self, s: &mut PlatformSnapshot) {
        if !self.usage(s.platform) {
            s.status = "off".into();
            s.days.clear();
            s.cumulative = None;
            s.coverage_start = None;
            s.latest_model = None;
            s.progress = None;
            s.failed_files = 0;
        }
        if !self.quota(s.platform) {
            s.quota_state = "off";
            s.quota_observed_ms = None;
            s.limits.clear();
            s.balance = None;
            s.key_source = None;
            s.key_saved = false;
            s.plan = None;
            s.credits = None;
            s.unlimited_credits = false;
        }
    }
}

static CURRENT: RwLock<Option<Consent>> = RwLock::new(None);

/// 当前授权；还没同意（欢迎页没点"开始使用"）时一律为 false
pub fn get() -> Consent {
    CURRENT.read().ok().and_then(|c| c.clone()).unwrap_or_default()
}

/// 长扫描每处理一个文件都要检查，直接在读锁内查，避免逐文件复制授权表。
pub fn revoked(platform: &str) -> bool {
    CURRENT.read().map(|c| c.as_ref().is_some_and(|c| !c.usage(platform))).unwrap_or(true)
}

pub fn decided() -> bool {
    CURRENT.read().map(|c| c.is_some()).unwrap_or(false)
}

pub fn set(c: Option<Consent>) {
    if let Ok(mut cur) = CURRENT.write() {
        *cur = c;
    }
}

/// 数据目录里已经有 M4 之前留下的设置或账本：老用户
pub fn is_existing_install(data_dir: &Path) -> bool {
    data_dir.join("settings.json").is_file() || PLATFORMS.iter().any(|p| data_dir.join(p.ledger()).is_file())
}

/// 改名前的数据目录名：标识从 app.usagecockpit.desktop 改成了 app.fullbar.desktop，数据目录跟着换了位置
pub const LEGACY_DATA_DIR: &str = "app.usagecockpit.desktop";

/// 改名后第一次启动：新数据目录里还没有设置和账本、旁边的旧目录里有，就把旧目录里的文件复制过来。
/// 只复制顶层文件（设置、账本和它们的备份）；缓存之类的子目录不带，旧目录原样留着。返回复制了几个文件。
/// 必须在读设置、任何东西写进数据目录之前调用。
pub fn migrate_legacy_dir(data_dir: &Path) -> usize {
    if is_existing_install(data_dir) {
        return 0;
    }
    let Some(legacy) = data_dir.parent().map(|p| p.join(LEGACY_DATA_DIR)) else { return 0 };
    if legacy == data_dir || !is_existing_install(&legacy) {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(&legacy) else { return 0 };
    if std::fs::create_dir_all(data_dir).is_err() {
        return 0;
    }
    let mut copied = 0;
    for e in entries.flatten() {
        let from = e.path();
        if !from.is_file() || from.extension().is_some_and(|x| x == "tmp") {
            continue;
        }
        let to = data_dir.join(e.file_name());
        if !to.exists() && std::fs::copy(&from, &to).is_ok() {
            copied += 1;
        }
    }
    copied
}

/// 本机装了哪些工具（只看目录和程序在不在，不读任何内容）
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tools {
    #[serde(flatten)]
    platforms: BTreeMap<&'static str, bool>,
    /// 找到了 claude 命令行（能一键连接 / 后台续期）
    pub claude_cli: bool,
    /// 找到了 Claude Code 的登录（Windows：登录文件；Mac：钥匙串条目在不在，不读内容、不弹窗）
    pub claude_login: Option<bool>,
    /// DeepSeek Harness 保存过 key（凭据文件在不在，不打开）
    pub ds_harness_key: bool,
}

impl Tools {
    pub fn installed(&self, id: &str) -> bool {
        self.platforms.get(id).copied().unwrap_or(false) || (id == "claude" && self.claude_cli)
    }
}

pub fn detect() -> Tools {
    let claude_login = Some(crate::claude::quota::has_login());
    Tools {
        platforms: PLATFORMS.iter().map(|p| (p.id, (p.installed)())).collect(),
        claude_cli: crate::claude::quota::program().is_some(),
        claude_login,
        ds_harness_key: crate::ds::balance::harness_file().is_some_and(|p| p.is_file()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn welcome_upgrade_and_undecided_are_separate() {
        let welcome = Consent::welcome_defaults();
        let upgraded = Consent::upgraded();
        let none = Consent::default();
        for id in ["codex", "claude", "agy", "ds"] {
            assert!(welcome.usage(id) && welcome.quota(id));
            assert!(upgraded.usage(id) && upgraded.quota(id));
            assert!(!none.usage(id) && !none.quota(id));
        }
        assert!(welcome.ds_harness_key && welcome.updates);
        assert!(!upgraded.ds_harness_key && upgraded.updates);
        assert!(!none.ds_harness_key && !none.updates);
        assert!(!welcome.usage("claudeQuota") && !welcome.quota("unknown"));
    }

    #[test]
    fn tools_keep_the_flat_keys_without_running_detection() {
        let tools = Tools {
            platforms: PLATFORMS.iter().map(|p| (p.id, p.id == "agy")).collect(),
            claude_cli: true, claude_login: None, ds_harness_key: false,
        };
        let value = serde_json::to_value(tools).unwrap();
        assert_eq!(value["agy"], true);
        assert_eq!(value["claudeCli"], true);
        assert!(value["claudeLogin"].is_null());
        assert_eq!(value["dsHarnessKey"], false);
        assert!(PLATFORMS.iter().all(|p| value[p.id].is_boolean()));
        assert!(value.get("platforms").is_none());
    }

    #[test]
    fn stored_consent_only_allows_explicit_registered_permissions() {
        let c: Consent = serde_json::from_str(r#"{"codex":true,"ds":false,"unknown":true}"#).unwrap();
        assert!(c.usage("codex") && c.quota("codex"));
        assert!(!c.usage("ds") && !c.quota("ds") && !c.ds_harness_key);
        assert!(!c.usage("claude") && !c.quota("claude") && !c.updates);
        assert!(!c.usage("unknown") && !c.quota("unknown"));
        assert!(serde_json::to_value(c).unwrap().get("unknown").is_none());
        assert!(serde_json::from_str::<Consent>(r#"{"claudeQuota":"true"}"#).is_err());
    }

    #[test]
    fn ambiguous_settings_cannot_reenable_a_permission() {
        for value in [
            r#"{"claudeQuota":false,"claudeQuota":true}"#,
            r#"{"codex":false,"codex":true}"#,
            r#"{"dsHarnessKey":false,"dsHarnessKey":true}"#,
            r#"{"updates":false,"updates":true}"#,
        ] {
            assert!(serde_json::from_str::<Consent>(value).is_err(), "{value}");
        }
    }

    #[test]
    fn existing_install_is_detected_by_settings_or_ledgers() {
        let d = tempfile::tempdir().unwrap();
        assert!(!is_existing_install(d.path()));
        std::fs::write(d.path().join("codex-ledger.json"), b"{}").unwrap();
        assert!(is_existing_install(d.path()));
    }

    #[test]
    fn renamed_app_copies_old_data_dir_once() {
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join(LEGACY_DATA_DIR);
        let new = root.path().join("app.fullbar.desktop");
        std::fs::create_dir_all(old.join("backdrop")).unwrap();
        std::fs::write(old.join("settings.json"), b"{\"schema\":4}").unwrap();
        std::fs::write(old.join("claude-ledger.json"), b"{\"version\":1}").unwrap();
        std::fs::write(old.join("claude-ledger.json.bak"), b"{}").unwrap();
        std::fs::write(old.join("codex-ledger.json.tmp"), b"half").unwrap();
        std::fs::write(old.join("backdrop").join("wall.jpg"), b"x").unwrap();

        // 新目录还不存在：顶层文件复制过来，临时文件和子目录不带，旧目录不动
        assert_eq!(migrate_legacy_dir(&new), 3);
        assert_eq!(std::fs::read(new.join("claude-ledger.json")).unwrap(), b"{\"version\":1}");
        assert!(new.join("settings.json").is_file() && new.join("claude-ledger.json.bak").is_file());
        assert!(!new.join("codex-ledger.json.tmp").exists() && !new.join("backdrop").exists());
        assert!(old.join("settings.json").is_file());

        // 新目录里已经有数据：不再复制，也不覆盖
        std::fs::write(new.join("claude-ledger.json"), b"newer").unwrap();
        std::fs::write(old.join("ds-ledger.json"), b"{}").unwrap();
        assert_eq!(migrate_legacy_dir(&new), 0);
        assert_eq!(std::fs::read(new.join("claude-ledger.json")).unwrap(), b"newer");
        assert!(!new.join("ds-ledger.json").exists());

        // 没有旧目录的新用户：什么都不做，也不建目录
        let fresh = tempfile::tempdir().unwrap();
        let dir = fresh.path().join("app.fullbar.desktop");
        assert_eq!(migrate_legacy_dir(&dir), 0);
        assert!(!dir.exists());
    }
}
