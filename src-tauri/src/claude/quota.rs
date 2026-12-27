//! Claude 官方额度（用户 2026-12-04 授权 A）：读 Claude Code 登录文件里的 access token，只在内存里用，
//! 请求 `GET https://api.anthropic.com/api/oauth/usage`。App 自己不碰 refresh token、不写登录文件；
//! 令牌不进日志、不进错误信息、不存盘。
//!
//! 续期（用户 2026-12-05 同意"后台续期"）：令牌快过期 / 已过期 / 接口 401 时，在后台用隐藏窗口跑一次
//! `claude --init-only`（只初始化就退出：不发起对话、不耗额度；不加载用户设置、钩子、插件、MCP），
//! 由 Claude Code 自己续期、自己写它的登录文件，App 再重新读。最多每 30 分钟试一次；续不上就显示"需重新登录"。

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;

use crate::common::net::{self, HttpErr};
use crate::common::snapshot::Limit;

const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const OAUTH_BETA: &str = "oauth-2025-04-20";

pub struct Credential {
    token: String,
    pub expires_at_ms: Option<i64>,
    pub plan: Option<String>,
}

/// 登录文件候选位置：设了 `$CLAUDE_CONFIG_DIR` 就只看那里（和 Claude Code 自己一样），否则 `~/.claude/.credentials.json`
pub fn credential_paths() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(d) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        for part in d.to_string_lossy().split(',') {
            let p = PathBuf::from(part.trim());
            if p.is_absolute() {
                v.push(p.join(".credentials.json"));
            }
        }
    }
    if v.is_empty() {
        if let Some(h) = dirs::home_dir() {
            v.push(h.join(".claude").join(".credentials.json"));
        }
    }
    v
}

pub fn parse_credential(raw: &str) -> Option<Credential> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let o = v.get("claudeAiOauth").unwrap_or(&v);
    let token = o.get("accessToken")?.as_str()?.trim();
    if token.is_empty() {
        return None;
    }
    Some(Credential {
        token: token.to_string(),
        expires_at_ms: o.get("expiresAt").and_then(Value::as_i64),
        plan: plan_label(o.get("subscriptionType").and_then(Value::as_str), o.get("rateLimitTier").and_then(Value::as_str)),
    })
}

fn plan_label(sub: Option<&str>, tier: Option<&str>) -> Option<String> {
    let plan: String = sub.map(str::trim).filter(|s| !s.is_empty())?.chars().take(32).collect();
    // 降级后 subscriptionType 可能先变成 pro，不能给它拼上残留的 max_5x。
    let mult = tier.filter(|t| t.split(['_', '-']).any(|s| s.eq_ignore_ascii_case("max"))).and_then(tier_multiplier);
    Some(match mult {
        Some(m) if plan.eq_ignore_ascii_case("max") => format!("{plan} {m}"),
        _ => plan,
    })
}

/// 手动刷新仅反序列化套餐字段，忽略令牌和其他内容。完整的授权读取仅留给原有的额度流程。
fn parse_local_plan(raw: &str) -> Option<String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Fields {
        subscription_type: Option<String>,
        rate_limit_tier: Option<String>,
    }
    #[derive(Deserialize)]
    struct Login {
        #[serde(rename = "claudeAiOauth")]
        oauth: Option<Fields>,
    }
    let fields = match serde_json::from_str::<Login>(raw).ok()?.oauth {
        Some(fields) => fields,
        None => serde_json::from_str::<Fields>(raw).ok()?,
    };
    plan_label(fields.subscription_type.as_deref(), fields.rate_limit_tier.as_deref())
}

pub fn local_plan() -> Option<String> {
    read_plan_from(credential_paths(), || from_keychain(parse_local_plan))
}

