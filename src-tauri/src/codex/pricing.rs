//! 成本估算（按公开 API 标准价折算，不是账单）。价格表沿用上游 codex-cockpit 的离线表，
//! 核对日期见 PRICE_CHECKED_AT；表里没有的模型返回 None（界面显示"未知"，不当 0）。

use super::parse::Tok;

pub const PRICE_CHECKED_AT: &str = "2026-11-17";

/// (模型, 输入, 缓存读取, 输出)，美元 / 百万 token
const PRICES: &[(&str, f64, f64, f64)] = &[
    ("gpt-6.2-astra", 8.0, 0.40, 40.0),
    ("gpt-6.2-sol", 2.0, 0.10, 10.0),
    ("gpt-6.1-sol", 2.0, 0.10, 10.0),
    ("gpt-6.1-terra", 1.0, 0.05, 5.0),
    ("gpt-6-astra", 10.0, 1.0, 50.0),
    ("gpt-6-sol", 2.0, 0.20, 10.0),
    ("gpt-6-luna", 0.10, 0.01, 0.50),
    ("gpt-5.6-sol", 4.0, 0.40, 20.0),
    ("gpt-5.6-terra", 2.0, 0.20, 12.0),
    ("gpt-5.6-luna", 0.20, 0.02, 1.20),
];

/// 单次请求输入超过 272K 时按长上下文档计价（输入 ×2、输出 ×1.5），只限官方标明的型号。
const LONG_CONTEXT: &[&str] = &[
    "gpt-5.6-sol", "gpt-5.6-terra", "gpt-5.6-luna", "gpt-6-sol", "gpt-6-astra", "gpt-6-luna",
    "gpt-6.2-astra", "gpt-6.2-sol", "gpt-6.1-sol", "gpt-6.1-terra",
];

fn key(model: &str) -> &str {
    model.strip_prefix("openai/").unwrap_or(model)
}

/// `per_request` 为真表示 `t` 是单次请求的用量（才能判断长上下文档）。
pub fn cost_usd(model: &str, t: &Tok, per_request: bool) -> Option<f64> {
    let k = key(model);
    let &(_, input, cache, output) = PRICES.iter().find(|p| p.0 == k)?;
    let prompt = t.inp + t.cw + t.cr;
    let high = per_request && prompt > 272_000 && LONG_CONTEXT.contains(&k);
    let (mi, mo) = if high { (2.0, 1.5) } else { (1.0, 1.0) };
    Some(((t.inp + t.cw) as f64 * input * mi + t.cr as f64 * cache * mi + t.out as f64 * output * mo) / 1e6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices_known_and_unknown_models() {
        let t = Tok { inp: 1_000_000, cw: 0, cr: 1_000_000, out: 1_000_000, ..Default::default() };
        let c = cost_usd("gpt-6.2-sol", &t, false).unwrap();
        assert!((c - (2.0 + 0.10 + 10.0)).abs() < 1e-9);
        assert!(cost_usd("openai/gpt-6.2-sol", &t, false).is_some());
        assert!(cost_usd("some-new-model", &t, false).is_none());
    }

    #[test]
    fn long_context_only_for_single_requests() {
        let t = Tok { inp: 300_000, cw: 0, cr: 0, out: 0, ..Default::default() };
        let base = cost_usd("gpt-6.2-sol", &t, false).unwrap();
        let high = cost_usd("gpt-6.2-sol", &t, true).unwrap();
        assert!((high - base * 2.0).abs() < 1e-9);
    }
}
