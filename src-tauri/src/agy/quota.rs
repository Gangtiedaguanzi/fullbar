//! Antigravity 额度（用户 2026-12-04 授权 B）：只看进程名，名字是 language_server 的才读命令行，
//! 从中取 `--csrf_token` 和端口；只连 127.0.0.1，放宽证书校验只用在这个本机客户端上。
//! 进程没变就沿用上次找到的端口和令牌（只在内存里）。
//!
//! 胶囊、菜单栏沿用 Gemini。详情额外展示汇总中有明确标识的第三方池。
//! 额度优先取只读的 `RetrieveUserQuotaSummary`（有"本周 + 5 小时"两个窗口）；旧版没有这个接口时，
//! 退回 `GetUserStatus` 里每个模型的单个额度。套餐名来自 `GetUserStatus`。
//!
//! 2026-12 起这一版 Antigravity 改成从标准输入传令牌，命令行里没有 `--csrf_token`。这时改读本机服务的
//! 登记文件 `~/.gemini/antigravity{,-cli}/daemon/hub_*.json`（用户 2026-12-05 授权）：
//! 只认 pid 和正在运行的 language_server 对得上的那一份（从新到旧，找到就停），取 `csrfToken` 和
//! `httpsPort` / `httpPort`；令牌只在内存里，不打印、不存盘，只连 127.0.0.1。都没有就显示"取不到"。

use std::path::PathBuf;

use serde_json::Value;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::common::net::{self, HttpErr};
use crate::common::snapshot::Limit;

const USER_STATUS_PATH: &str = "/exa.language_server_pb.LanguageServerService/GetUserStatus";
/// 只读的额度汇总（按组、按窗口）。同一服务上还有 ClaimBankedQuotaReset 之类会改账号的接口，一律不调。
const QUOTA_SUMMARY_PATH: &str = "/exa.language_server_pb.LanguageServerService/RetrieveUserQuotaSummary";
const BODY: &str = r#"{"metadata":{"ideName":"antigravity","extensionName":"antigravity","locale":"en"}}"#;

#[derive(Clone)]
struct Server {
    pids: Vec<u32>,
    pid: u32,
    token: Option<String>,
    ports: Vec<u16>,
}

#[derive(Default)]
pub struct Finder {
    cached: Option<Server>,
}

pub enum Fetch {
    Ok(Vec<Limit>, Option<String>),
    NotRunning,
    /// 进程在跑，但命令行里没有令牌（新版 Antigravity）
    NoToken,
    Login,
    Error,
}

/// 命令行参数里取 `--name value` 或 `--name=value`
fn arg(args: &[String], name: &str) -> Option<String> {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == name {
            return it.next().cloned().filter(|v| !v.starts_with("--"));
        }
        if let Some(v) = a.strip_prefix(name).and_then(|r| r.strip_prefix('=')) {
            return Some(v.trim_matches('"').to_string());
        }
    }
    None
}

fn ports_from_args(args: &[String]) -> Vec<u16> {
    ["--extension_server_port", "--https_server_port", "--server_port", "--http_server_port"]
        .iter()
        .filter_map(|n| arg(args, n)?.parse::<u16>().ok())
        .filter(|&p| p != 0)
        .collect()
}

/// 这个进程正在监听的本机端口（命令行里端口是 0、由系统分配时用）
fn listening_ports(pid: u32) -> Vec<u16> {
    #[cfg(windows)]
    let out = {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("netstat").args(["-ano", "-p", "tcp"]).creation_flags(0x0800_0000).output()
    };
    #[cfg(not(windows))]
    let out = std::process::Command::new("lsof").args(["-nP", "-a", "-p", &pid.to_string(), "-iTCP", "-sTCP:LISTEN"]).output();
    let Ok(out) = out else { return Vec::new() };
    let text = String::from_utf8_lossy(&out.stdout);
    let port_of = |addr: &str| addr.trim_matches(|c| c == '[' || c == ']').rsplit(':').next()?.parse::<u16>().ok();
    text.lines()
        .filter_map(|l| {
            let p: Vec<&str> = l.split_whitespace().collect();
            if cfg!(windows) {
                (p.len() >= 5 && p[0].eq_ignore_ascii_case("TCP") && p[3].eq_ignore_ascii_case("LISTENING") && p[4].parse::<u32>().ok() == Some(pid))
                    .then(|| port_of(p[1]))
                    .flatten()
            } else {
                let i = p.iter().position(|x| *x == "(LISTEN)")?;
                (i > 0).then(|| port_of(p[i - 1])).flatten()
            }
        })
        .collect()
}

