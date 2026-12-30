//! Grok Build CLI 专用用量账本。只打开 sessions/<分组>/<会话>/usage.json。
//! 不调用 CLI，不解析工作目录、会话摘要、上下文、聊天记录或认证信息。
//! 格式依据 xai-org/grok-build 的 xai-grok-shell/src/session/usage_file.rs。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::common::days::day_key;
use crate::common::{directory, plain, subdirs};
use crate::common::ledger::{task_rows, DayLedger, Dup, TaskRef, TaskRow};
use crate::common::reader::{open_shared, Throttle};
use crate::common::service::{ScanOutcome, Source};
use crate::common::snapshot::{day_views, Cumulative, PlatformSnapshot};
use crate::common::tok::Tok;
use crate::common::{consent, mtime_ms, store};

const MAX_BYTES: u64 = 16 << 20;
const TICKS_PER_USD: f64 = 10_000_000_000.0;

fn home() -> Option<PathBuf> {
    match std::env::var_os("GROK_HOME").filter(|s| !s.is_empty()) {
        Some(path) => {
            let path = PathBuf::from(path);
            #[cfg(windows)]
            if !matches!(path.components().next(), Some(std::path::Component::Prefix(prefix))
                if matches!(prefix.kind(), std::path::Prefix::Disk(_)))
            {
                return None;
            }
            path.is_absolute().then_some(path)
        }
        None => dirs::home_dir().map(|d| d.join(".grok")),
    }
}

pub fn installed() -> bool {
    home().is_some_and(|root| directory(&root) && directory(&root.join("sessions")))
}

fn id_of(dir: &Path) -> Option<String> {
    let id = dir.file_name()?.to_str()?;
    (!id.is_empty() && id.len() <= 160 && !id.chars().any(char::is_control)).then(|| id.to_owned())
}

