//! Antigravity 里各模型的价格（美元 / 百万 token，按公开 API 标准价折算，不是账单）。沿用上游的离线表；
//! Claude 模型用 Claude 的表。模型名先去掉思考档位后缀（-low / -medium / -high / -xhigh / -thinking）。

use chrono::NaiveDate;

use crate::common::tok::Tok;

pub const PRICE_CHECKED_AT: &str = "2026-11-30";

/// (模型, 输入, 缓存读取, 输出, 上市价 (输入, 缓存读取, 输出, 截止日期), 长上下文价)
type P = (&'static str, f64, f64, f64, Option<(f64, f64, f64, (i32, u32, u32))>, Option<(f64, f64, f64)>);
const GEMINI: &[P] = &[
    ("gemini-4-carbon", 4.0, 0.20, 20.0, Some((2.0, 0.10, 10.0, (2026, 12, 1))), None),
    ("gemini-4-argon", 4.0, 0.20, 20.0, Some((2.0, 0.10, 10.0, (2026, 12, 1))), None),
    ("gemini-4-neon", 3.0, 0.15, 15.0, None, None),
    ("gemini-4-hydrogen", 1.50, 0.075, 7.50, None, None),
    ("gemini-3.8-flash", 1.50, 0.15, 7.50, Some((0.75, 0.075, 3.75, (2027, 1, 1))), None),
    ("gemini-3.7-flash", 1.50, 0.15, 7.50, Some((0.75, 0.075, 3.75, (2027, 1, 1))), None),
    ("gemini-3.6-flash", 1.50, 0.15, 7.50, Some((0.75, 0.075, 3.75, (2027, 1, 1))), None),
    ("gemini-3.1-pro-preview", 2.0, 0.20, 12.0, None, Some((4.0, 0.40, 18.0))),
    ("gpt-oss-120b", 0.09, 0.09, 0.36, None, None),
];
const CLAUDE_IN_AGY: &[&str] = &["claude-opus-5-5", "claude-sonnet-5-5", "claude-opus-4-6", "claude-sonnet-4-6"];
const LONG_THRESHOLD: u64 = 200_000;

/// 去掉思考档位后缀，并把几个别名归到价格表里的名字
pub fn base_model(model: &str) -> &str {
    let id = match model.rsplit_once('-') {
        Some((b, "low" | "medium" | "high" | "xhigh" | "thinking")) => b,
        _ => model,
    };
    match id {
        "gemini-4-hydrogen-tiered" => "gemini-4-hydrogen",
        "gemini-3.1-pro" => "gemini-3.1-pro-preview",
        _ => id,
    }
}

/// `day` 是本地日期（上市价按日期切换）；`t` 是单步用量（长上下文按单步判断）
pub fn cost_usd(model: &str, t: &Tok, day: &str) -> Option<f64> {
    let id = base_model(model);
    if CLAUDE_IN_AGY.contains(&id) {
        return crate::claude::pricing::cost_usd(id, t, 0.0, false);
    }
    let p = GEMINI.iter().find(|p| p.0 == id)?;
    let (mut i, mut r, mut o) = (p.1, p.2, p.3);
    let d = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok();
    if let (Some((li, lr, lo, (y, m, dd))), Some(d)) = (p.4, d) {
        if NaiveDate::from_ymd_opt(y, m, dd).is_some_and(|cut| d < cut) {
            (i, r, o) = (li, lr, lo);
        }
    }
    if let Some((li, lr, lo)) = p.5 {
        if t.inp + t.cr > LONG_THRESHOLD {
            (i, r, o) = (li, lr, lo);
        }
    }
    Some(((t.inp + t.cw) as f64 * i + t.cr as f64 * r + t.out as f64 * o) / 1e6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffixes_launch_prices_and_claude_models() {
        let t = Tok { inp: 1_000_000, ..Default::default() };
        assert_eq!(base_model("gemini-4-hydrogen-tiered-xhigh"), "gemini-4-hydrogen");
        assert_eq!(cost_usd("gemini-4-neon-high", &t, "2026-11-20"), Some(3.0));
        assert_eq!(cost_usd("gemini-4-carbon-high", &t, "2026-11-20"), Some(2.0));
        assert_eq!(cost_usd("gemini-4-carbon-high", &t, "2026-12-02"), Some(4.0));
        assert_eq!(cost_usd("claude-opus-5-5-high", &t, "2026-12-02"), Some(4.0));
        assert_eq!(cost_usd("mystery", &t, "2026-12-02"), None);
    }
}
