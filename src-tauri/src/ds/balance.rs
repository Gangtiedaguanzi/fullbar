//! DeepSeek 余额（用户 2026-12-04 授权 C）：API key 由用户在面板里粘贴，存进系统凭据管理器
//! （Windows 凭据管理器 / macOS 钥匙串）；没有就用 DeepSeek Harness 保存的 key（M4：欢迎页里可勾选，
//! 读 `$DSH_HOME/.credentials.yaml` 的 `refs.DEEPSEEK_API_KEY`），再没有就用环境变量 `DEEPSEEK_API_KEY`。
//! 请求 `GET https://api.deepseek.com/user/balance`，最多每 30 分钟一次。
//! key 只在内存里传进请求头：不进日志、不进错误信息、不回显。

use serde_json::Value;

use crate::common::net::{self, HttpErr};
use crate::common::snapshot::Balance;

const BALANCE_URL: &str = "https://api.deepseek.com/user/balance";
const SERVICE: &str = "usage-cockpit";
const ACCOUNT: &str = "deepseek-api-key";

#[cfg(not(target_os = "macos"))]
fn entry() -> Option<keyring::Entry> {
    keyring::Entry::new(SERVICE, ACCOUNT).ok()
}

/// Mac：用系统自带的 /usr/bin/security 存取钥匙串（和 Claude Code 存登录信息的做法一样）。
/// 钥匙串条目只信任创建它的程序：用 keyring 库存的条目信任 App 自己，而没有开发者签名的 App 每次更新"身份"都会变，
/// 更新后一启动就弹钥匙串授权框；由 security 命令建的条目信任 security 本身，App 怎么更新都不再弹。
/// 旧版存的条目第一次读时还会弹一次（来自"security"），点"始终允许"之后就不再弹。
/// key 经标准输入交给 security（security -i），不出现在命令行参数里（别的程序看得到命令行参数）。
#[cfg(target_os = "macos")]
mod mac {
    use super::{ACCOUNT, SERVICE};
    use std::io::Write;
    use std::process::{Command, Output, Stdio};
    use std::time::Duration;

    /// 跑一次 security；等用户在授权框里点选最多 60 秒，超时就放弃
    fn run(args: &[&str], input: Option<String>) -> Option<Output> {
        let mut child = Command::new("/usr/bin/security")
            .args(args)
            .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
            let _ = stdin.write_all(text.as_bytes());
        }
        let pid = child.id() as libc::pid_t;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(child.wait_with_output());
        });
        match rx.recv_timeout(Duration::from_secs(60)) {
            Ok(Ok(out)) => Some(out),
            Ok(Err(_)) => None,
            Err(_) => {
                unsafe { libc::kill(pid, libc::SIGKILL) };
                None
            }
        }
    }

    /// 只看条目在不在（不读 key，不会弹授权框）
    pub fn exists() -> bool {
        run(&["find-generic-password", "-s", SERVICE, "-a", ACCOUNT], None).is_some_and(|o| o.status.success())
    }

    pub fn read() -> Option<String> {
        let out = run(&["find-generic-password", "-s", SERVICE, "-a", ACCOUNT, "-w"], None)?;
        if !out.status.success() {
            return None;
        }
        String::from_utf8(out.stdout).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }

    pub fn delete() {
        let _ = run(&["delete-generic-password", "-s", SERVICE, "-a", ACCOUNT], None);
    }

    /// 先删旧条目（旧版用 keyring 建的条目信任的是旧 App），再由 security 新建
    pub fn write(key: &str) -> bool {
        delete();
        let cmd = format!("add-generic-password -s {SERVICE} -a {ACCOUNT} -w {key}\n");
        run(&["-i"], Some(cmd)).is_some_and(|o| o.status.success()) && exists()
    }
}

