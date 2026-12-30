//! 逐日账本的公共部分：按本地时区 00:00 切日；日期 → 模型 → 用量。

use std::collections::BTreeMap;

use chrono::{Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};

use super::tok::Tok;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DayModel {
    pub tok: Tok,
    /// 有价格部分的估算成本（美元）
    pub cost: f64,
    /// 没有价格的 token 数（成本显示"未知"，不当 0）
    pub unpriced: u64,
    /// WorkBuddy 同一次调用会补报缓存。分别统计仍缺读取、写入信息的调用数。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) cache_gaps: Option<[u64; 2]>,
}

/// 日期（本地 "YYYY-MM-DD"）→ 模型 → 用量
pub type Days = BTreeMap<String, BTreeMap<String, DayModel>>;

pub fn record(days: &mut Days, day: String, model: &str, delta: &Tok, cost: Option<f64>) {
    let e = days.entry(day).or_default().entry(model.to_string()).or_default();
    e.tok.add(delta);
    match cost {
        Some(c) => e.cost += c,
        None => e.unpriced += delta.total(),
    }
}

/// 毫秒时间戳 → 本地日期 "YYYY-MM-DD"（按本地时区 00:00 切日）
pub fn day_key(ms: i64) -> String {
    match Local.timestamp_millis_opt(ms).single() {
        Some(d) => d.format("%Y-%m-%d").to_string(),
        None => "1970-01-01".into(),
    }
}

/// 本地日期当天 00:00 的毫秒时间戳
pub fn day_start_ms(key: &str) -> Option<i64> {
    let d = NaiveDate::parse_from_str(key, "%Y-%m-%d").ok()?;
    let naive = d.and_hms_opt(0, 0, 0)?;
    Local.from_local_datetime(&naive).earliest().map(|t| t.timestamp_millis())
}

/// 今天往前 n 天那天的 00:00
pub fn local_midnight_days_ago(now_ms: i64, n: i64) -> i64 {
    let today = Local.timestamp_millis_opt(now_ms).single().map(|d| d.date_naive());
    let Some(today) = today else { return now_ms };
    let d = today - chrono::Duration::days(n);
    day_start_ms(&d.format("%Y-%m-%d").to_string()).unwrap_or(now_ms)
}

/// 前一天的日期键
pub fn prev_day(key: &str) -> String {
    NaiveDate::parse_from_str(key, "%Y-%m-%d")
        .map(|d| (d - chrono::Duration::days(1)).format("%Y-%m-%d").to_string())
        .unwrap_or_else(|_| key.to_string())
}

/// 后一天的日期键
pub fn next_day(key: &str) -> String {
    NaiveDate::parse_from_str(key, "%Y-%m-%d")
        .map(|d| (d + chrono::Duration::days(1)).format("%Y-%m-%d").to_string())
        .unwrap_or_else(|_| key.to_string())
}
