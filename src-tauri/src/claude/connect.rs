//! 一键连接 Claude（M4，用户 2026-12-05 定）：本机没有 Claude Code 的登录信息时，在后台运行
//! `claude auth login --claudeai`。Claude Code 自己打开浏览器，用户点一次同意，它自己保存登录
//! （Windows / Linux 是 `~/.claude/.credentials.json`，Mac 是钥匙串）；App 之后照旧只读（授权 A）。
//!
//! 不用 `claude setup-token`：它发的令牌只有 user:inference 权限，查不了额度接口（Claude Code 自己查额度前
//! 也要求 user:profile 权限）；而且它是全屏交互界面，后台接不住。
//!
//! App 不碰令牌：命令输出里只认登录网址（浏览器没打开时让用户点"重新打开"），其余输出直接丢掉，不存、不打日志。

use std::io::{BufRead, BufReader};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::quota;

/// 用户在浏览器里点同意最多等这么久
const LOGIN_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// idle | waiting（等用户在浏览器里点同意）| done | failed | no-cli（没装 Claude Code 命令行）
pub type ConnectState = &'static str;

#[derive(Default)]
struct Inner {
    child: Option<Child>,
    /// 一直开着、从不写入：命令在等浏览器回调时也接受手动粘贴授权码，关掉标准输入它可能当作取消
    _stdin: Option<ChildStdin>,
    /// 每次开始 / 取消加一，旧的看守线程见到不一样就退出
    gen: u64,
    state: ConnectState,
    url: Option<String>,
}

#[derive(Default)]
pub struct Connector {
    inner: Mutex<Inner>,
}

/// 命令输出的一行里有没有登录网址（只认 Anthropic 自己的域名）
pub fn login_url(line: &str) -> Option<String> {
    let i = line.find("https://")?;
    let url = line[i..].split_whitespace().next()?.trim_end_matches(['"', '\'', ')', ']', '.', ',']);
    let host = url["https://".len()..].split(['/', '?', '#']).next()?;
    let ok = ["claude.ai", "claude.com", "anthropic.com"].iter().any(|d| host == *d || host.ends_with(&format!(".{d}")));
    (ok && url.len() < 4096).then(|| url.to_string())
}

impl Connector {
    pub fn state(&self) -> ConnectState {
        self.inner.lock().map(|g| if g.state.is_empty() { "idle" } else { g.state }).unwrap_or("idle")
    }

    /// 开始连接；`notify` 在状态变化时调用（推给前端、成功后立即查额度）
    pub fn start(self: &Arc<Self>, notify: Arc<dyn Fn(ConnectState) + Send + Sync>) -> ConnectState {
        let Ok(mut g) = self.inner.lock() else { return "failed" };
        if g.child.is_some() {
            return "waiting";
        }
        let Some(exe) = quota::program() else {
            g.state = "no-cli";
            return "no-cli";
        };
        let mut cmd = quota::cli_command(&exe);
        cmd.args(["auth", "login", "--claudeai"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let Ok(mut child) = cmd.spawn() else {
            g.state = "failed";
            return "failed";
        };
        g.gen += 1;
        let gen = g.gen;
        g.url = None;
        g._stdin = child.stdin.take();
        // 读输出只为找登录网址；stdout 和 stderr 都要读空，免得管道写满把它卡住
        for out in [child.stdout.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>), child.stderr.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>)].into_iter().flatten() {
            let me = self.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if let Some(u) = login_url(&line) {
                        if let Ok(mut g) = me.inner.lock() {
                            if g.gen == gen && g.url.is_none() {
                                g.url = Some(u);
                            }
                        }
                    }
                }
            });
        }
        g.child = Some(child);
        g.state = "waiting";
        drop(g);
        let me = self.clone();
        std::thread::spawn(move || me.watch(gen, notify));
        "waiting"
    }

    fn watch(&self, gen: u64, notify: Arc<dyn Fn(ConnectState) + Send + Sync>) {
        let t0 = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let Ok(mut g) = self.inner.lock() else { return };
            if g.gen != gen {
                return;
            }
            let Some(child) = g.child.as_mut() else { return };
            let finished = match child.try_wait() {
                Ok(Some(_)) => true,
                Ok(None) if t0.elapsed() < LOGIN_TIMEOUT => false,
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    true
                }
            };
            if !finished {
                continue;
            }
            g.child = None;
            g._stdin = None;
            g.url = None;
            // 登录信息由 Claude Code 写好了没有（只判断能不能解析出令牌，不留存）
            g.state = if quota::load_credential().is_some() { "done" } else { "failed" };
            let s = g.state;
            drop(g);
            notify(s);
            return;
        }
    }

    /// 用户点了取消：结束登录命令
    pub fn cancel(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.gen += 1;
            if let Some(mut c) = g.child.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            g._stdin = None;
            g.url = None;
            g.state = "idle";
        }
    }

    /// 浏览器没自己打开：用记下的登录网址再开一次
    pub fn reopen_browser(&self) -> bool {
        let url = self.inner.lock().ok().and_then(|g| g.url.clone());
        url.is_some_and(|u| open_url(&u))
    }
}

/// 用系统默认浏览器打开网址
pub fn open_url(url: &str) -> bool {
    let mut cmd;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd = std::process::Command::new("rundll32.exe");
        cmd.args(["url.dll,FileProtocolHandler", url]).creation_flags(0x0800_0000);
    }
    #[cfg(target_os = "macos")]
    {
        cmd = std::process::Command::new("open");
        cmd.arg(url);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        cmd = std::process::Command::new("xdg-open");
        cmd.arg(url);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_anthropic_login_urls() {
        assert_eq!(login_url("Open https://claude.ai/oauth/authorize?code=true&x=1 to sign in").as_deref(), Some("https://claude.ai/oauth/authorize?code=true&x=1"));
        assert_eq!(login_url("  https://platform.claude.com/oauth/authorize?a=b.").as_deref(), Some("https://platform.claude.com/oauth/authorize?a=b"));
        assert!(login_url("see https://evil.example/claude.ai/x").is_none());
        assert!(login_url("https://claude.ai.evil.example/x").is_none());
        assert!(login_url("no url here").is_none());
    }
}