fn read_plan_from(paths: Vec<PathBuf>, fallback: impl FnOnce() -> Option<String>) -> Option<String> {
    // 当前记录没有套餐字段时不能再去另一个账户找名称。
    for path in paths {
        match std::fs::read_to_string(path) {
            Ok(text) => return parse_local_plan(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return None,
        }
    }
    fallback()
}

pub fn load_credential() -> Option<Credential> {
    credential_paths()
        .into_iter()
        .find_map(|p| std::fs::read_to_string(p).ok().and_then(|t| parse_credential(&t)))
        .or_else(|| from_keychain(parse_credential))
}

/// Mac 上 Claude Code 用系统自带的 `security` 命令把登录信息存进钥匙串（通用密码，服务名 "Claude Code-credentials"，
/// 账户 = 登录用户名），内容和 Windows 的 .credentials.json 一样。这个条目只信任创建它的 `security` 命令，
/// 所以也用它来读：不弹"输入钥匙串密码"的窗（App 自己直接读会弹，而且换一个版本、重编译一次就要再弹）。
/// 用户 2026-12-05 同意读这一条：只在内存里用来查额度，不存盘、不打日志。读不到返回 None（Claude 页显示"未登录"）。
#[cfg(target_os = "macos")]
fn from_keychain<T>(parse: fn(&str) -> Option<T>) -> Option<T> {
    let raw = security_find(true)?;
    let raw = raw.trim();
    // 内容里有非 ASCII 字符时 `security -w` 输出十六进制
    parse(raw).or_else(|| parse(&String::from_utf8(hex_decode(raw)?).ok()?))
}

/// Mac：钥匙串里有没有 Claude Code 的登录（只看条目在不在，不读内容，不弹窗）
#[cfg(target_os = "macos")]
fn keychain_has_login() -> bool {
    security_find(false).is_some()
}

#[cfg(not(target_os = "macos"))]
fn keychain_has_login() -> bool {
    false
}

/// 本机有没有 Claude Code 的登录（只看在不在，不读内容）：登录文件；Mac 上再看钥匙串条目
pub fn has_login() -> bool {
    credential_paths().iter().any(|p| p.is_file()) || keychain_has_login()
}

#[cfg(target_os = "macos")]
const KEYCHAIN_SERVICE: &str = "Claude Code-credentials";

/// 跑一次 `security find-generic-password`：secret = true 时带 -w 取内容，否则只看条目在不在。
/// 最多等 30 秒（条目不是 Claude Code 现在的做法建的时，系统可能弹窗问，给用户留时间），超时结束它返回 None。
#[cfg(target_os = "macos")]
fn security_find(secret: bool) -> Option<String> {
    let user = std::env::var("USER").ok().filter(|u| !u.is_empty())?;
    let mut cmd = Command::new("/usr/bin/security");
    cmd.args(["find-generic-password", "-s", KEYCHAIN_SERVICE, "-a", &user]);
    if secret {
        cmd.arg("-w");
    }
    let child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let pid = child.id() as libc::pid_t;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait_with_output());
    });
    match rx.recv_timeout(Duration::from_secs(30)) {
        Ok(Ok(out)) if out.status.success() => String::from_utf8(out.stdout).ok(),
        Ok(_) => None,
        Err(_) => {
            unsafe { libc::kill(pid, libc::SIGKILL) };
            None
        }
    }
}

/// "7b22..." → 字节；不是偶数长度的十六进制串返回 None
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn hex_decode(s: &str) -> Option<Vec<u8>> {
    if s.is_empty() || s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

#[cfg(not(target_os = "macos"))]
fn from_keychain<T>(_parse: fn(&str) -> Option<T>) -> Option<T> {
    None
}

/// "default_claude_max_20x" → "20x"；没有倍数返回 None
pub fn tier_multiplier(tier: &str) -> Option<String> {
    let last = tier.rsplit(['_', '-']).next()?;
    let n = last.strip_suffix('x')?;
    (!n.is_empty() && n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit())).then(|| format!("{n}x"))
}

