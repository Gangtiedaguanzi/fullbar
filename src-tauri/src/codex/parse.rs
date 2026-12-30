//! Codex 会话日志的行解析。只认四种行，其余（对话、工具调用、推理……）不解析：
//! - `session_meta`：只取会话 id（字节查找，不解析整行）
//! - `turn_context`：只取模型名
//! - `event_msg/token_count`：线程累计、本次用量、额度快照
//! - `token_usage_record`：线程累计、本次用量（新版每次响应一条）
//!
//! 行首格式：`{"timestamp":"…","ordinal":N,"type":"…","payload":{"type":"…"`（ordinal 可能没有）。

use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use crate::common::tok::Tok;

impl Tok {
    /// Codex 的 usage 对象：input_tokens 含缓存读取（和缓存写入）。
    pub fn from_usage(v: &Value) -> Option<Tok> {
        let o = v.as_object()?;
        let g = |k: &str| o.get(k).and_then(Value::as_u64).unwrap_or(0);
        let input = g("input_tokens");
        let cr = g("cached_input_tokens");
        let cw = g("cache_write_input_tokens");
        Some(Tok {
            inp: input.saturating_sub(cr).saturating_sub(cw),
            cw,
            cr,
            out: g("output_tokens"),
            rsn: g("reasoning_output_tokens"),
            cache_missing: crate::common::tok::cache_mask(o.get("cached_input_tokens").and_then(Value::as_u64), o.get("cache_write_input_tokens").and_then(Value::as_u64)),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RateWindow {
    pub used_percent: f64,
    pub window_minutes: Option<u64>,
    /// 毫秒时间戳
    pub resets_at_ms: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaSnapshot {
    pub observed_ms: i64,
    pub primary: Option<RateWindow>,
    pub secondary: Option<RateWindow>,
    pub plan_type: Option<String>,
    pub credits_balance: Option<f64>,
    pub has_credits: Option<bool>,
    pub unlimited_credits: Option<bool>,
}

#[derive(Debug, PartialEq)]
pub enum Kind {
    Meta,
    Turn,
    Count,
    Record,
    Other,
}

#[derive(Debug)]
pub enum Event {
    /// cwd：工作目录（任务名只取最后一段）
    /// root：主会话 id（payload.session_id；子 agent 线程指向主线程，主线程等于自己；旧版没有）
    Meta { thread_id: String, cwd: Option<String>, root: Option<String> },
    Turn { model: String },
    /// total = 线程累计；last = 本次（可能没有）
    Usage { ts_ms: i64, total: Tok, last: Option<Tok> },
    Quota(QuotaSnapshot),
}

fn after<'a>(s: &'a [u8], pat: &[u8]) -> Option<&'a [u8]> {
    s.strip_prefix(pat)
}

/// 找到 `pat`（以开引号结尾）后面的 JSON 字符串值，按 JSON 转义解码（Windows 路径里的双反斜杠等）
fn json_str_at(line: &[u8], pat: &[u8]) -> Option<String> {
    let i = line.windows(pat.len()).position(|w| w == pat)? + pat.len();
    let s = &line[i..];
    let mut j = 0;
    while j < s.len() && j < 4096 {
        match s[j] {
            b'\\' => j += 2,
            b'"' => break,
            _ => j += 1,
        }
    }
    if j >= s.len() || s[j] != b'"' {
        return None;
    }
    let mut q = Vec::with_capacity(j + 2);
    q.push(b'"');
    q.extend_from_slice(&s[..j]);
    q.push(b'"');
    serde_json::from_slice::<String>(&q).ok()
}

#[cfg(test)]
#[test]
fn cwd_with_escapes() {
    let line = br#"{"timestamp":"t","type":"session_meta","payload":{"id":"x","cwd":"C:\\work\\demo \"app\"","git":{}}}"#;
    assert_eq!(json_str_at(line, br#""cwd":""#).as_deref(), Some("C:\\work\\demo \"app\""));
}

#[cfg(test)]
#[test]
fn session_meta_with_leading_fields() {
    let line = br#"{"timestamp":"2026-12-05T10:00:00.000Z","type":"session_meta","payload":{"account_scoped":true,"creator_user_id":"u","creator_account_id":"a","session_id":"s-parent","id":"t-123","cwd":"/synthetic/demo-app"}}"#;
    let mut out = Vec::new();
    parse(line, &mut out);
    match out.as_slice() {
        [Event::Meta { thread_id, cwd, root }] => assert_eq!(
            (thread_id.as_str(), cwd.as_deref(), root.as_deref()),
            ("t-123", Some("/synthetic/demo-app"), Some("s-parent"))
        ),
        _ => panic!("no meta"),
    }
}

fn quoted(s: &[u8]) -> Option<(&[u8], &[u8])> {
    let end = s.iter().position(|&b| b == b'"')?;
    Some((&s[..end], &s[end + 1..]))
}

/// 解析行首：(时间戳原文, 顶层 type, payload.type)。
fn head(line: &[u8]) -> Option<(&[u8], &[u8], Option<&[u8]>)> {
    let s = after(line, br#"{"timestamp":""#)?;
    let (ts, mut rest) = quoted(s)?;
    if let Some(r) = after(rest, br#","ordinal":"#) {
        let digits = r.iter().take_while(|b| b.is_ascii_digit()).count();
        rest = &r[digits..];
    }
    let r = after(rest, br#","type":""#)?;
    let (ty, rest) = quoted(r)?;
    let pty = after(rest, br#","payload":{"type":""#).and_then(|r| quoted(r).map(|(p, _)| p));
    Some((ts, ty, pty))
}

pub fn kind(line: &[u8]) -> Kind {
    match head(line) {
        Some((_, b"session_meta", _)) => Kind::Meta,
        Some((_, b"turn_context", _)) => Kind::Turn,
        Some((_, b"token_usage_record", _)) => Kind::Record,
        Some((_, b"event_msg", Some(b"token_count"))) => Kind::Count,
        _ => Kind::Other,
    }
}

pub fn interesting(head_bytes: &[u8]) -> bool {
    kind(head_bytes) != Kind::Other
}

pub fn parse_ts(s: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(s).ok().map(|d| d.timestamp_millis())
}

pub fn ts_of(line: &[u8]) -> Option<i64> {
    let (ts, _, _) = head(line)?;
    parse_ts(std::str::from_utf8(ts).ok()?)
}

/// session_meta 的线程 id：payload 里的第一个 `"id"`。
/// 旧版 payload 以 id 开头；12 月起前面多了 account_scoped / creator_* / session_id 几个平铺字段
/// （session_id 是另一个 id，`"id":"` 带前引号，不会误配到它）。
fn session_id(line: &[u8]) -> Option<String> {
    let pat = br#""type":"session_meta","payload":{"#;
    let i = line.windows(pat.len()).position(|w| w == pat)? + pat.len();
    let key = br#""id":""#;
    let j = line[i..].windows(key.len()).position(|w| w == key)? + i;
    let (id, _) = quoted(&line[j + key.len()..])?;
    let id = std::str::from_utf8(id).ok()?;
    (id.len() <= 64).then(|| id.to_string())
}

fn window(v: Option<&Value>, observed_ms: i64) -> Option<RateWindow> {
    let o = v?.as_object()?;
    let used = o.get("used_percent").and_then(Value::as_f64)?;
    let resets = o
        .get("resets_at")
        .and_then(Value::as_i64)
        .map(|s| s * 1000)
        .or_else(|| {
            o.get("resets_in_seconds")
                .and_then(Value::as_f64)
                .map(|s| observed_ms + (s * 1000.0) as i64)
        });
    Some(RateWindow {
        used_percent: used.clamp(0.0, 100.0),
        window_minutes: o.get("window_minutes").and_then(Value::as_u64),
        resets_at_ms: resets,
    })
}

fn quota(rl: &Value, observed_ms: i64) -> Option<QuotaSnapshot> {
    let o = rl.as_object()?;
    // 一次响应可能带好几组额度（limit_id：主额度是 codex，个别模型另有单独的一组），Codex 把最后处理的那组写进日志。
    // 只认主额度；没有 limit_id 的是旧版日志，也是主额度。
    if o.get("limit_id").and_then(Value::as_str).is_some_and(|id| !id.trim().eq_ignore_ascii_case("codex")) {
        return None;
    }
    let credits = o.get("credits").and_then(Value::as_object);
    let balance = credits.and_then(|c| c.get("balance")).and_then(|b| {
        b.as_f64().or_else(|| b.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
    });
    Some(QuotaSnapshot {
        observed_ms,
        primary: window(o.get("primary"), observed_ms),
        secondary: window(o.get("secondary"), observed_ms),
        plan_type: o.get("plan_type").and_then(Value::as_str).map(str::to_string),
        credits_balance: balance,
        has_credits: credits.and_then(|c| c.get("has_credits")).and_then(Value::as_bool),
        unlimited_credits: credits.and_then(|c| c.get("unlimited")).and_then(Value::as_bool),
    })
}

/// 解析一行感兴趣的行，产出 0~2 个事件（token_count 可能同时带用量和额度）。
pub fn parse(line: &[u8], out: &mut Vec<Event>) {
    match kind(line) {
        Kind::Meta => {
            if let Some(id) = session_id(line) {
                let root = json_str_at(line, br#""session_id":""#).filter(|r| !r.is_empty() && r.len() <= 64);
                out.push(Event::Meta { thread_id: id, cwd: json_str_at(line, br#""cwd":""#), root });
            }
        }
        Kind::Turn => {
            let Ok(v) = serde_json::from_slice::<Value>(line) else { return };
            if let Some(m) = v.pointer("/payload/model").and_then(Value::as_str) {
                if !m.is_empty() && m.len() <= 120 {
                    out.push(Event::Turn { model: m.to_string() });
                }
            }
        }
        Kind::Count => {
            let Some(ts) = ts_of(line) else { return };
            let Ok(v) = serde_json::from_slice::<Value>(line) else { return };
            let p = &v["payload"];
            if let Some(total) = p.pointer("/info/total_token_usage").and_then(Tok::from_usage) {
                let last = p.pointer("/info/last_token_usage").and_then(Tok::from_usage);
                out.push(Event::Usage { ts_ms: ts, total, last });
            }
            if let Some(q) = p.get("rate_limits").and_then(|rl| quota(rl, ts)) {
                out.push(Event::Quota(q));
            }
        }
        Kind::Record => {
            let Some(ts) = ts_of(line) else { return };
            let Ok(v) = serde_json::from_slice::<Value>(line) else { return };
            let p = &v["payload"];
            if let Some(total) = p.get("thread_token_usage").and_then(Tok::from_usage) {
                let last = p.get("usage").and_then(Tok::from_usage);
                out.push(Event::Usage { ts_ms: ts, total, last });
            }
        }
        Kind::Other => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_by_structural_head_only() {
        let rec = br#"{"timestamp":"2026-01-02T03:04:05.000Z","ordinal":7,"type":"token_usage_record","payload":{"response_id":"r1"}}"#;
        assert_eq!(kind(rec), Kind::Record);
        let tc = br#"{"timestamp":"2026-01-02T03:04:05Z","type":"event_msg","payload":{"type":"token_count","info":null}}"#;
        assert_eq!(kind(tc), Kind::Count);
        // 正文里出现同样的字样不算
        let msg = br#"{"timestamp":"2026-01-02T03:04:05Z","type":"response_item","payload":{"type":"message","content":"\"type\":\"token_count\""}}"#;
        assert_eq!(kind(msg), Kind::Other);
    }

    #[test]
    fn input_tokens_include_cache_reads() {
        let v: Value = serde_json::from_str(r#"{"input_tokens":100,"cached_input_tokens":80,"output_tokens":10,"reasoning_output_tokens":4}"#).unwrap();
        let t = Tok::from_usage(&v).unwrap();
        assert_eq!((t.inp, t.cr, t.out, t.rsn, t.total()), (20, 80, 10, 4, 110));
    }

    #[test]
    fn parses_quota_with_string_balance() {
        let line = br#"{"timestamp":"2026-01-02T03:04:05Z","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"primary":{"used_percent":42.0,"window_minutes":10080,"resets_at":1800000000},"secondary":null,"plan_type":"plus","credits":{"has_credits":true,"unlimited":false,"balance":"12.50"}}}}"#;
        let mut ev = vec![];
        parse(line, &mut ev);
        let Some(Event::Quota(q)) = ev.pop() else { panic!("no quota") };
        assert_eq!(q.primary.unwrap().resets_at_ms, Some(1_800_000_000_000));
        assert_eq!(q.credits_balance, Some(12.5));
        assert_eq!(q.plan_type.as_deref(), Some("plus"));
        assert!(q.secondary.is_none());
    }

    #[test]
    fn only_main_quota_bucket_counts() {
        let line = |id: &str| {
            format!(
                r#"{{"timestamp":"2026-01-02T03:04:05Z","type":"event_msg","payload":{{"type":"token_count","info":null,"rate_limits":{{"limit_id":{id},"primary":{{"used_percent":7.0,"window_minutes":10080,"resets_at":1800000000}},"secondary":null,"plan_type":"pro"}}}}}}"#
            )
        };
        let quotas = |l: String| {
            let mut ev = vec![];
            parse(l.as_bytes(), &mut ev);
            ev.into_iter().filter(|e| matches!(e, Event::Quota(_))).count()
        };
        assert_eq!(quotas(line(r#""codex""#)), 1);
        assert_eq!(quotas(line("null")), 1);
        // 某个模型单独的额度：不能当成主额度显示
        assert_eq!(quotas(line(r#""codex_secondary""#)), 0);
    }
}
