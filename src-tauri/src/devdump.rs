//! 开发核对用：读 App 数据目录里的真实账本，生成四个平台的快照写到 `$UC_DUMP` 指向的文件，
//! 给浏览器预览加载（`?snap=`）。默认跳过：`cargo test --lib devdump -- --ignored`。
//! 只读账本，不写 App 数据；额度只按各自的限频取（`UC_DUMP_FORCE=agy,ds` 这样列出的平台强制取一次）。
//!
//! `measure_claude_backfill`：把真实的 Claude 账本复制到 `$UC_BENCH_DIR`，在副本上跑一次全量补读（真实限速、低优先级），
//! 量首次全量和之后每次启动的耗时，打印和原账本逐日对比的合计数。不改 App 数据。

#[cfg(test)]
mod tests {
    use crate::common::service::{now_ms, Source};

    #[test]
    #[ignore]
    fn dump_real_snapshots() {
        let Some(out) = std::env::var_os("UC_DUMP") else { return };
        let dir = dirs::data_dir().unwrap().join("app.fullbar.desktop");
        let now = now_ms();
        // UC_DUMP_FORCE=agy,ds 之类：只对列出的平台强制取一次额度
        let force_list = std::env::var("UC_DUMP_FORCE").unwrap_or_default();
        let force = |id: &str| force_list.split(',').any(|x| x.trim() == id || x.trim() == "all");
        let codex = crate::codex::CodexSource::new(dir.join("codex-ledger.json"));
        let mut claude = crate::claude::ClaudeSource::new(dir.join("claude-ledger.json"), Default::default());
        let mut agy = crate::agy::AgySource::new(dir.join("agy-ledger.json"));
        let mut ds = crate::ds::DsSource::new(dir.join("ds-ledger.json"));
        claude.poll_quota(now, force("claude"));
        agy.poll_quota(now, force("agy"));
        ds.poll_quota(now, force("ds"));
        let snaps = vec![
            codex.snapshot("ready", Some(now), 0, now),
            claude.snapshot("ready", Some(now), 0, now),
            agy.snapshot("ready", Some(now), 0, now),
            ds.snapshot("ready", Some(now), 0, now),
        ];
        std::fs::write(out, serde_json::to_vec(&snaps).unwrap()).unwrap();
    }

    #[test]
    #[ignore]
    fn measure_claude_backfill() {
        use crate::common::ledger::DayLedger;
        use std::time::Instant;
        let Some(bench) = std::env::var_os("UC_BENCH_DIR") else { return };
        crate::winfx::lower_current_thread_priority();
        let real = dirs::data_dir().unwrap().join("app.fullbar.desktop").join("claude-ledger.json");
        let copy = std::path::Path::new(&bench).join("claude-ledger.json");
        std::fs::create_dir_all(&bench).unwrap();
        std::fs::copy(&real, &copy).unwrap();
        let old = DayLedger::load(&copy);
        // 模拟 M3 之前的账本（没有补读标记）
        let mut src = crate::claude::ClaudeSource::new(copy.clone(), Default::default());
        src.l.rebuilt = None;
        let t0 = Instant::now();
        let mut rounds = 0;
        loop {
            rounds += 1;
            let out = src.scan(now_ms(), &mut |_| {});
            if !out.more {
                break;
            }
        }
        let full = t0.elapsed();
        src.save();
        let t1 = Instant::now();
        let mut again = crate::claude::ClaudeSource::new(copy.clone(), Default::default());
        let load = t1.elapsed();
        let out = again.scan(now_ms(), &mut |_| {});
        let restart = t1.elapsed();
        println!("full backfill: {:.1}s in {rounds} rounds; restart: load {:.2}s, load+scan {:.2}s (more={})", full.as_secs_f64(), load.as_secs_f64(), restart.as_secs_f64(), out.more);
        let tot = |l: &DayLedger, d: &str| l.days.get(d).map_or(0u64, |m| m.values().map(|x| x.tok.total()).sum());
        let mut keys: Vec<&String> = old.days.keys().chain(again.l.days.keys()).collect();
        keys.sort();
        keys.dedup();
        for d in keys {
            let (a, b) = (tot(&old, d), tot(&again.l, d));
            if a != b {
                println!("{d}: old {:.2}e8 -> new {:.2}e8", a as f64 / 1e8, b as f64 / 1e8);
            }
        }
        let sum = |l: &DayLedger| l.days.values().flat_map(|m| m.values()).map(|x| x.tok.total()).sum::<u64>();
        let task_sum: u64 = again.l.tasks.values().map(|t| t.total()).sum();
        println!("total old {:.2}e8 new {:.2}e8; tasks {} (sum {:.2}e8, with project {}); coverage {:?}; seen {}", sum(&old) as f64 / 1e8, sum(&again.l) as f64 / 1e8, again.l.tasks.len(), task_sum as f64 / 1e8, again.l.tasks.values().filter(|t| !t.project.is_empty()).count(), again.l.coverage_start, again.l.seen.len());
    }
}
