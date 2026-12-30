//! 中国区个人订阅，独立于客户端账本。只有明确点击连接或刷新才联网。
//! Key 只留在当前进程，不能序列化。没有登录文件、浏览器、备用地址或自动重试。
use crate::common::{
    net::{self, HttpErr},
    service::now_ms,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};
use tauri::Emitter;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    MiniMax,
    Glm,
}
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Inspect,
    Connect,
    Refresh,
    Disconnect,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    minutes: u32,
    // None 仅表示官方明确返回“不限”，缺字段不生成窗口。
    remaining: Option<f64>,
    reset_ms: Option<i64>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    windows: Vec<Window>,
    observed_ms: i64,
}

type Result<T> = std::result::Result<T, &'static str>;

fn percent(v: &Value) -> Option<f64> {
    let n = v
        .as_f64()
        .or_else(|| v.as_str()?.trim().trim_end_matches('%').parse().ok())?;
    (n.is_finite() && n >= 0.).then_some(n)
}
fn timestamp(v: &Value) -> Option<i64> {
    v.as_i64()
        .filter(|t| (1_000_000_000_000..4_102_444_800_000).contains(t))
}

// https://platform.minimax.cn/docs/m-plan/usage-rules#api-query
fn minimax(body: &Value) -> Result<Vec<Window>> {
    match body
        .pointer("/base_resp/status_code")
        .and_then(Value::as_i64)
    {
        Some(0) => (),
        Some(1016 | 1003) => return Err("unauthorized"),
        _ => return Err("unavailable"),
    }
    let general = body["model_remains"]
        .as_array()
        .and_then(|a| a.iter().find(|v| v["model_name"] == "general"))
        .ok_or("unavailable")?;
    let mut windows = vec![];
    for (prefix, minutes, end) in [
        ("current_interval", 300, "end_time"),
        ("current_weekly", 10080, "weekly_end_time"),
    ] {
        let remaining = match general[format!("{prefix}_status")].as_u64() {
            Some(3) => None,
            Some(2) => Some(0.),
            Some(1) => {
                let Some(total) =
                    percent(&general[format!("{prefix}_total_percent")]).filter(|x| *x > 0.)
                else {
                    continue;
                };
                let Some(used) = percent(&general[format!("{prefix}_used_percent")]) else {
                    continue;
                };
                Some((1. - used / total).clamp(0., 1.) * 100.)
            }
            _ => continue,
        };
        windows.push(Window {
            minutes,
            remaining,
            reset_ms: timestamp(&general[end]),
        });
    }
    Ok(windows)
}

// https://github.com/zai-org/ZCode/blob/main/docs/coding-plan-quota-remaining-api.md
fn glm(body: &Value) -> Result<Vec<Window>> {
    if body["success"] == false
        || (!body["code"].is_null() && !matches!(body["code"].as_i64(), Some(0 | 200)))
    {
        return Err("unavailable");
    }
    let entries = body
        .pointer("/data/limits")
        .and_then(Value::as_array)
        .ok_or("unavailable")?;
    let mut windows = vec![];
    for l in entries {
        if !matches!(l["type"].as_str(), Some("TOKENS_LIMIT" | "CREDIT_LIMIT")) {
            continue;
        }
        let minutes = match (l["unit"].as_u64(), l["number"].as_u64()) {
            (Some(3), Some(5)) => 300,
            (Some(6), Some(1)) => 10080,
            (Some(6), None) if l["number"].is_null() => 10080,
            _ => continue,
        };
        let Some(used) = percent(&l["percentage"]).filter(|n| *n <= 100.) else {
            continue;
        };
        if windows.iter().any(|w: &Window| w.minutes == minutes) {
            return Err("ambiguous");
        }
        windows.push(Window {
            minutes,
            remaining: Some(100. - used),
            reset_ms: timestamp(&l["nextResetTime"]),
        });
    }
    windows.sort_by_key(|w| w.minutes);
    Ok(windows)
}

impl Provider {
    fn url(self) -> &'static str {
        match self {
            Self::MiniMax => "https://api.minimax.cn/backend/account/token_plan/remains_percent",
            Self::Glm => "https://open.bigmodel.cn/api/monitor/usage/quota/limit",
        }
    }

    fn request(self, key: &str) -> Result<reqwest::blocking::RequestBuilder> {
        let client = reqwest::blocking::Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| "unavailable")?;
        let req = client.get(self.url()).header("Accept", "application/json");
        let mut auth = match self {
            Self::MiniMax => reqwest::header::HeaderValue::from_str(&format!("Bearer {key}")),
            Self::Glm => reqwest::header::HeaderValue::from_str(key),
        }
        .map_err(|_| "invalid")?;
        auth.set_sensitive(true);
        Ok(req.header(reqwest::header::AUTHORIZATION, auth))
    }

    fn fetch(self, key: &str) -> Result<Vec<Window>> {
        let resp = self.request(key)?.send().map_err(|_| "unavailable")?;
        let body = net::read_json(resp).map_err(|e| match e {
            HttpErr::Unauthorized => "unauthorized",
            HttpErr::RateLimited => "limited",
            HttpErr::Other => "unavailable",
        })?;
        match self {
            Self::MiniMax => minimax(&body),
            Self::Glm => glm(&body),
        }
    }
}

