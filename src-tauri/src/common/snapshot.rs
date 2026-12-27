//! 推给前端的统一快照（字段和前端 `PlatformSnapshot` 一一对应）。

use serde::{Deserialize, Serialize};

use super::days::{day_key, local_midnight_days_ago, Days};
use super::tok::Tok;

/// 热力图最多 26 周，多给几天余量
pub const DAYS_IN_SNAPSHOT: i64 = 196;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayView {
    pub day: String,
    /// None = 早于账本起点（无记录）；Some(0) = 有记录、没用
    pub tok: Option<Tok>,
    /// 有记录但全部没有价格时为 None（界面显示"未知"）
    pub cost: Option<f64>,
    pub unpriced: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cumulative {
    pub tok: Tok,
    pub since_ms: i64,
    pub threads: usize,
}

/// 一个额度窗口：Codex / Claude 的周、5 小时、按模型周限；Antigravity 的一组模型
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    pub id: String,
    pub label: String,
    pub used_percent: f64,
    pub window_minutes: Option<u64>,
    pub resets_at_ms: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Balance {
    pub amount: f64,
    pub currency: String,
    pub granted: Option<f64>,
    pub topped_up: Option<f64>,
}

/// 额度来源的状态：ok | loading | waiting | login | expired | not-running | no-key | error | unsupported | off
pub type QuotaState = &'static str;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformSnapshot {
    pub platform: &'static str,
    /// starting | scanning | ready | partial | missing
    pub status: String,
    pub home_label: String,
    pub progress: Option<[usize; 2]>,
    pub scanned_at_ms: Option<i64>,
    pub failed_files: usize,
    pub quota_state: QuotaState,
    pub quota_observed_ms: Option<i64>,
    pub limits: Vec<Limit>,
    pub plan: Option<String>,
    pub credits: Option<f64>,
    pub unlimited_credits: bool,
    pub balance: Option<Balance>,
    pub key_saved: bool,
    /// DeepSeek key 从哪来：keyring（用户在面板里粘贴的）| env（环境变量）；不含 key 本身
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_source: Option<&'static str>,
    pub latest_model: Option<String>,
    pub coverage_start: Option<String>,
    pub today: String,
    pub days: Vec<DayView>,
    pub cumulative: Option<Cumulative>,
    pub price_checked_at: String,
}

/// 最近 196 天的逐日视图。早于账本起点的日子是"无记录"（None），不是 0；
/// 有用量但一个价都没有的日子成本是 None（"未知"）。
pub fn day_views(days: &Days, coverage_start: Option<&str>, now: i64) -> Vec<DayView> {
    (0..DAYS_IN_SNAPSHOT)
        .rev()
        .map(|i| {
            let day = day_key(local_midnight_days_ago(now, i));
            if coverage_start.is_none_or(|c| day.as_str() < c) {
                return DayView { day, tok: None, cost: None, unpriced: 0 };
            }
            let mut tok = Tok::default();
            let (mut cost, mut unpriced) = (0.0, 0);
            if let Some(models) = days.get(&day) {
                for m in models.values() {
                    tok.add(&m.tok);
                    cost += m.cost;
                    unpriced += m.unpriced;
                }
            }
            let all_unpriced = tok.total() > 0 && unpriced >= tok.total() && cost == 0.0;
            DayView { day, tok: Some(tok), cost: if all_unpriced { None } else { Some(cost) }, unpriced }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::days::record;

    #[test]
    fn days_before_coverage_are_unknown_and_unpriced_days_are_not_zero() {
        let now = chrono::Utc::now().timestamp_millis();
        let today = day_key(now);
        let two_ago = day_key(local_midnight_days_ago(now, 2));
        let mut d = Days::new();
        record(&mut d, today.clone(), "mystery", &Tok { inp: 5, ..Default::default() }, None);
        let v = day_views(&d, Some(&two_ago), now);
        let n = v.len();
        assert_eq!(v[n - 1].day, today);
        assert_eq!(v[n - 1].cost, None);
        assert_eq!(v[n - 2].cost, Some(0.0));
        assert!(v[n - 3].tok.is_some());
        assert!(v[n - 4].tok.is_none());
    }
}