fn daemon_dirs() -> Vec<PathBuf> {
    let Some(h) = dirs::home_dir() else { return Vec::new() };
    let g = h.join(".gemini");
    vec![g.join("antigravity").join("daemon"), g.join("antigravity-cli").join("daemon")]
}

/// 登记文件内容：只取 pid、端口和令牌
pub fn parse_hub(text: &str) -> Option<(u32, String, Vec<u16>)> {
    let v: Value = serde_json::from_str(text).ok()?;
    let pid = u32::try_from(v.get("pid")?.as_u64()?).ok()?;
    let token = v.get("csrfToken")?.as_str()?.trim().to_string();
    if token.is_empty() {
        return None;
    }
    let ports = ["httpsPort", "httpPort"]
        .iter()
        .filter_map(|k| v.get(*k)?.as_u64().and_then(|p| u16::try_from(p).ok()))
        .filter(|&p| p != 0)
        .collect();
    Some((pid, token, ports))
}

/// 在登记文件里找 pid 是正在运行的 language_server 的那一份（从新到旧，找到就停）
fn hub_lookup(dirs: &[PathBuf], pids: &[u32]) -> Option<(u32, String, Vec<u16>)> {
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = dirs
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|rd| rd.flatten())
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.starts_with("hub_") && n.ends_with(".json")
        })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, p) in files.into_iter().take(40) {
        let Ok(text) = std::fs::read_to_string(&p) else { continue };
        if text.len() > 4096 {
            continue;
        }
        if let Some(h) = parse_hub(&text) {
            if pids.contains(&h.0) {
                return Some(h);
            }
        }
    }
    None
}

impl Finder {
    fn remember(&mut self, s: &Server) {
        // 进程可能先于本机服务登记出现。未就绪时同一 PID 在下次限频查询也要重新找。
        self.cached = (s.token.is_some() && !s.ports.is_empty()).then(|| s.clone());
    }

