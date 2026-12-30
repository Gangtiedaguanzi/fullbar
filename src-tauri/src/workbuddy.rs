//! WorkBuddy 用量元数据。参考 wb-token-meter 的 providerData 字段和父子会话布局。
//! 不访问数据库、登录文件、正文或会话标题字段。积分与订阅余额均不能从 token 推算。
use serde::Deserialize;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use crate::common::days::{day_key, DayModel};
use crate::common::ledger::{task_rows, DayLedger, Dup, FilePos, TaskRef, TaskRow};
use crate::common::reader::{scan_lines, Throttle};
use crate::common::service::{ScanOutcome, Source};
use crate::common::snapshot::{day_views, Cumulative, PlatformSnapshot};
use crate::common::tok::Tok;
use crate::common::{directory, mtime_ms, plain, subdirs, FileInfo};

fn home() -> Option<PathBuf> {
    dirs::home_dir().map(|p| p.join(".workbuddy"))
}

pub fn installed() -> bool {
    home().is_some_and(|p| directory(&p) && directory(&p.join("projects")))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    timestamp: Option<i64>,
    cwd: Option<String>,
    id: Option<String>,
    role: Option<String>,
    provider_data: Option<Provider>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Provider {
    model: Option<String>,
    request_model_id: Option<String>,
    trace_id: Option<String>,
    usage: Option<Usage>,
    raw_usage: Option<RawUsage>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Usage {
    input_tokens: u64,
    output_tokens: u64,
    total_tokens: Option<u64>,
    input_tokens_details: Option<Vec<Detail>>,
    output_tokens_details: Option<Vec<Detail>>,
}

#[derive(Deserialize)]
struct Detail {
    cached_tokens: Option<u64>,
    reasoning_tokens: Option<u64>,
}

// 部分版本只提供 rawUsage。prompt_tokens 含读写量；同一行的两套统计只取一份。
#[derive(Deserialize)]
struct RawUsage {
    prompt_tokens: Option<u64>,
    completion_tokens: Option<u64>,
    total_tokens: Option<u64>,
    prompt_cache_hit_tokens: Option<u64>,
    cached_tokens: Option<u64>,
    prompt_tokens_details: Option<Detail>,
    cache_read_input_tokens: Option<u64>,
    prompt_cache_write_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    completion_thinking_tokens: Option<u64>,
}

impl RawUsage {
    fn tokens(self) -> Option<Tok> {
        let read = [
            self.prompt_cache_hit_tokens,
            self.cached_tokens,
            self.prompt_tokens_details.and_then(|v| v.cached_tokens),
            self.cache_read_input_tokens,
        ]
        .into_iter()
        .flatten()
        .max();
        let write = self
            .prompt_cache_write_tokens
            .max(self.cache_creation_input_tokens);
        let (cr, cw) = (read.unwrap_or(0), write.unwrap_or(0));
        let (input, output) = (self.prompt_tokens?, self.completion_tokens?);
        let total = input.checked_add(output)?;
        if total > 1_000_000_000 || self.total_tokens.is_some_and(|t| t != total) {
            return None;
        }
        Some(Tok {
            inp: input.checked_sub(cr)?.checked_sub(cw)?,
            cr,
            cw,
            out: output,
            rsn: self.completion_thinking_tokens.unwrap_or(0).min(output),
            cache_missing: crate::common::tok::cache_mask(read, write),
        })
    }
}

impl Usage {
    fn tokens(self) -> Option<Tok> {
        let sum = |details: Option<Vec<Detail>>, get: fn(Detail) -> Option<u64>| {
            details
                .unwrap_or_default()
                .into_iter()
                .filter_map(get)
                .try_fold(0u64, u64::checked_add)
        };
        let has_read = self
            .input_tokens_details
            .as_ref()
            .is_some_and(|ds| ds.iter().any(|d| d.cached_tokens.is_some()));
        let cr = sum(self.input_tokens_details, |d| d.cached_tokens)?;
        let rsn = sum(self.output_tokens_details, |d| d.reasoning_tokens)?;
        let out = self.output_tokens;
        let total = self.input_tokens.checked_add(out)?;
        if total > 1_000_000_000 || cr > 1_000_000_000 || rsn > out {
            return None;
        }
        // 命中通常已含在输入内；只有 total 明确给出额外缓存时才另加。
        let inp = match self.total_tokens {
            Some(n) if n == total + cr => self.input_tokens,
            Some(n) if n != total => return None,
            _ => self.input_tokens.checked_sub(cr)?,
        };
        Some(Tok {
            inp,
            cr,
            out,
            rsn,
            cw: 0,
            cache_missing: crate::common::tok::cache_mask(has_read.then_some(cr), None),
        })
    }
}

// 输入已拆成未缓存、读、写。重复行补报命中时只能重分配，不能把命中再加一次。
fn merge_usage(a: Tok, b: Tok) -> Tok {
    let input = |t: Tok| t.inp + t.cr + t.cw;
    let (mut t, other) = if (input(a), a.cr, a.cw) >= (input(b), b.cr, b.cw) {
        (a, b)
    } else {
        (b, a)
    };
    if input(t) == input(other) {
        let cr = t.cr.max(other.cr);
        let cw = t.cw.max(other.cw);
        // 互相矛盾的拆分不能拼成一条超过总输入的记录。
        if let Some(inp) = input(t).checked_sub(cr + cw) {
            t.inp = inp;
            t.cr = cr;
            t.cw = cw;
            t.cache_missing &= other.cache_missing;
        }
    }
    t.out = t.out.max(other.out);
    t.rsn = t.rsn.max(other.rsn);
    t
}

// 初次计入由共用账本完成。只有同一调用更新时才替换它的分量，日和任务用同一口径。
fn update_model(m: &mut DayModel, old: Option<Tok>, new: Tok) {
    let gaps = |t: Tok| {
        let input = t.inp + t.cr + t.cw > 0;
        [
            u64::from(input && t.cache_missing & 1 != 0),
            u64::from(input && t.cache_missing & 2 != 0),
        ]
    };
    let rest = m.tok.minus(&old.unwrap_or(new));
    // 旧账本没有缺报计数。若还有其他输入，保守保留原来的未知标记。
    let counts = m.cache_gaps.get_or_insert_with(|| {
        let [r, w] = gaps(rest);
        let [dr, dw] = gaps(old.unwrap_or_default());
        [r + dr, w + dw]
    });
    let before = gaps(old.unwrap_or_default());
    let after = gaps(new);
    for i in 0..2 {
        counts[i] = counts[i].saturating_sub(before[i]) + after[i];
    }
    m.tok = rest;
    m.tok.add(&new);
    m.tok.cache_missing = u8::from(counts[0] > 0) | (u8::from(counts[1] > 0) << 1);
    m.unpriced = m.tok.total();
}

fn record_usage(l: &mut DayLedger, key: String, ts: i64, model: &str, tok: Tok, task: TaskRef<'_>) {
    let old = if let Some(s) = l.seen.get_mut(&key) {
        if l.frozen_through.as_ref().is_some_and(|day| &s.day <= day) {
            return;
        }
        let merged = merge_usage(s.tok, tok);
        if merged == s.tok {
            return;
        }
        Some(std::mem::replace(&mut s.tok, merged))
    } else {
        if !l.add(
            Some(key.clone()),
            ts,
            model,
            tok,
            Dup::First,
            Some(task),
            |_| None,
        ) {
            return;
        }
        None
    };
    let s = &l.seen[&key];
    if let Some(m) = l.days.get_mut(&s.day).and_then(|d| d.get_mut(&s.model)) {
        update_model(m, old, s.tok);
    }
    if let Some(m) = s
        .task
        .as_ref()
        .and_then(|id| l.tasks.get_mut(id))
        .and_then(|t| t.models.get_mut(&s.model))
    {
        update_model(m, old, s.tok);
    }
}

// 仅用于账本去重，不把项目路径、调用标识原文写进账本。
fn fingerprint(value: impl Hash) -> String {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    format!("{:016x}", h.finish())
}

fn list(path: &Path, parent: Option<&str>, out: &mut Vec<(String, FileInfo)>) {
    if !directory(path) {
        return;
    }
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for e in entries.flatten() {
        if crate::common::consent::revoked("workbuddy") {
            return;
        }
        let p = e.path();
        let Some(id) = p
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty() && s.len() <= 160 && !s.chars().any(char::is_control))
        else {
            continue;
        };
        let Some(md) = plain(&p) else { continue };
        if md.is_dir() && parent.is_none() {
            if let Some(session) = p
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| n.len() <= 160 && !n.chars().any(char::is_control))
            {
                list(&p.join("subagents"), Some(session), out);
            }
        } else if md.is_file() && p.extension().is_some_and(|ext| ext == "jsonl") {
            out.push((
                parent.unwrap_or(id).to_owned(),
                FileInfo {
                    key: fingerprint(&p),
                    path: p,
                    size: md.len(),
                    mtime_ms: mtime_ms(&md),
                },
            ));
        }
    }
}

