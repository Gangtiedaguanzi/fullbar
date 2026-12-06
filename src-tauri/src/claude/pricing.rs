//! Claude 模型价格（美元 / 百万 token，按公开 API 标准价折算，不是账单）。沿用上游 codex-cockpit 的离线表。
//! Antigravity 里的 Claude 模型也用这张表。

use crate::common::tok::Tok;

pub const PRICE_CHECKED_AT: &str = "2026-11-09";

/// (模型, 输入, 缓存写入 5 分钟, 缓存写入 1 小时, 缓存读取, 输出)
const PRICES: &[(&str, f64, f64, f64, f64, f64)] = &[
    ("claude-fable-5-2", 8.0, 10.0, 16.0, 0.20, 40.0),
    ("claude-mythos-5-2", 8.0, 10.0, 16.0, 0.20, 40.0),
    ("claude-fable-5-1", 10.0, 12.5, 20.0, 0.25, 50.0),
    ("claude-mythos-5-1", 10.0, 12.5, 20.0, 0.25, 50.0),
    ("claude-fable-5", 10.0, 12.5, 20.0, 1.0, 50.0),
    ("claude-mythos-5", 10.0, 12.5, 20.0, 1.0, 50.0),
    ("claude-opus-5-5", 4.0, 5.0, 8.0, 0.20, 20.0),
    ("claude-opus-5", 5.0, 6.25, 10.0, 0.50, 25.0),
    ("claude-opus-4-8", 5.0, 6.25, 10.0, 0.50, 25.0),
    ("claude-opus-4-7", 5.0, 6.25, 10.0, 0.50, 25.0),
    ("claude-opus-4-6", 5.0, 6.25, 10.0, 0.50, 25.0),
    ("claude-opus-4-5", 5.0, 6.25, 10.0, 0.50, 25.0),
    ("claude-opus-4-1", 15.0, 18.75, 30.0, 1.50, 75.0),
    ("claude-opus-4", 15.0, 18.75, 30.0, 1.50, 75.0),
    ("claude-sonnet-5-5", 2.0, 2.5, 4.0, 0.10, 10.0),
    ("claude-sonnet-5", 2.0, 2.5, 4.0, 0.20, 10.0),
    ("claude-sonnet-4-6", 3.0, 3.75, 6.0, 0.30, 15.0),
    ("claude-sonnet-4-5", 3.0, 3.75, 6.0, 0.30, 15.0),
    ("claude-sonnet-4", 3.0, 3.75, 6.0, 0.30, 15.0),
    ("claude-haiku-5-5", 0.10, 0.125, 0.20, 0.01, 0.50),
    ("claude-haiku-4-5", 1.0, 1.25, 2.0, 0.10, 5.0),
];

/// Haiku 5.5 单次请求输入超过 20 万 token 的长上下文价
const HAIKU_LONG: (f64, f64, f64, f64, f64) = (0.50, 0.625, 1.0, 0.05, 2.50);
const LONG_THRESHOLD: u64 = 200_000;

/// 认模型名：完全相同，或后面跟日期（-20261101）、`[1m]`、`@…` 之类后缀；长的名字优先，避免 opus-5 吃掉 opus-5-5。
fn find(model: &str) -> Option<&'static (&'static str, f64, f64, f64, f64, f64)> {
    let m = model.strip_prefix("anthropic.").unwrap_or(model);
    let mut best: Option<&(&str, f64, f64, f64, f64, f64)> = None;
    for p in PRICES {
        let Some(rest) = m.strip_prefix(p.0) else { continue };
        let ok = rest.is_empty()
            || rest.starts_with('[')
            || rest.starts_with('@')
            || rest.strip_prefix('-').is_some_and(|d| d.len() >= 8 && d.bytes().take(8).all(|b| b.is_ascii_digit()));
        if ok && best.is_none_or(|b| p.0.len() > b.0.len()) {
            best = Some(p);
        }
    }
    best
}

/// `cw_1h` 是缓存写入里按 1 小时缓存计价的比例（0..=1）。`per_request` 为真时才判断长上下文价。
pub fn cost_usd(model: &str, t: &Tok, cw_1h: f64, per_request: bool) -> Option<f64> {
    let p = find(model)?;
    let (mut i, mut w5, mut w1, mut r, mut o) = (p.1, p.2, p.3, p.4, p.5);
    if per_request && p.0 == "claude-haiku-5-5" && t.inp + t.cw + t.cr > LONG_THRESHOLD {
        (i, w5, w1, r, o) = HAIKU_LONG;
    }
    let cw1 = t.cw as f64 * cw_1h.clamp(0.0, 1.0);
    let cw5 = t.cw as f64 - cw1;
    Some((t.inp as f64 * i + cw5 * w5 + cw1 * w1 + t.cr as f64 * r + t.out as f64 * o) / 1e6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longest_name_wins_and_suffixes_are_accepted() {
        let t = Tok { inp: 1_000_000, ..Default::default() };
        assert_eq!(cost_usd("claude-opus-5-5", &t, 0.0, false), Some(4.0));
        assert_eq!(cost_usd("claude-opus-5", &t, 0.0, false), Some(5.0));
        assert_eq!(cost_usd("claude-opus-5-5-20261101", &t, 0.0, false), Some(4.0));
        assert_eq!(cost_usd("claude-opus-5-5[1m]", &t, 0.0, false), Some(4.0));
        assert_eq!(cost_usd("claude-unknown-9", &t, 0.0, false), None);
        let w = Tok { cw: 1_000_000, ..Default::default() };
        assert_eq!(cost_usd("claude-opus-5-5", &w, 1.0, false), Some(8.0));
        assert_eq!(cost_usd("claude-opus-5-5", &w, 0.0, false), Some(5.0));
    }
}