    fn find(&mut self) -> Option<Server> {
        let mut sys = System::new();
        // 第一步只取进程名
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        let mut pids: Vec<u32> = sys
            .processes()
            .iter()
            .filter(|(_, p)| p.name().to_string_lossy().to_ascii_lowercase().starts_with("language_server"))
            .map(|(pid, _)| pid.as_u32())
            .collect();
        pids.sort_unstable();
        if pids.is_empty() {
            self.cached = None;
            return None;
        }
        if let Some(c) = &self.cached {
            if c.pids == pids {
                return Some(c.clone());
            }
        }
        // 第二步：只对名字匹配的进程读命令行
        let targets: Vec<sysinfo::Pid> = pids.iter().map(|&p| sysinfo::Pid::from_u32(p)).collect();
        sys.refresh_processes_specifics(ProcessesToUpdate::Some(&targets), true, ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always));
        let mut best: Option<Server> = None;
        for pid in &targets {
            let Some(p) = sys.process(*pid) else { continue };
            let args: Vec<String> = p.cmd().iter().map(|s| s.to_string_lossy().to_string()).collect();
            let token = arg(&args, "--csrf_token").filter(|t| !t.is_empty());
            let s = Server { pids: pids.clone(), pid: pid.as_u32(), token, ports: ports_from_args(&args) };
            if best.as_ref().is_none_or(|b| b.token.is_none() && s.token.is_some()) {
                best = Some(s);
            }
        }
        let mut s = best.unwrap_or(Server { pids: pids.clone(), pid: pids[0], token: None, ports: Vec::new() });
        if s.token.is_none() {
            // 新版：命令行里没有令牌，改看本机服务的登记文件
            if let Some((pid, token, ports)) = hub_lookup(&daemon_dirs(), &pids) {
                s = Server { pids: pids.clone(), pid, token: Some(token), ports };
            }
        }
        if s.token.is_some() && s.ports.is_empty() {
            s.ports = listening_ports(s.pid);
        }
        self.remember(&s);
        Some(s)
    }

    pub fn fetch(&mut self) -> Fetch {
        let Some(s) = self.find() else { return Fetch::NotRunning };
        let Some(token) = s.token.as_deref() else { return Fetch::NoToken };
        let Some(c) = net::local_client() else { return Fetch::Error };
        let mut unauthorized = false;
        let call = |url: String| {
            c.post(url)
                .header("Content-Type", "application/json")
                .header("Connect-Protocol-Version", "1")
                .header("X-Codeium-Csrf-Token", token)
                .body(BODY)
                .send()
                .map_err(|_| HttpErr::Other)
                .and_then(net::read_json)
        };
        for port in &s.ports {
            for proto in ["https", "http"] {
                match call(format!("{proto}://127.0.0.1:{port}{USER_STATUS_PATH}")) {
                    Ok(v) => {
                        let status = parse_status(&v);
                        // 额度汇总里有"本周 + 5 小时"两个窗口；新版才有，取不到就用 GetUserStatus 里的单个额度
                        let summary = call(format!("{proto}://127.0.0.1:{port}{QUOTA_SUMMARY_PATH}")).map(|s| parse_summary(&s)).unwrap_or_default();
                        return with_summary(status, summary);
                    }
                    Err(HttpErr::Unauthorized) => unauthorized = true,
                    Err(_) => {}
                }
            }
        }
        // 端口可能变了：下次重找
        self.cached = None;
        if unauthorized {
            Fetch::Login
        } else {
            Fetch::Error
        }
    }
}

// 汇总仅有其他池时保留旧接口的 Gemini 读数，不能把 Claude 显示成 Gemini。
fn with_summary(status: Fetch, summary: Vec<Limit>) -> Fetch {
    let has_main = summary.iter().any(|l| !l.id.starts_with("agy_pool_"));
    match status {
        Fetch::Ok(_, plan) if has_main => Fetch::Ok(summary, plan),
        Fetch::Ok(mut main, plan) => {
            main.extend(summary);
            Fetch::Ok(main, plan)
        }
        Fetch::Error if has_main => Fetch::Ok(summary, None),
        other => other,
    }
}

fn is_google_model(label: &str) -> bool {
    let l = label.to_ascii_lowercase();
    l.contains("gemini") && !["claude", "gpt", "openai", "oss"].iter().any(|x| l.contains(x))
}