/// key 的格式：不能有空白、不超过 256 个字符。Mac 上经 security -i 的命令行传，只收字母、数字和 - _ .（DeepSeek 的 key 是 sk- 加十六进制）
fn key_ok(k: &str) -> bool {
    !k.is_empty() && k.len() <= 256 && !k.chars().any(char::is_whitespace) && (!cfg!(target_os = "macos") || k.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
}

pub fn save_key(key: &str) -> Result<(), String> {
    let k = key.trim();
    if !key_ok(k) {
        return Err("格式不对".into());
    }
    #[cfg(target_os = "macos")]
    return if mac::write(k) { Ok(()) } else { Err("没能存进钥匙串".into()) };
    #[cfg(not(target_os = "macos"))]
    entry().ok_or("系统凭据管理器不可用")?.set_password(k).map_err(|_| "没能存进系统凭据管理器".to_string())
}

pub fn clear_key() {
    #[cfg(target_os = "macos")]
    mac::delete();
    #[cfg(not(target_os = "macos"))]
    if let Some(e) = entry() {
        let _ = e.delete_credential();
    }
}

fn stored_key() -> Option<String> {
    #[cfg(target_os = "macos")]
    return mac::read();
    #[cfg(not(target_os = "macos"))]
    entry()?.get_password().ok().filter(|k| !k.trim().is_empty())
}

/// 面板里存过 key（不读 key 本身）。Mac 上只看条目在不在，启动时不会弹钥匙串授权框；真正读 key 留到取余额时
fn stored_key_exists() -> bool {
    #[cfg(target_os = "macos")]
    return mac::exists();
    #[cfg(not(target_os = "macos"))]
    stored_key().is_some()
}

fn env_key() -> Option<String> {
    std::env::var("DEEPSEEK_API_KEY").ok().filter(|k| !k.trim().is_empty())
}

/// DeepSeek Harness 的凭据文件（只判断在不在时不打开）
pub fn harness_file() -> Option<std::path::PathBuf> {
    super::home().map(|h| h.join(".credentials.yaml"))
}

/// Harness 保存的 key：只在用户同意后才读（欢迎页 / 设置里的"使用 DeepSeek Harness 的 key"）
fn harness_key() -> Option<String> {
    if !crate::common::consent::get().ds_harness_key {
        return None;
    }
    let p = harness_file()?;
    let meta = std::fs::metadata(&p).ok()?;
    if !meta.is_file() || meta.len() > 64 * 1024 {
        return None;
    }
    parse_harness_key(&std::fs::read_to_string(p).ok()?)
}

/// 从 Harness 的凭据文件里只取 DEEPSEEK_API_KEY。
/// 现行格式（version: 1）：`refs:` 下面缩进的 `DEEPSEEK_API_KEY: <值>`；早期版本是顶层平铺的 `DEEPSEEK_API_KEY: <值>`。
/// 只认单行的普通 / 单引号 / 双引号值；其余行一概不看、不保存。
pub fn parse_harness_key(text: &str) -> Option<String> {
    const NAME: &str = "DEEPSEEK_API_KEY";
    let versioned = text.lines().any(|l| l.starts_with("version:"));
    let mut in_refs = false;
    for line in text.lines() {
        let indented = line.starts_with(' ') || line.starts_with('\t');
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if !indented {
            in_refs = t == "refs:" || t.starts_with("refs: ") && t[5..].trim_start().starts_with('#');
        }
        let wanted = if versioned { indented && in_refs } else { !indented };
        if !wanted {
            continue;
        }
        let Some(rest) = t.strip_prefix(NAME).and_then(|r| r.trim_start().strip_prefix(':')) else { continue };
        let v = rest.trim();
        let v = if let Some(q) = v.strip_prefix('"') {
            q.split('"').next()?
        } else if let Some(q) = v.strip_prefix('\'') {
            q.split('\'').next()?
        } else {
            v.split(" #").next()?.trim()
        };
        let ok = !v.is_empty() && v.len() <= 256 && !v.starts_with(['|', '>', '&', '*', '!']) && !v.chars().any(char::is_whitespace);
        return ok.then(|| v.to_string());
    }
    None
}

/// key 从哪来（不返回 key 本身）：系统凭据（面板里粘贴的）优先，其次 Harness，最后环境变量
pub fn key_source() -> Option<&'static str> {
    if stored_key_exists() {
        Some("keyring")
    } else if harness_key().is_some() {
        Some("harness")
    } else if env_key().is_some() {
        Some("env")
    } else {
        None
    }
}

