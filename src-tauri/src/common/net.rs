//! 仅按用户授权查询，网络请求都在 Rust 里发。独立订阅接口见 plans.rs。
//! 令牌和 key 只在内存里传进请求头：不进日志、不进错误信息、不存盘。错误只区分"未授权 / 限流 / 其他"。

use std::io::Read;
use std::time::Duration;

use serde_json::Value;

const MAX_BODY: u64 = 1 << 20;

#[derive(Debug, PartialEq)]
pub enum HttpErr {
    /// 401 / 403：令牌过期或无效
    Unauthorized,
    /// 429
    RateLimited,
    /// 连不上、超时、格式不对等
    Other,
}

fn user_agent() -> String {
    format!("usage-cockpit/{}", env!("CARGO_PKG_VERSION"))
}

/// 外网客户端：10 秒超时，走系统代理设置
pub fn client() -> Option<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent(user_agent())
        .build()
        .ok()
}

/// 只连 127.0.0.1 的客户端：不走代理；本机服务用自签证书，只在这里放宽证书校验
pub fn local_client() -> Option<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(4))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .danger_accept_invalid_certs(true)
        .user_agent(user_agent())
        .build()
        .ok()
}

pub fn read_json(resp: reqwest::blocking::Response) -> Result<Value, HttpErr> {
    let status = resp.status().as_u16();
    if status == 401 || status == 403 {
        return Err(HttpErr::Unauthorized);
    }
    if status == 429 {
        return Err(HttpErr::RateLimited);
    }
    if !(200..300).contains(&status) {
        return Err(HttpErr::Other);
    }
    let mut buf = Vec::new();
    resp.take(MAX_BODY).read_to_end(&mut buf).map_err(|_| HttpErr::Other)?;
    serde_json::from_slice(&buf).map_err(|_| HttpErr::Other)
}

/// GET，带 Bearer 令牌和额外请求头
pub fn get_json(c: &reqwest::blocking::Client, url: &str, bearer: &str, headers: &[(&str, &str)]) -> Result<Value, HttpErr> {
    let mut req = c.get(url).bearer_auth(bearer).header("Accept", "application/json");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    req.send().map_err(|_| HttpErr::Other).and_then(read_json)
}