/// 额度汇总（12-05 实测）：`response.groups[]`，每组有 displayName（如"Gemini Models""Claude and GPT models"）和
/// `buckets[]`（bucketId 如 gemini-weekly / gemini-5h，window 为 weekly / 5h，remainingFraction，resetTime）。
/// 只认有明确标识的池。Gemini 仍用原来的 id，第三方池仅用于详情，不能顶替主窗口。
pub fn parse_summary(v: &Value) -> Vec<Limit> {
    let groups = v.pointer("/response/groups").or_else(|| v.get("groups")).and_then(Value::as_array);
    let mut out = Vec::<Limit>::new();
    for g in groups.into_iter().flatten() {
        let name = g["displayName"].as_str().unwrap_or("").to_ascii_lowercase();
        for b in g["buckets"].as_array().into_iter().flatten() {
            let key = b["bucketId"].as_str().unwrap_or("").to_ascii_lowercase();
            let claude = name.contains("claude") || key.starts_with("claude");
            let gpt = name.contains("gpt") || name.contains("openai") || key.starts_with("gpt");
            let pool = match (claude, gpt) {
                (true, true) => "Claude/GPT",
                (true, _) => "Claude",
                (_, true) => "GPT",
                _ if key.starts_with("3p") || name.starts_with("3p") => "第三方",
                _ if name.contains("gemini") || key.starts_with("gemini") => "",
                _ => continue,
            };
            let window = b["window"].as_str().unwrap_or("").to_ascii_lowercase();
            let (mut id, mut label, mins) = match window.as_str() {
                "weekly" | "week" | "7d" => ("weekly".to_string(), "本周".to_string(), 10080),
                "5h" | "five_hour" | "5_hour" => ("five_hour".to_string(), "5 小时".to_string(), 300),
                "daily" | "day" | "1d" => ("daily".to_string(), "今天".to_string(), 1440),
                _ => continue,
            };
            let Some(frac) = b["remainingFraction"].as_f64().filter(|f| (0.0..=1.0).contains(f)) else { continue };
            if !pool.is_empty() {
                id = format!("agy_pool_{pool}_{id}");
                label = format!("{pool} {label}");
            }
            if out.iter().any(|l| l.id == id) { continue; }
            let resets_at_ms = b["resetTime"].as_str().and_then(|r| chrono::DateTime::parse_from_rfc3339(r).ok()).map(|d| d.timestamp_millis());
            out.push(Limit { id, label, used_percent: (1.0 - frac) * 100.0, window_minutes: Some(mins), resets_at_ms });
        }
    }
    out.sort_by_key(|l| (l.id.starts_with("agy_pool_"), std::cmp::Reverse(l.window_minutes)));
    out
}

/// "Gemini 4 Neon (High)" → "Gemini 4 Neon"
fn family(label: &str) -> &str {
    label.split(" (").next().unwrap_or(label).trim()
}