// 顶层 session 仅用来识别缺失与明确归零，不叠加累计量。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UsageFile {
    session_id: Option<String>,
    session: Option<Totals>,
    turns: Vec<RawTurn>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Totals {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    total_tokens: Option<u64>,
    #[serde(default)]
    usage_is_incomplete: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTurn {
    turn_number: u32,
    ended_at: String,
    primary_model_id: Option<String>,
    #[serde(default)]
    model_usage: BTreeMap<String, Counts>,
    #[serde(flatten)]
    counts: Counts,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Counts {
    input_tokens: u64,
    output_tokens: u64,
    cached_read_tokens: Option<u64>,
    cache_creation_tokens: Option<u64>,
    reasoning_tokens: u64,
    cost_usd_ticks: Option<i64>,
    cost_is_partial: bool,
    usage_is_incomplete: bool,
}

impl Counts {
    fn row(&self, model: &str) -> Option<Row> {
        let cr = self.cached_read_tokens.unwrap_or(0);
        let cw = self.cache_creation_tokens.unwrap_or(0);
        let inp = self.input_tokens.checked_sub(cr)?.checked_sub(cw)?;
        let out = self.output_tokens;
        if self.input_tokens.checked_add(out)? > 1_000_000_000_000 || self.reasoning_tokens > out {
            return None;
        }
        let tok = Tok {
            inp,
            cr,
            cw,
            out,
            rsn: self.reasoning_tokens,
            cache_missing: crate::common::tok::cache_mask(self.cached_read_tokens, self.cache_creation_tokens),
        };
        let model = model.trim();
        let model = if model.is_empty() || model.len() > 120 || model.chars().any(char::is_control)
        {
            "unknown"
        } else {
            model
        };
        let ticks = self
            .cost_usd_ticks
            .filter(|t| *t > 0 && !self.cost_is_partial && !self.usage_is_incomplete);
        Some(Row {
            model: model.into(),
            tok,
            ticks,
        })
    }
}

#[derive(Serialize, Deserialize, Hash, Eq, PartialEq)]
struct Row {
    model: String,
    tok: Tok,
    ticks: Option<i64>,
}

#[derive(Serialize, Deserialize, Hash, Eq, PartialEq)]
struct Turn {
    number: u32,
    ended_ns: i64,
    rows: Vec<Row>,
    incomplete: bool,
}

fn parse(bytes: &[u8], id: &str) -> Option<Vec<Turn>> {
    let data: UsageFile = serde_json::from_slice(bytes).ok()?;
    let incomplete = data.session.as_ref().is_some_and(|s| s.usage_is_incomplete);
    let reset = data.turns.is_empty()
        && data.session_id.as_deref() == Some(id)
        && !incomplete
        && data.session.as_ref().is_some_and(|s| {
            s.input_tokens == Some(0) && s.output_tokens == Some(0) && s.total_tokens == Some(0)
        });
    let mut numbers = HashSet::new();
    let mut turns = Vec::new();
    for t in data.turns {
        if !numbers.insert(t.turn_number) {
            return None;
        }
        let ended = chrono::DateTime::parse_from_rfc3339(&t.ended_at).ok()?;
        let ended_ns = ended.timestamp_nanos_opt().filter(|n| *n > 0)?;
        let total = t
            .counts
            .row(t.primary_model_id.as_deref().unwrap_or("unknown"))?;
        let mut rows = Vec::new();
        let mut sum = Tok::default();
        for (model, counts) in &t.model_usage {
            let mut row = counts.row(model)?;
            if row.tok.total() == 0 {
                continue;
            }
            if t.counts.usage_is_incomplete || t.counts.cost_is_partial {
                row.ticks = None;
            }
            sum.add(&row.tok);
            rows.push(row);
        }
        // 按模型拆分只在能和轮次总量核对时使用，不叠加两层。
        if (Tok { cache_missing: total.tok.cache_missing, ..sum }) != total.tok && total.tok.total() != 0 {
            rows = vec![total];
        } else if rows.len() == 1 && rows[0].ticks.is_none() {
            rows[0].ticks = total.ticks;
        }
        if !rows.is_empty() {
            turns.push(Turn {
                number: t.turn_number,
                ended_ns,
                rows,
                incomplete: incomplete
                    || t.counts.usage_is_incomplete
                    || t.model_usage.values().any(|m| m.usage_is_incomplete),
            });
        }
    }
    (reset || !turns.is_empty()).then_some(turns)
}

// 源文件会整份替换，一轮也可能分多次写入。保存每个会话最近一次完整的元数据，
// 文件变化时替换整份，避免累计值二次入账，源文件被清理时仍保留历史。
#[derive(Serialize, Deserialize)]
struct Session {
    size: u64,
    modified: i64,
    children: Vec<String>,
    turns: Vec<Turn>,
}

#[derive(Default, Serialize, Deserialize)]
struct Book {
    sessions: BTreeMap<String, Session>,
}

impl Book {
    fn aggregate(&self) -> DayLedger {
        let mut ledger = DayLedger::new();
        let children: HashSet<_> = self
            .sessions
            .values()
            .filter(|s| !s.turns.is_empty())
            .flat_map(|s| s.children.iter())
            .collect();
        // 按完整前缀分配节点，只有从第一轮起逐项相同的历史才去重。
        // 父会话可能比 fork 的 ID 排得更后，优先处理较短的原始前缀。
        let mut ordered: Vec<_> = self.sessions.iter().collect();
        ordered.sort_by_key(|(_, session)| session.turns.len());
        let mut prefixes = HashMap::new();
        for (id, session) in ordered {
            if children.contains(id) {
                continue;
            }
            let mut parent = 0;
            for turn in &session.turns {
                let next = prefixes.len() + 1;
                parent = *prefixes.entry((parent, turn)).or_insert(next);
                if parent != next {
                    continue;
                }
                let ms = turn.ended_ns / 1_000_000;
                for row in &turn.rows {
                    ledger.add(
                        None,
                        ms,
                        &row.model,
                        row.tok,
                        Dup::First,
                        Some(TaskRef { id, project: "" }),
                        |_| row.ticks.map(|t| t as f64 / TICKS_PER_USD),
                    );
                }
            }
        }
        ledger.coverage_start = ledger.days.keys().min().cloned();
        ledger
    }
}

pub struct GrokSource {
    home: Option<PathBuf>,
    path: PathBuf,
    book: Book,
    ledger: DayLedger,
    throttle: Throttle,
}

impl GrokSource {
    pub fn new(path: PathBuf) -> Self {
        Self::at(home(), path)
    }

    fn at(home: Option<PathBuf>, path: PathBuf) -> Self {
        let book: Book = store::load_json(&path, |_| true).unwrap_or_default();
        let ledger = book.aggregate();
        Self {
            home,
            path,
            book,
            ledger,
            throttle: Throttle::new(20.0),
        }
    }

    fn ingest(&mut self, dir: &Path, id: String, md: fs::Metadata) -> io::Result<bool> {
        let size = md.len();
        let modified = mtime_ms(&md);
        let mut children: Vec<_> = subdirs(&dir.join("subagents"))
            .filter_map(|d| id_of(&d))
            .collect();
        children.sort();
        if let Some(prev) = self.book.sessions.get_mut(&id) {
            if prev.size == size && prev.modified == modified {
                if children == prev.children {
                    return Ok(false);
                }
                prev.children = children;
                return Ok(true);
            }
        }
        let invalid = || io::Error::from(io::ErrorKind::InvalidData);
        if size == 0 || size > MAX_BYTES {
            return Err(invalid());
        }
        let path = dir.join("usage.json");
        let mut bytes = Vec::new();
        open_shared(&path)?.take(size + 1).read_to_end(&mut bytes)?;
        self.throttle.on_read(bytes.len());
        if bytes.len() as u64 != size {
            return Err(invalid());
        }
        let turns = parse(&bytes, &id).ok_or_else(invalid)?;
        self.book.sessions.insert(
            id,
            Session {
                size,
                modified,
                children,
                turns,
            },
        );
        Ok(true)
    }
}

impl Source for GrokSource {
    fn id(&self) -> &'static str {
        "grok"
    }

    fn scan(&mut self, _now: i64, _emit: &mut dyn FnMut(PlatformSnapshot)) -> ScanOutcome {
        let mut changed = false;
        let mut failed_files = 0;
        let mut found = false;
        if let Some(home) = self.home.clone().filter(|h| directory(h)) {
            'groups: for group in subdirs(&home.join("sessions")) {
                for dir in subdirs(&group) {
                    if consent::revoked("grok") {
                        break 'groups;
                    }
                    let Some(id) = id_of(&dir) else { continue };
                    let Some(md) = plain(&dir.join("usage.json")).filter(|m| m.is_file()) else {
                        continue;
                    };
                    found = true;
                    match self.ingest(&dir, id, md) {
                        Ok(dirty) => changed |= dirty,
                        Err(_) => failed_files += 1,
                    }
                }
            }
        }
        if changed {
            self.ledger = self.book.aggregate();
        }
        ScanOutcome {
            found,
            changed,
            failed_files,
            more: false,
        }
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
            platform: "grok",
            status: if status == "ready"
                && self
                    .book
                    .sessions
                    .values()
                    .any(|s| s.turns.iter().any(|t| t.incomplete))
            {
                "partial".into()
            } else {
                status.into()
            },
            home_label: if std::env::var_os("GROK_HOME").is_some() {
                "$GROK_HOME/sessions"
            } else {
                "~/.grok/sessions"
            }
            .into(),
            progress: None,
            scanned_at_ms,
            failed_files,
            quota_state: "unsupported",
            quota_observed_ms: None,
            limits: Vec::new(),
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
                threads: 0,
            }),
            price_checked_at: String::new(),
        }
    }

    fn save(&mut self) {
        let _ = store::save_json(&self.path, &self.book);
    }

    fn tasks(&self) -> Vec<TaskRow> {
        task_rows("grok", &self.ledger.tasks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn turn(n: u32, input: u64) -> Value {
        json!({"turnNumber":n,"endedAt":format!("2026-11-20T12:30:{n:02}.450Z"),
            "primaryModelId":"grok-build","inputTokens":input,"outputTokens":10,"reasoningTokens":5,
            "cachedReadTokens":20,"cacheCreationTokens":5,"costUsdTicks":1250000000_i64})
    }

    fn put(dir: &Path, turns: &[Value]) {
        fs::create_dir_all(dir).unwrap();
        fs::write(
            dir.join("usage.json"),
            json!({"session":{"inputTokens":99999},
            "turns":turns,"unexpected":"synthetic text"})
            .to_string(),
        )
        .unwrap();
    }

    #[test]
    fn model_breakdown_and_unknown_cost_never_double_count() {
        let mut t = turn(1, 100);
        t["modelUsage"] = json!({
            "grok-a":{"inputTokens":75,"cachedReadTokens":20,"cacheCreationTokens":5,"costUsdTicks":100},
            "grok-b":{"inputTokens":25,"outputTokens":10,"reasoningTokens":5,"costUsdTicks":0}
        });
        let parse_turn = |v: &Value| {
            parse(&serde_json::to_vec(&json!({"turns":[v]})).unwrap(), "demo")
                .unwrap()
                .pop()
                .unwrap()
        };
        let rows = parse_turn(&t).rows;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows.iter().map(|r| r.tok.total()).sum::<u64>(), 110);
        assert_eq!(rows[0].tok.inp, 50);
        assert_eq!(rows[1].ticks, None);
        t["modelUsage"]["grok-a"]["inputTokens"] = json!(80);
        assert_eq!(parse_turn(&t).rows.len(), 1);
        t["costIsPartial"] = json!(true);
        assert_eq!(parse_turn(&t).rows[0].ticks, None);
        assert!(parse(br#"{"session":{"inputTokens":50}}"#, "demo").is_none());
        assert!(parse(
            br#"{"turns":[{"turnNumber":1,"endedAt":"invalid","inputTokens":30}]}"#,
            "demo"
        )
        .is_none());
    }

    #[test]
    fn only_reads_usage_after_consent_and_replaces_rewritten_turns() {
        use crate::common::consent::Consent;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("synthetic");
        let path = temp.path().join("book.json");
        let dir = root.join("sessions/group/session-a");
        put(&dir, &[turn(1, 100)]);
        fs::write(dir.join("signals.json"), "not usage").unwrap();
        put(&dir.join("nested"), &[turn(4, 333)]);
        put(&root.join("sessions/wrong-depth"), &[turn(4, 333)]);
        let mut s = GrokSource::at(Some(root.clone()), path.clone());
        let now = crate::common::service::now_ms();
        let run = |s: &mut GrokSource, c: &Consent| s.scan_if_allowed(c, now, &mut |_| {});
        assert!(!run(&mut s, &Consent::welcome_defaults()).found);
        assert_eq!(s.throttle.bytes, 0);
        let grants: Consent = serde_json::from_value(json!({"grok":true})).unwrap();
        assert!(!grants.quota("grok"));
        assert!(run(&mut s, &grants).changed);
        let total = |s: &GrokSource| s.ledger.cumulative().unwrap().0.total();
        assert_eq!(total(&s), 110);
        assert_eq!(
            s.throttle.bytes,
            fs::metadata(dir.join("usage.json")).unwrap().len()
        );
        assert_eq!(s.tasks()[0].models[0].cost, 0.125);
        let bytes = s.throttle.bytes;
        assert!(!run(&mut s, &grants).changed);
        assert_eq!(s.throttle.bytes, bytes);
        fs::write(dir.join("usage.json"), "{").unwrap();
        assert_eq!(run(&mut s, &grants).failed_files, 1);
        assert_eq!(total(&s), 110);
        put(&dir, &[turn(1, 200), turn(2, 50)]);
        assert!(run(&mut s, &grants).changed);
        assert_eq!(total(&s), 270);
        s.save();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(
            !saved.contains("synthetic")
                && !saved.contains("unexpected")
                && !saved.contains("group")
        );
        let mut restored = GrokSource::at(Some(root), path);
        assert_eq!(total(&restored), 270);
        assert!(!run(&mut restored, &grants).changed);
        assert_eq!(restored.throttle.bytes, 0);
        assert!(!restored.poll_quota(now, true));
    }

    #[test]
    fn copied_prefix_and_billed_subagent_are_not_added_twice() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("home");
        let a = root.join("sessions/g1/z-parent");
        put(&a, &[turn(1, 100)]);
        put(
            &root.join("sessions/g1/a-fork"),
            &[turn(1, 100), turn(2, 150)],
        );
        put(&root.join("sessions/g2/child"), &[turn(3, 200)]);
        fs::create_dir_all(a.join("subagents/child")).unwrap();
        let mut s = GrokSource::at(Some(root), temp.path().join("book.json"));
        assert!(s.scan(0, &mut |_| {}).changed);
        assert_eq!(s.ledger.cumulative().unwrap().0.total(), 270);
        assert_eq!(s.tasks().len(), 2);
        assert_eq!(s.ledger.tasks["z-parent"].total(), 110);
        assert_eq!(s.ledger.tasks["a-fork"].total(), 160);
    }

    #[test]
    fn distinguishes_incomplete_metadata_and_confirmed_reset() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("home");
        let dir = root.join("sessions/group/demo");
        let mut partial = turn(1, 80);
        partial["usageIsIncomplete"] = json!(true);
        put(&dir, &[partial]);
        let mut s = GrokSource::at(Some(root), temp.path().join("book.json"));
        assert!(s.scan(0, &mut |_| {}).changed);
        assert_eq!(s.snapshot("ready", None, 0, 0).status, "partial");
        assert_eq!(s.tasks()[0].models[0].unpriced, 90);
        fs::write(dir.join("usage.json"), r#"{"turns":[]}"#).unwrap();
        assert_eq!(s.scan(0, &mut |_| {}).failed_files, 1);
        assert_eq!(s.tasks().len(), 1);
        fs::write(dir.join("usage.json"), r#"{"sessionId":"demo","turns":[],"session":{"inputTokens":0,"outputTokens":0,"totalTokens":0}}"#).unwrap();
        assert!(s.scan(0, &mut |_| {}).changed);
        assert!(s.tasks().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn ignores_linked_groups_and_usage_files() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("home");
        let dir = root.join("sessions/group/session");
        let other = temp.path().join("other/session");
        fs::create_dir_all(&dir).unwrap();
        put(&other, &[turn(1, 70)]);
        symlink(other.parent().unwrap(), root.join("sessions/link")).unwrap();
        symlink(other.join("usage.json"), dir.join("usage.json")).unwrap();
        let mut s = GrokSource::at(Some(root), temp.path().join("book.json"));
        assert!(!s.scan(0, &mut |_| {}).found);
        assert_eq!(s.throttle.bytes, 0);
    }
}