pub struct WorkBuddy {
    root: Option<PathBuf>,
    path: PathBuf,
    ledger: DayLedger,
    throttle: Throttle,
}

impl WorkBuddy {
    pub fn new(path: PathBuf) -> Self {
        Self {
            root: home(),
            ledger: DayLedger::load(&path),
            path,
            throttle: Throttle::new(12.0),
        }
    }

    fn ingest(
        &mut self,
        session: &str,
        file: &FileInfo,
        now: i64,
        mut revoked: impl FnMut() -> bool,
    ) -> std::io::Result<bool> {
        let l = &mut self.ledger;
        let pos = l.files.get(&file.key);
        // 升级后只补找一次已有会话的目录名，不重计以往的 token。
        let backfill = l.rebuilt.is_none() && pos.is_some();
        if !backfill && pos.is_some_and(|p| p.size == file.size && p.mtime_ms == file.mtime_ms) {
            return Ok(false);
        }
        let resume = pos
            .filter(|p| p.size < file.size || (p.size == file.size && p.mtime_ms == file.mtime_ms))
            .map_or(0, |p| p.offset);
        let start = if backfill { 0 } else { resume };
        let mut project = String::new();
        let mut stopped = false;
        let offset = scan_lines(
            &file.path,
            start,
            None,
            &mut self.throttle,
            |_| true,
            |offset, line| {
                if revoked() {
                    stopped = true;
                    return false;
                }
                if !line.windows(14).any(|w| w == br#""providerData""#)
                    && !line.windows(5).any(|w| w == br#""cwd""#)
                {
                    return true;
                }
                let Ok(row) = serde_json::from_slice::<Row>(line) else {
                    return true;
                };
                if project.is_empty() {
                    project =
                        crate::common::project_leaf(row.cwd.as_deref().unwrap_or("")).to_owned();
                }
                if offset < resume || row.role.as_deref() == Some("user") {
                    return true;
                }
                let Some(ts) = row.timestamp else { return true };
                if ts < 1_704_067_200_000 || ts > now + 300_000 {
                    return true;
                }
                let Some(p) = row.provider_data else {
                    return true;
                };
                let legacy = p.usage.and_then(Usage::tokens);
                let raw = p.raw_usage.and_then(RawUsage::tokens);
                let Some(tok) = (match (legacy, raw) {
                    (Some(a), Some(b))
                        if a.total() == b.total()
                            && b.cache_missing & 1 == 0
                            && (a.cache_missing & 1 != 0
                                || (a.cr == b.cr && b.cache_missing == 0)) =>
                    {
                        Some(b)
                    }
                    (a, b) => a.or(b),
                }) else {
                    return true;
                };
                let model = p
                    .model
                    .filter(|s| !s.is_empty())
                    .or(p.request_model_id)
                    .filter(|s| s.len() <= 120 && !s.chars().any(char::is_control))
                    .unwrap_or_default();
                let key = match p
                    .trace_id
                    .or_else(|| legacy.is_none().then_some(row.id).flatten())
                    .filter(|s| !s.is_empty())
                {
                    Some(id) => fingerprint((id, ts, &model)),
                    None => fingerprint((&file.key, offset, ts, &model)),
                };
                record_usage(
                    l,
                    key,
                    ts,
                    &model,
                    tok,
                    TaskRef {
                        id: session,
                        project: &project,
                    },
                );
                true
            },
        )?;
        // scan_lines 提前退出时返回的是下一行偏移，不能把未入账的行标成已读。
        if stopped {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        if !project.is_empty() {
            if let Some(t) = l.tasks.get_mut(session) {
                if t.project.is_empty()
                    || file
                        .path
                        .parent()
                        .is_some_and(|p| !p.ends_with("subagents"))
                {
                    t.project = project;
                }
            }
        }
        l.files.insert(
            file.key.clone(),
            FilePos {
                offset,
                size: file.size,
                mtime_ms: file.mtime_ms,
            },
        );
        Ok(true)
    }

    fn scan_files(&mut self, files: &[(String, FileInfo)], now: i64) -> ScanOutcome {
        let mut changed = false;
        let mut failed = 0;
        for (session, file) in files {
            if crate::common::consent::revoked(self.id()) {
                return ScanOutcome {
                    found: false,
                    changed,
                    failed_files: failed,
                    more: false,
                };
            }
            match self.ingest(session, file, now, || {
                crate::common::consent::revoked("workbuddy")
            }) {
                Ok(c) => changed |= c,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {
                    return ScanOutcome {
                        found: false,
                        changed: false,
                        failed_files: failed,
                        more: false,
                    };
                }
                Err(_) => failed += 1,
            }
        }
        // 首次扫描有文件未读完时，提前确定覆盖起点会永久排除更早的记录。
        if failed == 0 && !crate::common::consent::revoked(self.id()) {
            if !files.is_empty() && self.ledger.rebuilt.is_none() {
                self.ledger.rebuilt = Some(day_key(now));
                changed = true;
            }
            if let Some(day) = self.ledger.days.keys().next().cloned() {
                self.ledger.coverage_start = Some(day);
                changed |= self.ledger.freeze(now);
            }
        }
        ScanOutcome {
            found: !files.is_empty() || !self.ledger.days.is_empty(),
            changed,
            failed_files: failed,
            more: false,
        }
    }
}

impl Source for WorkBuddy {
    fn id(&self) -> &'static str {
        "workbuddy"
    }
    fn scan(&mut self, now: i64, _: &mut dyn FnMut(PlatformSnapshot)) -> ScanOutcome {
        let mut files = vec![];
        if let Some(root) = self.root.as_ref().filter(|p| directory(p)) {
            for project in subdirs(&root.join("projects")) {
                if crate::common::consent::revoked(self.id()) {
                    break;
                }
                list(&project, None, &mut files);
            }
        }
        files.sort_by_key(|(_, f)| f.mtime_ms);
        self.scan_files(&files, now)
    }
    fn save(&mut self) {
        let _ = self.ledger.save(&self.path);
    }
    fn tasks(&self) -> Vec<TaskRow> {
        task_rows(self.id(), &self.ledger.tasks)
    }
    fn snapshot(
        &self,
        status: &str,
        scanned_at_ms: Option<i64>,
        failed_files: usize,
        now: i64,
    ) -> PlatformSnapshot {
        let l = &self.ledger;
        PlatformSnapshot {
            platform: self.id(),
            status: if failed_files > 0 && status == "ready" {
                "partial"
            } else {
                status
            }
            .into(),
            home_label: "~/.workbuddy/projects".into(),
            progress: None,
            scanned_at_ms,
            failed_files,
            quota_state: "unsupported",
            quota_observed_ms: None,
            limits: vec![],
            plan: None,
            credits: None,
            unlimited_credits: false,
            balance: None,
            key_saved: false,
            key_source: None,
            latest_model: l.latest_model.clone(),
            coverage_start: l.coverage_start.clone(),
            today: day_key(now),
            days: day_views(&l.days, l.coverage_start.as_deref(), now),
            cumulative: l.cumulative().map(|(tok, since_ms)| Cumulative {
                tok,
                since_ms,
                threads: l.tasks.len(),
            }),
            price_checked_at: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::consent::Consent;
    use std::io::Write;

    #[test]
    fn late_cache_details_replace_input_in_days_and_tasks() {
        let now = crate::common::service::now_ms();
        for raw in [false, true] {
            for reverse in [false, true] {
                let tmp = tempfile::tempdir().unwrap();
                let project = tmp.path().join("projects/sample");
                fs::create_dir_all(&project).unwrap();
                let log = project.join("session.jsonl");
                let row = |id: &str, cached: Option<u64>, output: u64| {
                    let mut p = serde_json::json!({"traceId":id,"model":"glm-5"});
                    if raw {
                        p["rawUsage"] = serde_json::json!({"prompt_tokens":100,"completion_tokens":output,
                            "total_tokens":100+output, "prompt_cache_hit_tokens":cached});
                    } else {
                        p["usage"] = serde_json::json!({"inputTokens":100,"outputTokens":output,
                            "totalTokens":100+output, "inputTokensDetails":[{"cached_tokens":cached}]});
                    }
                    serde_json::json!({"timestamp":now, "providerData":p})
                };
                let create = || {
                    let mut s = WorkBuddy::new(tmp.path().join("ledger.json"));
                    s.root = Some(tmp.path().to_owned());
                    s
                };
                let mut file = fs::File::create(log).unwrap();
                writeln!(file, "{}", row("a", reverse.then_some(40), 20)).unwrap();
                let mut s = create();
                s.scan(now, &mut |_| {});
                s.save();
                let mut s = create();
                for _ in 0..2 {
                    writeln!(file, "{}", row("a", (!reverse).then_some(40), 20)).unwrap();
                }
                let check = |s: &mut WorkBuddy, total, read, mask| {
                    s.scan(now, &mut |_| {});
                    let day = &s.ledger.days[&day_key(now)]["glm-5"];
                    let tasks = s.tasks();
                    let task = &tasks[0].models[0];
                    assert_eq!(
                        (day.tok.total(), day.tok.cr, day.tok.cache_missing),
                        (total, read, mask)
                    );
                    assert_eq!(task.tok, day.tok);
                    assert_eq!((day.unpriced, task.unpriced), (total, total));
                };
                check(&mut s, 120, 40, 2);
                writeln!(file, "{}", row("b", None, 20)).unwrap();
                writeln!(file, "{}", row("a", None, 25)).unwrap();
                check(&mut s, 245, 40, 3);
                writeln!(file, "{}", row("b", Some(0), 20)).unwrap();
                check(&mut s, 245, 40, 2);
                assert!(!s.scan(now, &mut |_| {}).changed);
            }
        }
    }

    #[test]
    fn retry_an_older_file_after_partial_first_scan() {
        let tmp = tempfile::tempdir().unwrap();
        let now = crate::common::service::now_ms();
        let old = now - 3 * 86400000;
        let row = |ts: i64| {
            format!(
                "{}\n",
                serde_json::json!({
                    "timestamp":ts, "providerData":{"model":"test","usage":{"inputTokens":10,"outputTokens":5}}
                })
            )
        };
        let old_file = tmp.path().join("old.jsonl");
        fs::write(tmp.path().join("today.jsonl"), row(now)).unwrap();
        let mut files = vec![];
        list(tmp.path(), None, &mut files);
        files.push((
            "old".into(),
            FileInfo {
                path: old_file.clone(),
                key: "old".into(),
                size: row(old).len() as u64,
                mtime_ms: 0,
            },
        ));
        let mut s = WorkBuddy::new(tmp.path().join("ledger.json"));
        assert_eq!(s.scan_files(&files, now).failed_files, 1);
        assert!(s.ledger.coverage_start.is_none() && s.ledger.frozen_through.is_none());
        fs::write(old_file, row(old)).unwrap();
        assert_eq!(s.scan_files(&files, now).failed_files, 0);
        assert_eq!(s.ledger.coverage_start, Some(day_key(old)));
        assert_eq!(s.ledger.cumulative().unwrap().0.total(), 30);
    }

    #[test]
    fn revoked_during_read_replays_incomplete_file_without_double_counting() {
        let tmp = tempfile::tempdir().unwrap();
        let now = crate::common::service::now_ms();
        let path = tmp.path().join("a.jsonl");
        let line = serde_json::json!({
            "timestamp": now, "providerData":{"model":"test","usage":{"inputTokens":3,"outputTokens":2}}
        });
        fs::write(&path, format!("{line}\n{line}\n")).unwrap();
        let mut files = vec![];
        list(tmp.path(), None, &mut files);
        let (id, f) = &files[0];
        let mut source = WorkBuddy::new(tmp.path().join("book.json"));
        let mut i = 0;
        assert_eq!(
            source
                .ingest(id, f, now, || {
                    i += 1;
                    i > 1
                })
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::Interrupted
        );
        assert!(source.ledger.files.is_empty());
        assert_eq!(source.ledger.seen.len(), 1);
        assert!(source.ingest(id, f, now, || false).unwrap());
        assert_eq!(source.ledger.seen.len(), 2);
    }

    #[test]
    fn workbuddy_project_backfill_raw_usage_and_unknown_fields() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("projects/encoded");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.jsonl");
        let book = tmp.path().join("ledger.json");
        let now = crate::common::service::now_ms();
        let line = serde_json::json!({"id":"evt","role":"assistant","timestamp":now,"cwd":"C:\\private-root\\sketch",
            "providerData":{"model":"glm-5","rawUsage":{"prompt_tokens":100,"completion_tokens":20,"cache_creation_input_tokens":10,
            "cached_tokens":0,"prompt_cache_hit_tokens":60},"usage":{"inputTokens":100,"outputTokens":20}}});
        fs::write(&file, format!("{line}\n")).unwrap();
        let mut w = WorkBuddy::new(book.clone());
        w.root = Some(tmp.path().to_owned());
        assert!(w.scan(now, &mut |_| {}).changed);
        let tok = w.ledger.cumulative().unwrap().0;
        assert_eq!(
            (tok.total(), tok.inp, tok.cr, tok.cw, tok.cache_missing),
            (120, 30, 60, 10, 0)
        );
        assert_eq!(w.tasks()[0].project, "sketch");
        w.ledger.rebuilt = None;
        w.ledger.tasks.get_mut("a").unwrap().project.clear();
        w.save();
        let mut w = WorkBuddy::new(book.clone());
        w.root = Some(tmp.path().to_owned());
        assert!(w.scan(now, &mut |_| {}).changed);
        assert_eq!(w.tasks()[0].project, "sketch");
        assert_eq!(w.ledger.cumulative().unwrap().0, tok);
        assert!(!w.scan(now, &mut |_| {}).changed);
        let raw = serde_json::json!({"id":"r","timestamp":now,"providerData":{"model":"MiniMax-M2","rawUsage":{"prompt_tokens":20,"completion_tokens":10}}});
        fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .unwrap()
            .write_all(format!("{raw}\n").as_bytes())
            .unwrap();
        assert!(w.scan(now, &mut |_| {}).changed);
        let total = w.ledger.cumulative().unwrap().0;
        assert_eq!((total.total(), total.cache_missing), (150, 3));
        w.save();
        assert!(!fs::read_to_string(&book).unwrap().contains("private-root"));
    }

    #[test]
    fn local_usage_only_with_restart_duplicates_and_partial_lines() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let p = root.join("projects/private-project");
        let sub = p.join("session/subagents");
        fs::create_dir_all(&sub).unwrap();
        let book = root.join("ledger.json");
        let log = p.join("session.jsonl");
        let now = crate::common::service::now_ms();
        let row = |id: &str, model: &str| {
            serde_json::json!({
            "timestamp":now, "title":"private-title","content":"ignored-body",
            "providerData":{"traceId":id,"requestModelId":model,
               "usage":{"inputTokens":120,"outputTokens":30,"totalTokens":150,"inputTokensDetails":[{"cached_tokens":90}],
                  "outputTokensDetails":[{"reasoning_tokens":12}]}}
        }).to_string()
        };
        let first = row("raw-trace", "glm-5");
        fs::write(
            &log,
            format!("{}\n{}\n{}\n{}", first, first, "{}", row("b", "MiniMax-M2")),
        )
        .unwrap();
        fs::write(
            sub.join("agent-1.jsonl"),
            format!("{}\n", row("c", "glm-5")),
        )
        .unwrap();
        fs::write(p.join("other.json"), format!("{}\n", row("d", "ignored"))).unwrap();
        let create = || {
            let mut s = WorkBuddy::new(book.clone());
            s.root = Some(root.to_owned());
            s
        };
        let mut s = create();
        assert!(
            !s.scan_if_allowed(&Consent::upgraded(), now, &mut |_| {})
                .found
        );
        assert!(s.ledger.files.is_empty());
        let grants: Consent = serde_json::from_str(r#"{"workbuddy":true}"#).unwrap();
        assert!(s.scan_if_allowed(&grants, now, &mut |_| {}).changed);
        let tok = s.ledger.cumulative().unwrap().0;
        assert_eq!((tok.total(), tok.cr, tok.rsn), (300, 180, 24));
        assert_eq!(s.tasks().len(), 1);
        assert!(!s.scan(now, &mut |_| {}).changed);
        s.save();
        let body = fs::read_to_string(&book).unwrap();
        for word in [
            "private-title",
            "ignored-body",
            "private-project",
            "raw-trace",
        ] {
            assert!(!body.contains(word));
        }
        let mut s = create();
        fs::OpenOptions::new()
            .append(true)
            .open(log)
            .unwrap()
            .write_all(b"\n")
            .unwrap();
        s.scan(now, &mut |_| {});
        let mut snap = s.snapshot("ready", Some(now), 0, now);
        assert_eq!(snap.cumulative.as_ref().unwrap().tok.total(), 450);
        assert!(snap.days.last().unwrap().cost.is_none());
        assert_eq!(s.tasks()[0].models.len(), 2);
        assert!(!grants.quota("workbuddy"));
        Consent::default().apply(&mut snap);
        assert_eq!(snap.status, "off");
        assert!(snap.days.is_empty() && snap.cumulative.is_none());
    }
}