/// 只取 Gemini 的额度；同一额度池的模型（剩余比例和重置时间相同）合成一组，取覆盖模型最多的那组
/// （实测 12-05：Neon / Carbon / Hydrogen 各档位共用一个池）。一组覆盖几个系列就叫"Gemini"，只有一个系列就用系列名。
pub fn parse_status(v: &Value) -> Fetch {
    let st = v.get("userStatus").unwrap_or(v);
    let plan = st
        .pointer("/planStatus/planInfo/planName")
        .and_then(Value::as_str)
        .or_else(|| st.pointer("/userTier/name").and_then(Value::as_str))
        .map(String::from);
    // 缺字段或半截响应不等同于账号已登出，不能因此抹掉上次的额度。
    let Some(configs) = st.pointer("/cascadeModelConfigData/clientModelConfigs").and_then(Value::as_array) else {
        return Fetch::Error;
    };
    // (系列名, 剩余比例, 重置时间, 模型数)
    let mut groups: Vec<(Vec<String>, f64, Option<String>, usize)> = Vec::new();
    for c in configs {
        let label = c.get("label").and_then(Value::as_str).unwrap_or("");
        if !is_google_model(label) {
            continue;
        }
        let Some(q) = c.get("quotaInfo") else { continue };
        let Some(frac) = q.get("remainingFraction").and_then(Value::as_f64).filter(|f| (0.0..=1.0).contains(f)) else { continue };
        let reset = q.get("resetTime").and_then(Value::as_str).map(String::from);
        let fam = family(label).to_string();
        match groups.iter_mut().find(|g| (g.1 - frac).abs() < 1e-9 && g.2 == reset) {
            Some(g) => {
                g.3 += 1;
                if !g.0.contains(&fam) {
                    g.0.push(fam);
                }
            }
            None => groups.push((vec![fam], frac, reset, 1)),
        }
    }
    let main = groups.iter().enumerate().max_by_key(|(i, g)| (g.3, std::cmp::Reverse(*i))).map(|(_, g)| g);
    let Some((families, frac, reset, _)) = main else {
        return if configs.is_empty() { Fetch::Login } else { Fetch::Error };
    };
    let name = if families.len() == 1 { families[0].clone() } else { "Gemini".to_string() };
    let resets_at_ms = reset.as_deref().and_then(|r| chrono::DateTime::parse_from_rfc3339(r).ok()).map(|d| d.timestamp_millis());
    let limit = Limit { id: "gemini".into(), label: name, used_percent: ((1.0 - frac) * 100.0).clamp(0.0, 100.0), window_minutes: None, resets_at_ms };
    Fetch::Ok(vec![limit], plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_status_does_not_signal_logout() {
        for invalid in [-0.1, 1.2] {
            let status = serde_json::json!({"cascadeModelConfigData":{"clientModelConfigs":[
                {"label":"Gemini 3 Pro","quotaInfo":{"remainingFraction":invalid}}
            ]}});
            assert!(matches!(parse_status(&status), Fetch::Error));
        }
        assert!(matches!(parse_status(&serde_json::json!({"userStatus": {}})), Fetch::Error));
        let logout = serde_json::json!({"userStatus":{"cascadeModelConfigData":{"clientModelConfigs":[]}}});
        assert!(matches!(parse_status(&logout), Fetch::Login));
    }

    #[test]
    fn keeps_only_the_main_gemini_group() {
        let v: Value = serde_json::from_str(
            r#"{"userStatus":{"planStatus":{"planInfo":{"planName":"Synthetic Pro"}},
              "cascadeModelConfigData":{"clientModelConfigs":[
                {"label":"Claude Sonnet (Thinking)","quotaInfo":{"remainingFraction":0.1,"resetTime":"2026-01-02T00:00:00Z"}},
                {"label":"GPT-OSS 120B","quotaInfo":{"remainingFraction":0.2,"resetTime":"2026-01-02T00:00:00Z"}},
                {"label":"Gemini 3 Flash","quotaInfo":{"remainingFraction":0.95,"resetTime":"2026-01-01T05:00:00Z"}},
                {"label":"Gemini 3 Pro (High)","quotaInfo":{"remainingFraction":0.72,"resetTime":"2026-01-01T04:00:00Z"}},
                {"label":"Gemini 3 Pro (Low)","quotaInfo":{"remainingFraction":0.72,"resetTime":"2026-01-01T04:00:00Z"}}]}}}"#,
        )
        .unwrap();
        let Fetch::Ok(l, plan) = parse_status(&v) else { panic!("parse") };
        assert_eq!(plan.as_deref(), Some("Synthetic Pro"));
        assert_eq!(l.len(), 1);
        // Pro 的两个档位是一个池、模型数最多；只有一个系列，用系列名
        assert_eq!(l[0].label, "Gemini 3 Pro");
        assert!((l[0].used_percent - 28.0).abs() < 1e-6);
        assert!(l[0].resets_at_ms.is_some());

        // 几个系列共用一个池：叫 Gemini
        let shared: Value = serde_json::from_str(
            r#"{"cascadeModelConfigData":{"clientModelConfigs":[
                {"label":"Gemini 4 Neon (High)","quotaInfo":{"remainingFraction":0.2,"resetTime":"2026-01-08T00:00:00Z"}},
                {"label":"Gemini 4 Carbon (Low)","quotaInfo":{"remainingFraction":0.2,"resetTime":"2026-01-08T00:00:00Z"}},
                {"label":"Claude Opus (High)","quotaInfo":{"remainingFraction":1.0,"resetTime":"2026-01-05T00:00:00Z"}}]}}"#,
        )
        .unwrap();
        let Fetch::Ok(l, _) = parse_status(&shared) else { panic!("parse") };
        assert_eq!((l[0].label.as_str(), (l[0].used_percent - 80.0).abs() < 1e-6), ("Gemini", true));
    }

    /// 开发核对：列出本机服务返回的模型组（只打印模型名、剩余比例、重置时间）。默认跳过。
    #[test]
    #[ignore]
    fn print_real_model_groups() {
        let mut f = Finder::default();
        let Some(s) = f.find() else { return };
        let (Some(token), Some(c)) = (s.token.as_deref(), net::local_client()) else { return };
        for port in &s.ports {
            let url = format!("https://127.0.0.1:{port}{USER_STATUS_PATH}");
            let r = c.post(url).header("Content-Type", "application/json").header("Connect-Protocol-Version", "1").header("X-Codeium-Csrf-Token", token).body(BODY).send();
            let Ok(v) = r.map_err(|_| HttpErr::Other).and_then(net::read_json) else { continue };
            let st = v.get("userStatus").unwrap_or(&v);
            for c in st.pointer("/cascadeModelConfigData/clientModelConfigs").and_then(Value::as_array).into_iter().flatten() {
                let q = c.get("quotaInfo");
                println!(
                    "{:40} remaining={:?} reset={:?} quotaInfo keys={:?}",
                    c.get("label").and_then(Value::as_str).unwrap_or("?"),
                    q.and_then(|q| q.get("remainingFraction")).and_then(Value::as_f64),
                    q.and_then(|q| q.get("resetTime")).and_then(Value::as_str),
                    q.and_then(Value::as_object).map(|o| o.keys().cloned().collect::<Vec<_>>())
                );
            }
            // 全部字段路径（数组只看第一项）；只有和额度 / 时间 / 窗口有关的字段才打印值，且跳过带 @ 的字符串
            fn walk(v: &Value, path: &str, depth: usize) {
                if depth > 7 {
                    return;
                }
                match v {
                    Value::Object(o) => {
                        for (k, x) in o {
                            walk(x, &format!("{path}.{k}"), depth + 1);
                        }
                    }
                    Value::Array(a) => {
                        println!("{path}: array[{}]", a.len());
                        if let Some(x) = a.first() {
                            walk(x, &format!("{path}[0]"), depth + 1);
                        }
                    }
                    _ => {
                        let interesting = ["quota", "fraction", "reset", "limit", "window", "remaining", "period", "interval", "credit", "usage", "hour", "week", "refresh"]
                            .iter()
                            .any(|w| path.to_ascii_lowercase().contains(w));
                        let val = match v {
                            Value::String(s) if interesting && !s.contains('@') && s.len() <= 64 => s.clone(),
                            Value::Number(n) if interesting => n.to_string(),
                            Value::Bool(b) if interesting => b.to_string(),
                            Value::Null => "null".into(),
                            _ => format!("<{}>", if v.is_string() { "str" } else { "val" }),
                        };
                        println!("{path} = {val}");
                    }
                }
            }
            if std::env::var_os("UC_AGY_SHAPE").is_some() {
                walk(st, "", 0);
            }
            // 只读的额度汇总接口（不碰 ClaimBankedQuotaReset 之类会改账号的接口）
            if std::env::var_os("UC_AGY_SUMMARY").is_some() {
                for body in [BODY, "{}"] {
                    let url = format!("https://127.0.0.1:{port}/exa.language_server_pb.LanguageServerService/RetrieveUserQuotaSummary");
                    let r = c.post(url).header("Content-Type", "application/json").header("Connect-Protocol-Version", "1").header("X-Codeium-Csrf-Token", token).body(body).send();
                    match r.map_err(|_| HttpErr::Other).and_then(net::read_json) {
                        Ok(v) => {
                            println!("== summary (body {})", if body == "{}" { "empty" } else { "metadata" });
                            let s = |x: &Value, k: &str| x.get(k).and_then(Value::as_str).map(|t| t.chars().take(60).collect::<String>()).unwrap_or_default();
                            for g in v.pointer("/response/groups").and_then(Value::as_array).into_iter().flatten() {
                                println!("group: {} | {}", s(g, "displayName"), s(g, "description"));
                                for b in g.get("buckets").and_then(Value::as_array).into_iter().flatten() {
                                    println!(
                                        "   bucket {} | {} | window={} remaining={:?} reset={}",
                                        s(b, "bucketId"),
                                        s(b, "displayName"),
                                        s(b, "window"),
                                        b.get("remainingFraction").and_then(Value::as_f64),
                                        s(b, "resetTime")
                                    );
                                }
                            }
                            break;
                        }
                        Err(e) => println!("== summary error {e:?}"),
                    }
                }
            }
            return;
        }
    }

    /// 额度汇总样例（结构照 12-05 实测，数字虚构）：Gemini 组有本周 + 5 小时，第三方额度不混入主池；只有周额度的档位只出一条
    #[test]
    fn summary_gives_weekly_and_five_hour_for_gemini() {
        let v: Value = serde_json::from_str(
            r#"{"response":{"description":"x","groups":[
                {"displayName":"Claude and GPT models","description":"Models within this group: Claude Opus","buckets":[
                    {"bucketId":"3p-weekly","displayName":"Weekly Limit Remaining","window":"weekly","remainingFraction":1.0},
                    {"bucketId":"3p-5h","displayName":"Five Hour Limit Remaining","window":"5h","remainingFraction":1.0}]},
                {"displayName":"Gemini Models","description":"Models within this group: Gemini 4 Neon","buckets":[
                    {"bucketId":"gemini-5h","displayName":"Five Hour Limit Remaining","window":"5h","remainingFraction":0.9,"resetTime":"2026-01-01T06:00:00Z"},
                    {"bucketId":"gemini-weekly","displayName":"Weekly Limit Remaining","window":"weekly","remainingFraction":0.2,"resetTime":"2026-01-05T18:00:00Z"},
                    {"bucketId":"gemini-odd","displayName":"?","window":"monthly","remainingFraction":0.5}]}]}}"#,
        )
        .unwrap();
        let l = parse_summary(&v);
        assert_eq!(l.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["weekly", "five_hour", "agy_pool_Claude/GPT_weekly", "agy_pool_Claude/GPT_five_hour"]);
        assert_eq!(l[2].label, "Claude/GPT 本周");
        assert_eq!(crate::desktop::remaining(&l, false, 0), Some(20));
        assert_eq!(crate::desktop::remaining(&l, true, 0), Some(90));
        assert!((l[0].used_percent - 80.0).abs() < 1e-6 && (l[1].used_percent - 10.0).abs() < 1e-6);
        assert!(l[1].resets_at_ms.is_some());
        let weekly_only: Value = serde_json::from_str(r#"{"response":{"groups":[{"displayName":"Gemini Models","buckets":[{"bucketId":"gemini-weekly","window":"weekly","remainingFraction":0.6}]}]}}"#).unwrap();
        assert_eq!(parse_summary(&weekly_only).len(), 1);
        assert!(parse_summary(&serde_json::json!({"response":{"groups":[]}})).is_empty());
    }

    #[test]
    fn separate_quota_groups_cannot_override_the_gemini_window() {
        let v = serde_json::json!({"groups":[
            {"displayName":"Claude","buckets":[{"window":"weekly","remainingFraction":0.02}]},
            {"displayName":"GPT","buckets":[{"window":"5h","remainingFraction":0.0}]},
            {"displayName":"Other","buckets":[{"window":"5h","remainingFraction":0.04}]},
            {"displayName":"Gemini","buckets":[{"window":"5h","remainingFraction":0.57},{"window":"weekly","remainingFraction":1.2}]}
        ]});
        let l = parse_summary(&v);
        assert_eq!(l.len(), 3);
        assert_eq!(l[0].id, "five_hour");
        assert_eq!(l[1].label, "Claude 本周");
        assert_eq!(l[2].label, "GPT 5 小时");
        let other = l[1..].to_vec();
        assert!(matches!(with_summary(Fetch::Login, other.clone()), Fetch::Login));
        assert!(matches!(with_summary(Fetch::Error, other.clone()), Fetch::Error));
        let Fetch::Ok(combined, _) = with_summary(Fetch::Ok(vec![l[0].clone()], None), other) else { panic!() };
        assert_eq!(combined, l);
        for alternate in [false, true] {
            assert_eq!(crate::desktop::remaining(&l, alternate, 0), Some(57));
        }
    }

    #[test]
    fn same_process_can_finish_registering_after_the_first_probe() {
        let mut finder = Finder::default();
        let mut s = Server { pids: vec![11], pid: 11, token: None, ports: vec![1234] };
        finder.remember(&s);
        assert!(finder.cached.is_none());
        s.token = Some("synthetic".into());
        s.ports.clear();
        finder.remember(&s);
        assert!(finder.cached.is_none());
        s.ports.push(1234);
        finder.remember(&s);
        assert_eq!(finder.cached.as_ref().map(|c| c.pid), Some(11));
    }

    #[test]
    fn hub_file_only_matches_a_running_server() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().join("daemon");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("hub_1001.json"), r#"{"pid":11,"httpsPort":1000,"httpPort":1001,"lsVersion":"1.0.0","csrfToken":"synthetic-old"}"#).unwrap();
        std::fs::write(d.join("hub_2001.json"), r#"{"pid":22,"httpsPort":2000,"httpPort":0,"lsVersion":"1.0.0","csrfToken":"synthetic-new"}"#).unwrap();
        std::fs::write(d.join("notes.json"), r#"{"pid":22,"csrfToken":"ignored"}"#).unwrap();
        let (pid, token, ports) = hub_lookup(&[d.clone()], &[22, 99]).unwrap();
        assert_eq!((pid, token.as_str(), ports), (22, "synthetic-new", vec![2000]));
        assert!(hub_lookup(&[d], &[33]).is_none());
        assert!(parse_hub(r#"{"pid":1,"csrfToken":""}"#).is_none());
    }

    /// 档位样例：免费档只有 Flash 一个池；高档位 Pro 和 Flash 各一个池（取模型最多的那个）；没有 Gemini 的返回错误
    #[test]
    fn tiers_pick_the_main_gemini_pool() {
        let cfg = |label: &str, frac: f64, reset: &str| format!(r#"{{"label":"{label}","quotaInfo":{{"remainingFraction":{frac},"resetTime":"{reset}"}}}}"#);
        let resp = |items: Vec<String>, plan: &str| -> Value {
            serde_json::from_str(&format!(r#"{{"userStatus":{{"userTier":{{"name":"{plan}"}},"cascadeModelConfigData":{{"clientModelConfigs":[{}]}}}}}}"#, items.join(","))).unwrap()
        };
        let free = resp(vec![cfg("Gemini 3 Flash", 0.4, "2026-01-01T05:00:00Z")], "Free");
        let Fetch::Ok(l, plan) = parse_status(&free) else { panic!() };
        assert_eq!((l[0].label.as_str(), plan.as_deref()), ("Gemini 3 Flash", Some("Free")));

        let ultra = resp(vec![
            cfg("Gemini 3 Flash", 0.9, "2026-01-01T05:00:00Z"),
            cfg("Gemini 3 Pro (High)", 0.5, "2026-01-07T00:00:00Z"),
            cfg("Gemini 3 Pro (Low)", 0.5, "2026-01-07T00:00:00Z"),
            cfg("GPT-OSS 120B", 0.1, "2026-01-01T00:00:00Z"),
        ], "Ultra");
        let Fetch::Ok(l, _) = parse_status(&ultra) else { panic!() };
        assert_eq!(l[0].label, "Gemini 3 Pro");
        assert!((l[0].used_percent - 50.0).abs() < 1e-9);

        let only_third_party = resp(vec![cfg("Claude Opus (High)", 0.3, "2026-01-01T00:00:00Z")], "Pro");
        assert!(matches!(parse_status(&only_third_party), Fetch::Error));
    }

    #[test]
    fn reads_token_and_ports_from_args() {
        let a: Vec<String> = ["ls", "--csrf_token", "abc", "--https_server_port=0", "--extension_server_port", "4321"].iter().map(|s| s.to_string()).collect();
        assert_eq!(arg(&a, "--csrf_token").as_deref(), Some("abc"));
        assert_eq!(ports_from_args(&a), vec![4321]);
        assert_eq!(arg(&["ls".to_string(), "--standalone".to_string()], "--csrf_token"), None);
    }
}
