//! 一次性导入另一个本地工具记下的逐日账本，补回各平台日志已被清掉的早期历史。
//!
//! 文件路径由环境变量 `USAGE_COCKPIT_IMPORT_LEDGER` 给出（不写进代码和设置）；每个平台导入一次，导过就记在账本里。
//! 格式：`{"version":1,"days":{"YYYY-MM-DD":{"final":true,"rows":{"<agent>|<model>":[未缓存输入, 缓存读取, 输出, 近似]}}}}`，
//! agent 是 codex / claude / antigravity。只导入 final 的过去日子，原文件只读。
//!
//! 合并规则：
//! - App 账本里没有记录的日子（早于账本起点）：直接补上，账本起点前移。
//! - 两边都有记录、且这一天早于"日志可信起点"（现存最早的日志文件修改日，更早的文件可能被清掉了）：取合计较大的一边。
//! - 日志可信起点以后的日子：以 App 自己从日志读到的为准。

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use super::days::{record, Days};
use super::tok::Tok;

pub const IMPORT_ENV: &str = "USAGE_COCKPIT_IMPORT_LEDGER";

#[derive(Clone, Debug)]
pub struct ImportRow {
    pub day: String,
    pub model: String,
    pub tok: Tok,
}

/// 读出某个 agent 的全部 final 日子。文件不存在、格式不对返回 None。
pub fn read_rows(path: &Path, agent: &str) -> Option<Vec<ImportRow>> {
    let text = std::fs::read_to_string(path).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    if v.get("version").and_then(Value::as_u64) != Some(1) {
        return None;
    }
    let days = v.get("days")?.as_object()?;
    let mut out = Vec::new();
    for (day, d) in days {
        if day.len() != 10 || d.get("final").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let Some(rows) = d.get("rows").and_then(Value::as_object) else { continue };
        for (k, r) in rows {
            let Some((a, model)) = k.split_once('|') else { continue };
            if a != agent {
                continue;
            }
            let n = |i: usize| r.get(i).and_then(Value::as_u64).unwrap_or(0);
            let tok = Tok { inp: n(0), cr: n(1), out: n(2), cache_missing: crate::common::tok::cache_mask(r.get(1).and_then(Value::as_u64), None), ..Default::default() };
            if tok.total() > 0 {
                out.push(ImportRow { day: day.clone(), model: model.to_string(), tok });
            }
        }
    }
    Some(out)
}

fn day_total(days: &Days, day: &str) -> u64 {
    days.get(day).map_or(0, |m| m.values().map(|x| x.tok.total()).sum())
}

/// 按上面的规则并进账本。`price(模型, 用量, 日期)` 给导入的部分估成本。返回改动了几天。
pub fn merge(
    days: &mut Days,
    coverage_start: &mut Option<String>,
    rows: &[ImportRow],
    trusted_from: Option<&str>,
    today: &str,
    price: impl Fn(&str, &Tok, &str) -> Option<f64>,
) -> usize {
    let mut by_day: BTreeMap<&str, Vec<&ImportRow>> = BTreeMap::new();
    for r in rows.iter().filter(|r| r.day.as_str() < today) {
        by_day.entry(r.day.as_str()).or_default().push(r);
    }
    let mut changed = 0;
    let mut earliest: Option<&str> = None;
    for (day, rs) in by_day {
        let imported: u64 = rs.iter().map(|r| r.tok.total()).sum();
        let no_record = coverage_start.as_deref().is_none_or(|c| day < c);
        let replace = if no_record {
            true
        } else {
            trusted_from.is_none_or(|t| day < t) && imported > day_total(days, day)
        };
        if !replace {
            continue;
        }
        days.remove(day);
        for r in rs {
            record(days, day.to_string(), &r.model, &r.tok, price(&r.model, &r.tok, day));
        }
        changed += 1;
        if no_record {
            earliest = Some(earliest.map_or(day, |e: &str| e.min(day)));
        }
    }
    if let Some(e) = earliest {
        if coverage_start.as_deref().is_none_or(|c| e < c) {
            *coverage_start = Some(e.to_string());
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"version":1,"days":{
        "2026-01-01":{"final":true,"rows":{"claude|model-x":[10,100,5,false],"codex|gpt-y":[1,2,3,false]}},
        "2026-01-05":{"final":true,"rows":{"claude|model-x":[50,500,10,false]}},
        "2026-01-08":{"final":true,"rows":{"claude|model-x":[90,900,10,false]}},
        "2026-01-09":{"final":false,"rows":{"claude|model-x":[1,1,1,false]}}}}"#;

    #[test]
    fn fills_missing_days_and_only_raises_untrusted_days() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("ledger.json");
        std::fs::write(&p, SAMPLE).unwrap();
        let rows = read_rows(&p, "claude").unwrap();
        assert_eq!(rows.len(), 3);
        let mut days = Days::new();
        let mut cov = Some("2026-01-05".to_string());
        // App 自己记的：01-05 少（日志被清过）、01-08 多
        record(&mut days, "2026-01-05".into(), "model-x", &Tok { inp: 100, ..Default::default() }, Some(1.0));
        record(&mut days, "2026-01-08".into(), "model-x", &Tok { inp: 2000, ..Default::default() }, Some(1.0));
        let n = merge(&mut days, &mut cov, &rows, Some("2026-01-07"), "2026-01-10", |_, t, _| Some(t.total() as f64));
        assert_eq!(n, 2);
        assert_eq!(cov.as_deref(), Some("2026-01-01"));
        assert_eq!(day_total(&days, "2026-01-01"), 115);
        assert_eq!(day_total(&days, "2026-01-05"), 560);
        // 可信起点以后的日子以 App 为准
        assert_eq!(day_total(&days, "2026-01-08"), 2000);
        assert!(!days.contains_key("2026-01-09"));
    }
}