#[derive(Default)]
struct Session {
    key: Option<String>,
    reading: Option<Reading>,
    last: Option<Instant>,
    generation: u64,
    busy: bool,
}
static SESSIONS: LazyLock<[Mutex<Session>; 2]> = LazyLock::new(Default::default);

fn act(
    session: &Mutex<Session>,
    action: Action,
    key: Option<String>,
    fetch: impl FnOnce(&str) -> Result<Vec<Window>>,
) -> Result<Option<Reading>> {
    let (generation, secret) = {
        let mut s = session.lock().map_err(|_| "unavailable")?;
        match action {
            Action::Disconnect => {
                *s = Session {
                    generation: s.generation + 1,
                    ..Default::default()
                };
                return Ok(None);
            }
            Action::Inspect => return Ok(s.reading.clone()),
            _ => {}
        }
        if s.busy {
            return Err("busy");
        }
        let secret = match action {
            Action::Connect if s.key.is_none() => key.ok_or("invalid")?,
            Action::Refresh => s.key.clone().ok_or("invalid")?,
            _ => return Err("busy"),
        };
        if !(8..=512).contains(&secret.len()) || !secret.bytes().all(|c| c.is_ascii_graphic()) {
            return Err("invalid");
        }
        if s.last
            .is_some_and(|t| t.elapsed() < Duration::from_secs(10))
        {
            return Err("limited");
        }
        s.last = Some(Instant::now());
        s.busy = true;
        (s.generation, secret)
    };
    let result = fetch(&secret);
    let mut s = session.lock().map_err(|_| "unavailable")?;
    if s.generation != generation {
        return Err("cancelled");
    }
    s.busy = false;
    if matches!(result, Err("unauthorized")) {
        s.key = None;
        s.reading = None;
    }
    let windows = result?;
    if windows.is_empty() {
        return Err("unavailable");
    }
    s.key = Some(secret);
    s.reading = Some(Reading {
        windows,
        observed_ms: now_ms(),
    });
    Ok(s.reading.clone())
}

// 仅告知两个窗口发生变化。即使刷新失败也重读当前状态，避免泄露或恢复断开前的数据。
#[derive(Serialize)]
pub struct Plans {
    minimax: Option<Reading>,
    zcode: Option<Reading>,
}

fn percentage(reading: &Reading, alternate: bool, now: i64) -> Option<u8> {
    if now < reading.observed_ms || now - reading.observed_ms >= 900_000 {
        return None;
    }
    let mut slots = reading
        .windows
        .iter()
        .filter(|s| s.reset_ms.is_none_or(|end| end > now))
        .filter_map(|s| s.remaining);
    let a = slots.next()?;
    let b = slots.next().unwrap_or(a);
    let remaining = if alternate { a.max(b) } else { a.min(b) };
    Some(100 - (100.0 - remaining).round() as u8)
}

pub fn menu_remaining(id: &str, alternate: bool, now: i64) -> Option<u8> {
    let p = match id {
        "minimax" => Provider::MiniMax,
        "zcode" => Provider::Glm,
        _ => return None,
    };
    let s = SESSIONS[p as usize].lock().ok()?;
    percentage(s.reading.as_ref()?, alternate, now)
}

#[tauri::command]
pub fn plan_readings() -> Plans {
    let read = |p: Provider| {
        SESSIONS[p as usize]
            .lock()
            .ok()
            .and_then(|s| s.reading.clone())
    };
    Plans {
        minimax: read(Provider::MiniMax),
        zcode: read(Provider::Glm),
    }
}