pub fn parse_balance(v: &Value) -> Option<Balance> {
    let infos = v.get("balance_infos")?.as_array()?;
    let num = |x: Option<&Value>| x.and_then(|x| x.as_f64().or_else(|| x.as_str()?.parse().ok()));
    // 有人民币就用人民币，否则用第一项
    let i = infos.iter().find(|i| i.get("currency").and_then(Value::as_str) == Some("CNY")).or_else(|| infos.first())?;
    Some(Balance {
        amount: num(i.get("total_balance"))?,
        currency: i.get("currency").and_then(Value::as_str).unwrap_or("CNY").to_string(),
        granted: num(i.get("granted_balance")),
        topped_up: num(i.get("topped_up_balance")),
    })
}

pub enum Fetch {
    Ok(Balance),
    NoKey,
    /// key 无效（401 / 403）
    BadKey,
    Error,
}

pub fn fetch() -> Fetch {
    let Some(key) = stored_key().or_else(harness_key).or_else(env_key) else { return Fetch::NoKey };
    let Some(c) = net::client() else { return Fetch::Error };
    match net::get_json(&c, BALANCE_URL, key.trim(), &[]) {
        Ok(v) => parse_balance(&v).map_or(Fetch::Error, Fetch::Ok),
        Err(HttpErr::Unauthorized) => Fetch::BadKey,
        Err(_) => Fetch::Error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_string_amounts_and_prefers_cny() {
        let v: Value = serde_json::from_str(
            r#"{"is_available":true,"balance_infos":[
                {"currency":"USD","total_balance":"1.00","granted_balance":"0.00","topped_up_balance":"1.00"},
                {"currency":"CNY","total_balance":"23.50","granted_balance":"0.00","topped_up_balance":"23.50"}]}"#,
        )
        .unwrap();
        let b = parse_balance(&v).unwrap();
        assert_eq!((b.amount, b.currency.as_str(), b.topped_up), (23.5, "CNY", Some(23.5)));
        // 只有美元余额、只有赠送额度的账号
        let usd: Value = serde_json::from_str(r#"{"is_available":true,"balance_infos":[{"currency":"USD","total_balance":"3.20","granted_balance":"3.20","topped_up_balance":"0.00"}]}"#).unwrap();
        let b = parse_balance(&usd).unwrap();
        assert_eq!((b.amount, b.currency.as_str(), b.granted), (3.2, "USD", Some(3.2)));
        assert!(parse_balance(&serde_json::from_str(r#"{"is_available":false,"balance_infos":[]}"#).unwrap()).is_none());
        assert!(save_key("has space").is_err());
        assert!(save_key("").is_err());
    }

    /// 虚构的 Harness 凭据文件（不读本机真实文件）
    #[test]
    fn harness_key_reads_only_the_deepseek_ref() {
        let v1 = "version: 1\nrefs:\n  OTHER_KEY: nope\n  DEEPSEEK_API_KEY: sk-fake-123 # note\nrecords:\n  DEEPSEEK_API_KEY: wrong-place\n";
        assert_eq!(parse_harness_key(v1).as_deref(), Some("sk-fake-123"));
        assert_eq!(parse_harness_key("version: 1\nrefs:\n  DEEPSEEK_API_KEY: \"sk-quoted\"\n").as_deref(), Some("sk-quoted"));
        assert_eq!(parse_harness_key("version: 1\nrefs:\n  DEEPSEEK_API_KEY: 'sk-single'\n").as_deref(), Some("sk-single"));
        // 早期平铺格式
        assert_eq!(parse_harness_key("DEEPSEEK_API_KEY: sk-flat\n").as_deref(), Some("sk-flat"));
        // 只在 records 下、或带了版本却不在 refs 下：不认
        assert_eq!(parse_harness_key("version: 1\nrecords:\n  DEEPSEEK_API_KEY: sk-x\n"), None);
        assert_eq!(parse_harness_key("version: 1\nDEEPSEEK_API_KEY: sk-top\n"), None);
        // 多行值、空值：不认
        assert_eq!(parse_harness_key("version: 1\nrefs:\n  DEEPSEEK_API_KEY: |\n    sk-block\n"), None);
        assert_eq!(parse_harness_key("version: 1\nrefs:\n  DEEPSEEK_API_KEY:\n"), None);
        assert_eq!(parse_harness_key(""), None);
    }
}
