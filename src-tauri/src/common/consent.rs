//! 授权：每个平台读什么、连什么，由用户在首次启动的欢迎页里一次同意（也可以单独关掉某项），设置里随时能改。
//! 存在 App 自己的 settings.json 里。还没同意之前（欢迎页还开着）任何平台都不读、不联网。
//!
//! 升级上来的老用户（M4 之前就装过、已经在用）：之前用过的各项视为已同意，不再弹欢迎页；
//! 只有"读 DeepSeek Harness 保存的 key"这一项默认关（这台开发机的用户说过不读那个文件）。

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use serde::{Deserialize, Serialize};

use super::snapshot::PlatformSnapshot;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Consent {
    /// Codex 本机日志（用量、额度、套餐都来自本机日志，不联网）
    pub codex: bool,
    /// Claude Code 本机日志
    pub claude: bool,
    /// Claude 额度：读 Claude Code 的登录信息 → api.anthropic.com
    pub claude_quota: bool,
    /// Antigravity 本机记录和项目名
    pub agy: bool,
    /// Antigravity 额度：连本机 language_server（127.0.0.1）
    pub agy_quota: bool,
    /// DeepSeek Harness 本机会话
    pub ds: bool,
    /// DeepSeek 余额：api.deepseek.com
    pub ds_balance: bool,
    /// 读 DeepSeek Harness 保存的 API key（`$DSH_HOME/.credentials.yaml` 里的 DEEPSEEK_API_KEY）
    pub ds_harness_key: bool,
    /// 检查更新：github.com
    pub updates: bool,
}

impl Default for Consent {
    /// 欢迎页的默认勾选：全部打开
    fn default() -> Self {
        Self { codex: true, claude: true, claude_quota: true, agy: true, agy_quota: true, ds: true, ds_balance: true, ds_harness_key: true, updates: true }
    }
}

impl Consent {
    /// 还没同意时：什么都不做
    pub const NONE: Self = Self { codex: false, claude: false, claude_quota: false, agy: false, agy_quota: false, ds: false, ds_balance: false, ds_harness_key: false, updates: false };

    /// M4 之前装过的老用户：之前用过的各项视为已同意；Harness 的 key 文件之前从来不读，保持关
    pub fn upgraded() -> Self {
        Self { ds_harness_key: false, ..Self::default() }
    }

    /// 某个平台的本机记录（日志扫描）
    pub fn usage(&self, platform: &str) -> bool {
        match platform {
            "codex" => self.codex,
            "claude" => self.claude,
            "agy" => self.agy,
            "ds" => self.ds,
            _ => false,
        }
    }

    /// 某个平台的额度 / 余额（Codex 的额度来自本机日志，跟着本机记录走）
    pub fn quota(&self, platform: &str) -> bool {
        match platform {
            "codex" => self.codex,
            "claude" => self.claude_quota,
            "agy" => self.agy_quota,
            "ds" => self.ds_balance,
            _ => false,
        }
    }

    /// 推给前端之前：关掉的部分不显示（本机记录关了 → status=off；额度关了 → quotaState=off，不带旧额度）
    pub fn apply(&self, s: &mut PlatformSnapshot) {
        if !self.usage(s.platform) {
            s.status = "off".into();
        }
        if !self.quota(s.platform) {
            s.quota_state = "off";
            s.limits.clear();
            s.balance = None;
            s.key_source = None;
            s.key_saved = false;
            if s.platform != "codex" {
                s.plan = None;
            }
        }
    }
}

static CURRENT: RwLock<Option<Consent>> = RwLock::new(None);

/// 当前授权；还没同意（欢迎页没点"开始使用"）时一律为 false
pub fn get() -> Consent {
    CURRENT.read().ok().and_then(|c| c.clone()).unwrap_or(Consent::NONE)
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
    ["settings.json", "codex-ledger.json", "claude-ledger.json", "agy-ledger.json", "ds-ledger.json"].iter().any(|f| data_dir.join(f).is_file())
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
    pub codex: bool,
    pub claude: bool,
    /// 找到了 claude 命令行（能一键连接 / 后台续期）
    pub claude_cli: bool,
    /// 找到了 Claude Code 的登录（Windows：登录文件；Mac：钥匙串条目在不在，不读内容、不弹窗）
    pub claude_login: Option<bool>,
    pub agy: bool,
    pub ds: bool,
    /// DeepSeek Harness 保存过 key（凭据文件在不在，不打开）
    pub ds_harness_key: bool,
}

fn any_dir(v: &[PathBuf]) -> bool {
    v.iter().any(|p| p.is_dir())
}

pub fn detect() -> Tools {
    let claude_login = Some(crate::claude::quota::has_login());
    Tools {
        codex: crate::codex::scan::codex_home().is_some_and(|h| h.is_dir()),
        claude: any_dir(&crate::claude::roots()),
        claude_cli: crate::claude::quota::program().is_some(),
        claude_login,
        agy: crate::agy::homes().iter().any(|(p, _)| p.is_dir()),
        ds: crate::ds::home().is_some_and(|h| h.is_dir()),
        ds_harness_key: crate::ds::balance::harness_file().is_some_and(|p| p.is_file()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_default_on_and_upgrade_keeps_harness_off() {
        let c: Consent = serde_json::from_str(r#"{"codex":false}"#).unwrap();
        assert!(!c.codex && c.claude && c.ds_harness_key);
        let u = Consent::upgraded();
        assert!(u.codex && u.claude_quota && u.updates && !u.ds_harness_key);
        assert!(!Consent::NONE.usage("codex") && Consent::default().usage("ds") && !Consent::default().usage("x"));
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