/// 提前这么久就续期，免得请求时刚好过期
const RENEW_AHEAD_MS: i64 = 5 * 60_000;
const RENEW_TIMEOUT: Duration = Duration::from_secs(30);

/// 有登录信息、且令牌已过期或 5 分钟内过期
pub fn expires_soon(now_ms: i64) -> bool {
    load_credential().and_then(|c| c.expires_at_ms).is_some_and(|e| e <= now_ms + RENEW_AHEAD_MS)
}

/// 在这些目录里找 claude 可执行文件
pub fn find_program(dirs: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) { &["claude.exe", "claude.cmd"] } else { &["claude"] };
    dirs.into_iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

pub fn program() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).filter(|d| d.is_absolute()).collect()).unwrap_or_default();
    if let Some(h) = dirs::home_dir() {
        dirs.push(h.join(".local").join("bin"));
    }
    #[cfg(windows)]
    {
        if let Some(local) = dirs::data_local_dir() {
            dirs.push(local.join("Microsoft").join("WinGet").join("Links"));
            dirs.push(local.join("Programs").join("Claude"));
        }
        if let Some(roaming) = dirs::data_dir() {
            dirs.push(roaming.join("npm"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
        dirs.push(PathBuf::from("/usr/local/bin"));
        if let Some(h) = dirs::home_dir() {
            // 旧版"本地安装"的位置
            dirs.push(h.join(".claude").join("local"));
        }
        // 只装了 Claude 桌面 App、在它里面用 Claude Code 的：桌面 App 自带一份完整的 Claude Code，用它来连接 / 续期，
        // 免得用户再装一遍命令行
        if let Some(d) = desktop_bundled_dir() {
            dirs.push(d);
        }
    }
    find_program(dirs)
}

/// Claude 桌面 App 自带的 Claude Code：`~/Library/Application Support/Claude/claude-code/<版本>/<哈希>/claude.app/Contents/MacOS`，
/// 取版本号最大的那份
#[cfg(target_os = "macos")]
fn desktop_bundled_dir() -> Option<PathBuf> {
    let root = dirs::data_dir()?.join("Claude").join("claude-code");
    let mut versions: Vec<(Vec<u64>, PathBuf)> = std::fs::read_dir(&root)
        .ok()?
        .flatten()
        .filter_map(|e| Some((version_key(e.file_name().to_str()?)?, e.path())))
        .collect();
    versions.sort();
    versions.into_iter().rev().find_map(|(_, v)| {
        std::fs::read_dir(v).ok()?.flatten().map(|e| e.path().join("claude.app").join("Contents").join("MacOS")).find(|d| d.join("claude").is_file())
    })
}

/// "2.1.335" → [2, 1, 335]；不是这种形式的返回 None
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn version_key(s: &str) -> Option<Vec<u64>> {
    let v: Option<Vec<u64>> = s.split('.').map(|p| p.parse().ok()).collect();
    v.filter(|v| v.len() >= 2)
}

/// 让 Claude Code 自己续期：后台跑一次 `claude --init-only`，最多等 30 秒，再看令牌是否已更新。
/// 超时不杀进程（续期写到一半被杀可能让 refresh token 作废），让它自己跑完。
pub fn renew(now_ms: i64) -> bool {
    let Some(exe) = program() else { return false };
    let mut cmd = cli_command(&exe);
    cmd.args(["--safe-mode", "--setting-sources", "", "--no-chrome", "--strict-mcp-config", "--tools", "", "--init-only"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let Ok(mut child) = cmd.spawn() else { return false };
    let t0 = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if t0.elapsed() < RENEW_TIMEOUT => std::thread::sleep(Duration::from_millis(250)),
            _ => return false,
        }
    }
    load_credential().and_then(|c| c.expires_at_ms).is_some_and(|e| e > now_ms + RENEW_AHEAD_MS)
}

/// 在后台跑 claude 命令行：临时目录里、不弹窗口、不自动更新，
/// 只用订阅登录（去掉会让它改用 API key / 其他服务商的环境变量，以及"嵌套会话"标记）
pub(crate) fn cli_command(exe: &std::path::Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.current_dir(std::env::temp_dir()).env("DISABLE_AUTOUPDATER", "1");
    for k in [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_BASE_URL",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_VERTEX",
        "CLAUDE_CODE_USE_FOUNDRY",
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
    ] {
        cmd.env_remove(k);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

fn pct(v: &Value) -> Option<f64> {
    let n = v.as_f64().or_else(|| v.as_str()?.parse().ok())?;
    n.is_finite().then(|| n.clamp(0.0, 100.0))
}

fn reset_ms(v: Option<&Value>) -> Option<i64> {
    v.and_then(Value::as_str).and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()).map(|d| d.timestamp_millis())
}

/// 解析 oauth/usage。新版接口有 `limits` 数组（12-05 实测）：
/// - kind=session → 5 小时；kind=weekly_all → 本周（全部模型）；
/// - kind=weekly_scoped 且 scope.model.display_name 有值 → 该模型的本周限额（如"Fable 本周"）。
/// 账号有哪几项就显示哪几项：没有 5 小时限制的档位就没有那一行，没有按模型限额的档位就只有本周。
/// 没有 `limits` 时退回旧字段 five_hour / seven_day / seven_day_opus / seven_day_sonnet。
pub fn parse_usage(v: &Value) -> Vec<Limit> {
    if let Some(arr) = v.get("limits").and_then(Value::as_array) {
        let mut out: Vec<Limit> = Vec::new();
        for x in arr {
            let kind = x.get("kind").and_then(Value::as_str).unwrap_or("");
            let Some(used) = x.get("percent_precise").or_else(|| x.get("percent")).and_then(pct) else { continue };
            let resets = reset_ms(x.get("resets_at"));
            let (id, label, mins) = match kind {
                "session" => ("five_hour".to_string(), "5 小时".to_string(), 300),
                "weekly_all" => ("seven_day".to_string(), "本周".to_string(), 10080),
                k if k.starts_with("weekly") => {
                    let name = x.pointer("/scope/model/display_name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty() && s.len() <= 32);
                    let Some(name) = name else { continue };
                    (format!("seven_day_{}", name.to_ascii_lowercase().replace(' ', "_")), format!("{name} 本周"), 10080)
                }
                _ => continue,
            };
            if !out.iter().any(|l| l.id == id) {
                out.push(Limit { id, label, used_percent: used, window_minutes: Some(mins), resets_at_ms: resets });
            }
        }
        // 顺序：本周、5 小时、各模型
        out.sort_by_key(|l| match l.id.as_str() {
            "seven_day" => 0,
            "five_hour" => 1,
            _ => 2,
        });
        if !out.is_empty() {
            return out;
        }
    }
    parse_legacy(v)
}

fn parse_legacy(v: &Value) -> Vec<Limit> {
    let spec: [(&str, &str, u64); 4] = [
        ("seven_day", "本周", 10080),
        ("five_hour", "5 小时", 300),
        ("seven_day_opus", "Opus 本周", 10080),
        ("seven_day_sonnet", "Sonnet 本周", 10080),
    ];
    spec.iter()
        .filter_map(|(k, label, mins)| {
            let w = v.get(*k)?;
            let used = pct(w.get("utilization")?)?;
            let resets = reset_ms(w.get("resets_at"));
            Some(Limit { id: (*k).into(), label: (*label).into(), used_percent: used, window_minutes: Some(*mins), resets_at_ms: resets })
        })
        .collect()
}

pub enum Fetch {
    Ok(Vec<Limit>),
    /// 没找到登录信息
    Login,
    /// 过期或 401 / 403
    Expired,
    /// 连不上、超时、服务器出错（例如刚合盖唤醒还没联网）：过一会儿就可以再试
    Error,
    /// 429：官方接口让我们慢一点，照常隔 10 分钟再试
    RateLimited,
}

/// 额度接口失败不代表本机的套餐信息也失效，两者独立返回。
pub fn fetch(now_ms: i64) -> (Fetch, Option<String>) {
    let Some(cred) = load_credential() else { return (Fetch::Login, None) };
    (request_limits(&cred, now_ms), cred.plan)
}

fn request_limits(cred: &Credential, now_ms: i64) -> Fetch {
    if cred.expires_at_ms.is_some_and(|e| e <= now_ms) {
        return Fetch::Expired;
    }
    let Some(c) = net::client() else { return Fetch::Error };
    match net::get_json(&c, USAGE_URL, &cred.token, &[("anthropic-beta", OAUTH_BETA)]) {
        Ok(v) => {
            let limits = parse_usage(&v);
            if limits.is_empty() { Fetch::Error } else { Fetch::Ok(limits) }
        }
        Err(HttpErr::Unauthorized) => Fetch::Expired,
        Err(HttpErr::RateLimited) => Fetch::RateLimited,
        Err(HttpErr::Other) => Fetch::Error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_hex_keychain_output() {
        assert_eq!(hex_decode("7b7d").as_deref(), Some(&b"{}"[..]));
        assert_eq!(hex_decode("7b7"), None);
        assert_eq!(hex_decode("zz"), None);
        assert_eq!(hex_decode(""), None);
        let raw = r#"{"claudeAiOauth":{"accessToken":"t","subscriptionType":"pro"}}"#;
        let hex: String = raw.bytes().map(|b| format!("{b:02x}")).collect();
        let c = parse_credential(&String::from_utf8(hex_decode(&hex).unwrap()).unwrap()).unwrap();
        assert_eq!(c.plan.as_deref(), Some("pro"));
    }

    #[test]
    fn picks_newest_bundled_version() {
        assert_eq!(version_key("2.1.335"), Some(vec![2, 1, 335]));
        assert!(version_key("2.1.335") > version_key("2.1.40"));
        assert_eq!(version_key("latest"), None);
        assert_eq!(version_key("7"), None);
    }

    #[test]
    fn parses_windows_and_per_model_limits() {
        let v: Value = serde_json::from_str(
            r#"{"five_hour":{"utilization":22.0,"resets_at":"2026-01-02T03:00:00+00:00"},
                "seven_day":{"utilization":"46","resets_at":"2026-01-05T00:00:00Z"},
                "seven_day_opus":{"utilization":63.4,"resets_at":null},
                "seven_day_sonnet":null,
                "extra_usage":{"is_enabled":false}}"#,
        )
        .unwrap();
        let l = parse_usage(&v);
        assert_eq!(l.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["seven_day", "five_hour", "seven_day_opus"]);
        assert_eq!(l[1].used_percent, 22.0);
        assert_eq!(l[0].used_percent, 46.0);
        assert!(l[2].resets_at_ms.is_none());
    }

    /// 开发核对：真跑一次续期命令，看它多久退出、令牌过期时间有没有变。默认跳过。
    #[test]
    #[ignore]
    fn try_real_renewal() {
        let exp = || load_credential().and_then(|c| c.expires_at_ms);
        let before = exp();
        let t0 = Instant::now();
        let ok = renew(chrono::Utc::now().timestamp_millis());
        let fmt = |e: Option<i64>| e.map(|ms| chrono::DateTime::from_timestamp_millis(ms).unwrap().with_timezone(&chrono::Local).format("%m-%d %H:%M").to_string());
        println!("renew ok={ok} took={:.1}s expires before={:?} after={:?}", t0.elapsed().as_secs_f64(), fmt(before), fmt(exp()));
    }

    /// 开发核对：列出额度接口返回的字段名（对象只列子字段名和 utilization，不打印令牌）。默认跳过。
    #[test]
    #[ignore]
    fn print_real_usage_keys() {
        let Some(cred) = load_credential() else { return println!("no credential") };
        let Some(c) = net::client() else { return };
        match net::get_json(&c, USAGE_URL, &cred.token, &[("anthropic-beta", OAUTH_BETA)]) {
            Ok(Value::Object(m)) => {
                for (k, v) in m {
                    let desc = match &v {
                        Value::Object(o) => format!("{{{}}} utilization={:?}", o.keys().cloned().collect::<Vec<_>>().join(","), o.get("utilization")),
                        Value::Null => "null".into(),
                        other => format!("<{}>", if other.is_array() { "array" } else { "scalar" }),
                    };
                    println!("{k}: {desc}");
                }
                println!("plan label: {:?}", cred.plan);
                // 展开 limits 和 seven_day_breakdown.rows：只打印数字、布尔和短字符串
                fn brief(v: &Value) -> String {
                    match v {
                        Value::Object(o) => o
                            .iter()
                            .map(|(k, x)| match x {
                                Value::String(s) if s.len() <= 48 => format!("{k}={s}"),
                                Value::Number(n) => format!("{k}={n}"),
                                Value::Bool(b) => format!("{k}={b}"),
                                Value::Null => format!("{k}=null"),
                                Value::Object(_) => format!("{k}={{{}}}", brief(x)),
                                _ => format!("{k}=<..>"),
                            })
                            .collect::<Vec<_>>()
                            .join(" "),
                        _ => "<..>".into(),
                    }
                }
                let v = net::get_json(&c, USAGE_URL, &cred.token, &[("anthropic-beta", OAUTH_BETA)]).unwrap_or(Value::Null);
                for (i, x) in v.get("limits").and_then(Value::as_array).into_iter().flatten().enumerate() {
                    println!("limits[{i}]: {}", brief(x));
                }
                for (i, x) in v.pointer("/seven_day_breakdown/rows").and_then(Value::as_array).into_iter().flatten().enumerate() {
                    println!("breakdown[{i}]: {}", brief(x));
                }
            }
            Ok(_) => println!("not an object"),
            Err(e) => println!("error {e:?}"),
        }
    }

    #[test]
    fn finds_cli_in_given_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let name = if cfg!(windows) { "claude.exe" } else { "claude" };
        std::fs::write(dir.path().join(name), b"").unwrap();
        assert_eq!(find_program([PathBuf::from("/nonexistent-dir"), dir.path().to_path_buf()]), Some(dir.path().join(name)));
        assert_eq!(find_program([PathBuf::from("/nonexistent-dir")]), None);
    }

    /// 各档位的虚构样例：Pro（5 小时 + 本周）、Max（再加按模型限额）、最高档（没有 5 小时）、只有 5 小时的档位
    #[test]
    fn limits_array_covers_tiers() {
        let lim = |kind: &str, pct: f64, model: Option<&str>| {
            let scope = model.map_or("null".to_string(), |m| format!(r#"{{"model":{{"display_name":"{m}","id":null}},"surface":null}}"#));
            format!(r#"{{"group":"x","is_active":false,"kind":"{kind}","percent":{pct},"percent_precise":{pct},"resets_at":"2026-01-08T00:00:00+00:00","scope":{scope},"severity":"normal"}}"#)
        };
        let resp = |items: Vec<String>| -> Value { serde_json::from_str(&format!(r#"{{"five_hour":null,"seven_day":null,"limits":[{}]}}"#, items.join(","))).unwrap() };
        let ids = |l: &[Limit]| l.iter().map(|x| x.id.clone()).collect::<Vec<_>>();

        let pro = parse_usage(&resp(vec![lim("session", 15.5, None), lim("weekly_all", 33.1, None)]));
        assert_eq!(ids(&pro), ["seven_day", "five_hour"]);
        assert!((pro[0].used_percent - 33.1).abs() < 1e-9);

        let max = parse_usage(&resp(vec![lim("session", 16.0, None), lim("weekly_all", 34.0, None), lim("weekly_scoped", 29.0, Some("Fable")), lim("weekly_scoped", 50.0, Some("Opus"))]));
        assert_eq!(ids(&max), ["seven_day", "five_hour", "seven_day_fable", "seven_day_opus"]);
        assert_eq!(max[2].label, "Fable 本周");

        let top = parse_usage(&resp(vec![lim("weekly_all", 10.0, None), lim("weekly_scoped", 5.0, Some("Fable"))]));
        assert_eq!(ids(&top), ["seven_day", "seven_day_fable"]);

        let session_only = parse_usage(&resp(vec![lim("session", 70.0, None)]));
        assert_eq!(ids(&session_only), ["five_hour"]);

        // 不认识的种类、没有模型名的按范围限额跳过；空数组退回旧字段
        let odd = parse_usage(&resp(vec![lim("monthly_mystery", 1.0, None), lim("weekly_scoped", 1.0, None), lim("weekly_all", 2.0, None)]));
        assert_eq!(ids(&odd), ["seven_day"]);
        let legacy: Value = serde_json::from_str(r#"{"limits":[],"seven_day":{"utilization":20,"resets_at":null}}"#).unwrap();
        assert_eq!(ids(&parse_usage(&legacy)), ["seven_day"]);
    }

    #[test]
    fn local_plan_only_needs_subscription_fields() {
        assert_eq!(parse_local_plan(r#"{"claudeAiOauth":{"subscriptionType":"pro","rateLimitTier":"default_claude_max_5x","ignored":23}}"#).as_deref(), Some("pro"));
        assert_eq!(parse_local_plan(r#"{"subscriptionType":"max","rateLimitTier":"default_claude_max_20x"}"#).as_deref(), Some("max 20x"));
        assert_eq!(parse_local_plan(r#"{"claudeAiOauth":{}}"#), None);
        assert_eq!(parse_local_plan("not json"), None);
    }

    #[test]
    fn missing_plan_never_falls_through_to_another_account() {
        let temp = tempfile::tempdir().unwrap();
        let active = temp.path().join("synthetic.json");
        std::fs::write(&active, r#"{"claudeAiOauth":{}}"#).unwrap();
        assert_eq!(read_plan_from(vec![active], || panic!("unexpected fallback")), None);
    }

    #[test]
    fn plan_label_includes_tier_multiplier() {
        let c = |sub: &str, tier: &str| parse_credential(&format!(r#"{{"claudeAiOauth":{{"accessToken":"synthetic","subscriptionType":"{sub}","rateLimitTier":"{tier}"}}}}"#)).unwrap().plan;
        assert_eq!(c("max", "default_claude_max_20x").as_deref(), Some("max 20x"));
        assert_eq!(c("max", "default_claude_max_5x").as_deref(), Some("max 5x"));
        assert_eq!(c("pro", "default_claude_ai").as_deref(), Some("pro"));
        assert_eq!(c("pro", "default_claude_max_5x").as_deref(), Some("pro"));
        assert_eq!(c(" Max ", "default_claude_max_5x").as_deref(), Some("Max 5x"));
        assert_eq!(c(" ", "default_claude_max_20x"), None);
        assert_eq!(tier_multiplier("x"), None);
    }

    #[test]
    fn credential_reads_only_token_expiry_and_plan() {
        let c = parse_credential(r#"{"claudeAiOauth":{"accessToken":"synthetic","refreshToken":"x","expiresAt":1800000000000,"subscriptionType":"max"}}"#).unwrap();
        assert_eq!(c.plan.as_deref(), Some("max"));
        assert_eq!(c.expires_at_ms, Some(1_800_000_000_000));
        assert!(parse_credential(r#"{"claudeAiOauth":{"accessToken":""}}"#).is_none());
    }
}