#[tauri::command]
pub async fn plan_usage(
    window: tauri::WebviewWindow,
    provider: Provider,
    action: Action,
    key: Option<String>,
) -> Result<Option<Reading>> {
    if window.label() != crate::PANEL || !crate::common::consent::decided() {
        return Err("unavailable");
    }
    let notify = !matches!(action, Action::Inspect);
    let result = tauri::async_runtime::spawn_blocking(move || {
        act(&SESSIONS[provider as usize], action, key, |k| {
            provider.fetch(k)
        })
    })
    .await
    .map_err(|_| "unavailable")?;
    if notify {
        let _ = window.emit("plan-change", ());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn builds_only_scoped_requests_without_sending() {
        for (p, host, auth) in [
            (Provider::MiniMax, "api.minimax.cn", "Bearer sample-value"),
            (Provider::Glm, "open.bigmodel.cn", "sample-value"),
        ] {
            let req = p.request("sample-value").unwrap().build().unwrap();
            assert_eq!(req.url().scheme(), "https");
            assert_eq!(req.url().host_str(), Some(host));
            assert_eq!(req.method(), "GET");
            assert!(req.url().query().is_none() && req.body().is_none());
            let header = &req.headers()["authorization"];
            assert!(header.is_sensitive());
            assert_eq!(header, auth);
            assert!(!format!("{req:?}").contains("sample-value"));
        }
    }

    #[test]
    fn m_plan_counts_boosts_and_distinguishes_exhausted_and_unlimited() {
        let mut body = json!({"base_resp":{"status_code":0},"model_remains":[
          {"model_name":"audio","current_interval_status":2},
          {"model_name":"general","current_interval_used_percent":"50%","current_interval_total_percent":"200%",
           "current_interval_status":1,"end_time":1800123000000i64,"current_weekly_status":2}]});
        let w = minimax(&body).unwrap();
        assert_eq!(w[0].remaining, Some(75.));
        assert_eq!(w[0].reset_ms, Some(1800123000000));
        assert_eq!(w[1].remaining, Some(0.));
        body["model_remains"][1]["current_weekly_status"] = json!(3);
        body["model_remains"][1]["current_interval_total_percent"] = json!("0%");
        let w = minimax(&body).unwrap();
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].remaining, None);
        body["base_resp"]["status_code"] = json!(1016);
        assert_eq!(minimax(&body).err(), Some("unauthorized"));
    }

    #[test]
    fn glm_never_mixes_in_mcp_or_unrecognized_windows() {
        let body = json!({"code":200,"success":true,"data":{"limits":[
          {"type":"TIME_LIMIT","unit":5,"number":1,"percentage":99},
          {"type":"CREDIT_LIMIT","unit":6,"number":1,"percentage":22},
          {"type":"TOKENS_LIMIT","unit":6,"number":2,"percentage":80},
          {"type":"TOKENS_LIMIT","unit":6,"number":"other","percentage":20},
          {"type":"TOKENS_LIMIT","unit":3,"number":5,"percentage":43,"nextResetTime":1800123000000i64},
          {"type":"TOKENS_LIMIT","unit":3,"number":1,"percentage":10}]}});
        let w = glm(&body).unwrap();
        assert_eq!(w.len(), 2);
        assert_eq!(
            (w[0].minutes, w[0].remaining, w[0].reset_ms),
            (300, Some(57.), Some(1800123000000))
        );
        assert_eq!((w[1].minutes, w[1].remaining), (10080, Some(78.)));
        assert!(glm(&json!({"success":false,"data":{"limits":[]}})).is_err());
        let l = json!({"type":"TOKENS_LIMIT","unit":6,"percentage":50});
        assert_eq!(
            glm(&json!({"data":{"limits":[l,l]}})).err(),
            Some("ambiguous")
        );
    }

    #[test]
    fn denied_refresh_clears_the_account() {
        let s = Mutex::<Session>::default();
        act(&s, Action::Connect, Some("sample-value".into()), |_| {
            Ok(vec![Window {
                minutes: 300,
                remaining: Some(37.),
                reset_ms: None,
            }])
        })
        .unwrap();
        s.lock().unwrap().last = None;
        let response = act(&s, Action::Refresh, None, |_| Err("unauthorized"));
        assert_eq!(response.err(), Some("unauthorized"));
        let state = s.lock().unwrap();
        assert!(state.key.is_none() && state.reading.is_none());
    }

    #[test]
    fn nothing_sent_without_action_and_disconnection_wins() {
        let s = Mutex::<Session>::default();
        let never = |_: &str| -> Result<Vec<Window>> { panic!("unexpected request") };
        assert!(act(&s, Action::Inspect, None, never).unwrap().is_none());
        assert!(act(&s, Action::Refresh, None, never).is_err());
        assert!(act(&s, Action::Connect, Some("invalid\nvalue".into()), never).is_err());
        let example = || {
            Ok(vec![Window {
                minutes: 300,
                remaining: Some(69.),
                reset_ms: None,
            }])
        };
        let status = act(&s, Action::Connect, Some("sample-value".into()), |_| {
            example()
        })
        .unwrap();
        assert!(!serde_json::to_string(&status)
            .unwrap()
            .contains("sample-value"));
        assert_eq!(act(&s, Action::Refresh, None, never).err(), Some("limited"));
        s.lock().unwrap().last = None;
        let result = act(&s, Action::Refresh, None, |k| {
            assert_eq!(k, "sample-value");
            act(&s, Action::Disconnect, None, never)?;
            example()
        });
        assert_eq!(result.err(), Some("cancelled"));
        assert!(s.lock().unwrap().key.is_none());
        assert!(act(&s, Action::Inspect, None, never).unwrap().is_none());
    }
}

#[cfg(test)]
mod menu_tests {
    use super::*;

    #[test]
    fn menu_tracks_the_smaller_window_and_expires_without_faking_a_refill() {
        let r = Reading {
            observed_ms: 100,
            windows: vec![
                Window {
                    minutes: 300,
                    remaining: Some(48.),
                    reset_ms: Some(500),
                },
                Window {
                    minutes: 10080,
                    remaining: Some(63.),
                    reset_ms: None,
                },
            ],
        };
        assert_eq!(percentage(&r, false, 101), Some(48));
        assert_eq!(percentage(&r, true, 101), Some(63));
        assert_eq!(percentage(&r, false, 500), Some(63));
        assert_eq!(percentage(&r, false, 900100), None);
        assert_eq!(percentage(&r, false, 99), None);
    }
}
