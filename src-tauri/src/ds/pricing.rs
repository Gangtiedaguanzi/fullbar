//! DeepSeek 价格（美元 / 百万 token，官方价格页 api-docs.deepseek.com/quick_start/pricing，2026-12-05 查）。
//! 高峰时段（UTC 周一到周五 01:00–04:00、06:00–10:00，即北京时间 9–12 点、14–18 点）按原价，
//! 其余时段半价。中国法定节假日全天半价——这里不认节假日，按工作日算（略偏高）。

use chrono::{Datelike, TimeZone, Timelike, Utc, Weekday};

use crate::common::tok::Tok;

pub const PRICE_CHECKED_AT: &str = "2026-12-05";

/// (模型, 缓存命中输入, 缓存未命中输入, 输出)，高峰价
const PRICES: &[(&str, f64, f64, f64)] = &[
    // DeepSeek-V4.1-Flash-1017；旧名 deepseek-v4-flash 已下线，按 Flash 价计
    ("deepseek-flash", 0.006, 0.3, 1.2),
    ("deepseek-v4-flash", 0.006, 0.3, 1.2),
    ("deepseek-v4-flash-vision-exp", 0.006, 0.3, 1.2),
    // DeepSeek-V4-Pro-0813
    ("deepseek-v4-pro", 0.044, 1.32, 3.96),
];

pub fn is_peak(ts_ms: i64) -> bool {
    let Some(t) = Utc.timestamp_millis_opt(ts_ms).single() else { return true };
    if matches!(t.weekday(), Weekday::Sat | Weekday::Sun) {
        return false;
    }
    matches!(t.hour(), 1..=3 | 6..=9)
}

pub fn cost_usd(model: &str, t: &Tok, ts_ms: i64) -> Option<f64> {
    let m = model.strip_prefix("deepseek/").unwrap_or(model);
    let &(_, hit, miss, out) = PRICES.iter().find(|p| p.0 == m)?;
    let k = if is_peak(ts_ms) { 1.0 } else { 0.5 };
    Some(k * ((t.inp + t.cw) as f64 * miss + t.cr as f64 * hit + t.out as f64 * out) / 1e6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_hours_and_half_price() {
        // 2026-12-01 是周二；UTC 02:00 高峰，UTC 12:00 空闲；12-05 是周六
        let peak = Utc.with_ymd_and_hms(2026, 12, 1, 2, 0, 0).unwrap().timestamp_millis();
        let off = Utc.with_ymd_and_hms(2026, 12, 1, 12, 0, 0).unwrap().timestamp_millis();
        let sat = Utc.with_ymd_and_hms(2026, 12, 5, 2, 0, 0).unwrap().timestamp_millis();
        assert!(is_peak(peak) && !is_peak(off) && !is_peak(sat));
        let t = Tok { inp: 1_000_000, cr: 1_000_000, out: 1_000_000, ..Default::default() };
        let full = cost_usd("deepseek-flash", &t, peak).unwrap();
        assert!((full - 1.506).abs() < 1e-9);
        assert!((cost_usd("deepseek-flash", &t, off).unwrap() - full / 2.0).abs() < 1e-9);
        assert!(cost_usd("deepseek-v4-pro", &t, peak).unwrap() > full);
        assert_eq!(cost_usd("deepseek-chat", &t, peak), None);
    }
}
