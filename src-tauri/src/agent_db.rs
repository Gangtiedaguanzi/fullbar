//! ZCode / MiniMax Code 的本机用量投影。只选择计数、时间、模型和任务元数据。
//! 不查聊天表、raw、record_json、标题或账户。订阅查询由 plans 独立管理。
use crate::common::{
    consent,
    days::day_key,
    directory,
    ledger::{task_rows, DayLedger, Dup, TaskRef, TaskRow},
    plain, project_leaf,
    service::{ScanOutcome, Source},
    snapshot::{day_views, Cumulative, PlatformSnapshot},
    store,
    tok::{cache_mask, Tok},
};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    ZCode,
    MiniMax,
}

impl Kind {
    fn id(self) -> &'static str {
        match self {
            Self::ZCode => "zcode",
            Self::MiniMax => "minimax",
        }
    }
    fn path(self) -> &'static str {
        match self {
            Self::ZCode => ".zcode/cli/db/db.sqlite",
            Self::MiniMax => ".minimax/v2/sqlite/runtime-state.sqlite",
        }
    }
    fn database(self, home: &Path) -> Option<PathBuf> {
        let mut p = home.to_owned();
        let mut parts = self.path().split('/').peekable();
        while let Some(part) = parts.next() {
            p.push(part);
            if parts.peek().is_some() && !directory(&p) {
                return None;
            }
        }
        plain(&p).filter(|m| m.is_file()).map(|_| p)
    }
    pub fn installed(self) -> bool {
        dirs::home_dir().and_then(|p| self.database(&p)).is_some()
    }
    fn table(self) -> &'static str {
        match self {
            Self::ZCode => "model_usage",
            Self::MiniMax => "local_runtime_token_usage",
        }
    }
    fn query(self, conn: &Connection) -> String {
        // 旧版缺会话目录或父任务列时，仍然读取用量。表名与列名都来自常量。
        let has = |table: &str, col: &str| conn.column_exists(None, table, col).unwrap_or(false);
        let optional = |col: &str| {
            if has(self.table(), col) {
                format!("u.{col}")
            } else {
                "NULL".into()
            }
        };
        let (model, time, read, write, running, join, project, session) = match self {
            Self::ZCode => (
                "model_id",
                "started_at",
                "cache_read_input_tokens",
                "cache_creation_input_tokens",
                "u.status='running'",
                "LEFT JOIN session s ON s.id=u.session_id",
                "s.directory",
                "session",
            ),
            Self::MiniMax => (
                "model",
                "ts",
                "cache_read_tokens",
                "cache_write_tokens",
                "0",
                "LEFT JOIN local_runtime_sessions s ON s.session_id=u.session_id",
                "s.workspace_dir",
                "local_runtime_sessions",
            ),
        };
        let fields = format!(
            "{},u.{time},u.input_tokens,u.output_tokens,{},{},{},{running}",
            optional(model),
            optional("reasoning_tokens"),
            optional(read),
            optional(write)
        );
        let project_present = has(session, project.trim_start_matches("s."));
        let parent = if self == Self::ZCode {
            "parent_id"
        } else {
            "parent_session_id"
        };
        let parent_expr = if project_present && has(session, parent) {
            format!("s.{parent}")
        } else {
            "NULL".into()
        };
        let project_expr = if !project_present {
            "NULL"
        } else if self == Self::MiniMax && has(session, "project_workspace_dir") {
            "coalesce(nullif(s.project_workspace_dir,''),s.workspace_dir)"
        } else {
            project
        };
        let join = if project_present { join } else { "" };
        format!("SELECT u.rowid,CAST(u.id AS TEXT),u.session_id,{fields},{project_expr},{parent_expr} FROM {} u {join}",self.table())
    }
}

// 分批读取。游标和未完成的行号跟用量一起原子保存；不能把还在运行的请求跳过去。
#[derive(Serialize, Deserialize)]
struct Book {
    usage: DayLedger,
    cursor: i64,
    anchor: u64,
    pending: BTreeSet<i64>,
    ids: BTreeSet<u64>,
}
impl Default for Book {
    fn default() -> Self {
        Self {
            usage: DayLedger::new(),
            cursor: 0,
            anchor: 0,
            pending: BTreeSet::new(),
            ids: BTreeSet::new(),
        }
    }
}

pub struct AgentDb {
    kind: Kind,
    home: Option<PathBuf>,
    path: PathBuf,
    book: Book,
}

fn fingerprint(value: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

fn open_db(path: &Path) -> rusqlite::Result<Connection> {
    let sidecar = |suffix: &str| {
        let mut p = path.as_os_str().to_owned();
        p.push(suffix);
        let p = PathBuf::from(p);
        match std::fs::symlink_metadata(&p) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Ok(_) if plain(&p).is_some_and(|m| m.is_file()) => Ok(true),
            _ => Err(rusqlite::Error::InvalidQuery),
        }
    };
    let (wal, shm) = (sidecar("-wal")?, sidecar("-shm")?);
    if wal != shm || sidecar("-journal")? {
        return Err(rusqlite::Error::InvalidQuery);
    }
    let mut url = tauri::Url::from_file_path(path).map_err(|_| rusqlite::Error::InvalidQuery)?;
    // 未使用 WAL 时阻止 SQLite 创建任何旁文件。有活动 WAL 时必须读入已提交的 WAL 页。
    url.set_query(Some(if wal {
        "mode=ro"
    } else {
        "mode=ro&immutable=1"
    }));
    let conn = Connection::open_with_flags(
        url.as_str(),
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(Duration::from_millis(60))?;
    conn.execute_batch(
        "PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; PRAGMA temp_store=MEMORY",
    )?;
    Ok(conn)
}

struct Entry {
    index: i64,
    identity: u64,
    session: String,
    model: String,
    ts: i64,
    tok: Tok,
    parent: Option<String>,
    project: String,
}

fn safe_label(s: &str) -> bool {
    !s.is_empty() && s.len() <= 200 && !s.chars().any(char::is_control)
}

// 运行中的原行还会原地更新。此时计数可能为空，缓存也可能先于总输入写入。
fn decode(kind: Kind, r: &rusqlite::Row<'_>) -> rusqlite::Result<Option<Entry>> {
    if r.get::<_, Option<bool>>(10)?.unwrap_or(false) {
        return Ok(None);
    }
    let index = r.get(0)?;
    let key: String = r.get(1)?;
    let session: String = r.get(2)?;
    let model = r
        .get::<_, Option<String>>(3)?
        .filter(|s| safe_label(s))
        .unwrap_or_default();
    let ts: i64 = r.get(4)?;
    let count = |i: usize| -> rusqlite::Result<Option<u64>> {
        r.get::<_, Option<i64>>(i)?
            .map(|v| u64::try_from(v).map_err(|_| rusqlite::Error::InvalidQuery))
            .transpose()
    };
    let input = count(5)?.ok_or(rusqlite::Error::InvalidQuery)?;
    let output = count(6)?.ok_or(rusqlite::Error::InvalidQuery)?;
    let rsn = count(7)?.unwrap_or(0);
    let read = count(8)?;
    let write = count(9)?;
    let cr = read.unwrap_or(0);
    let cw = write.unwrap_or(0);
    if !safe_label(&session)
        || !safe_label(&key)
        || [input, output, rsn, cr, cw]
            .iter()
            .any(|&v| v > 1_000_000_000_000)
    {
        return Err(rusqlite::Error::InvalidQuery);
    }
    // ZCode 的输入已含读写。MiniMax Code 的输入、输出均不含另外两类缓存和推理。
    let (inp, out) = match kind {
        Kind::ZCode => (
            input
                .checked_sub(cr + cw)
                .ok_or(rusqlite::Error::InvalidQuery)?,
            output,
        ),
        Kind::MiniMax => (input, output + rsn),
    };
    let project = project_leaf(r.get::<_, Option<String>>(11)?.as_deref().unwrap_or("")).to_owned();
    let parent = r
        .get::<_, Option<String>>(12)?
        .filter(|p| p != &session && safe_label(p));
    let identity = if kind == Kind::ZCode {
        fingerprint(&key)
    } else {
        fingerprint((&key, &session, ts))
    };
    Ok(Some(Entry {
        index,
        identity,
        session,
        model,
        ts,
        tok: Tok {
            inp,
            out,
            rsn: rsn.min(out),
            cr,
            cw,
            cache_missing: cache_mask(read, write),
        },
        parent,
        project,
    }))
}

impl AgentDb {
    pub fn new(kind: Kind, path: PathBuf) -> Self {
        let book = store::load_json(&path, |b: &Book| {
            b.usage.version == crate::common::ledger::DAY_LEDGER_VERSION
        })
        .unwrap_or_default();
        Self {
            kind,
            home: dirs::home_dir(),
            path,
            book,
        }
    }
    fn batch(&mut self, path: &Path, now: i64) -> rusqlite::Result<(bool, bool, usize)> {
        const BATCH: usize = 2048;
        let mut db = open_db(path)?;
        let tx = db.transaction()?;
        let b = &mut self.book;
        let table = self.kind.table();
        let same = b.cursor == 0
            || tx
                .query_row(
                    &format!("SELECT cast(id AS TEXT),session_id FROM {table} WHERE rowid=?"),
                    [b.cursor],
                    |r| {
                        Ok(fingerprint((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                        )))
                    },
                )
                .optional()?
                == Some(b.anchor);
        let cursor = if same { b.cursor } else { 0 };
        let q = self.kind.query(&tx);
        let mut entries = Vec::new();
        let mut missing = vec![];
        let mut running = vec![];
        let mut bad = 0;
        if same && !b.pending.is_empty() {
            let mut query = tx.prepare(&format!("{q} WHERE u.rowid=?"))?;
            for &idx in &b.pending {
                if consent::revoked(self.kind.id()) {
                    return Ok((false, false, 0));
                }
                match query.query_row([idx], |r| decode(self.kind, r)).optional() {
                    Ok(Some(Some(e))) => entries.push(e),
                    Ok(None) => missing.push(idx),
                    Ok(Some(None)) => (),
                    Err(rusqlite::Error::InvalidQuery) => {
                        bad += 1;
                        missing.push(idx);
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        let mut count = 0;
        let mut last = None;
        {
            let mut query = tx.prepare(&format!(
                "{q} WHERE u.rowid>? ORDER BY u.rowid LIMIT {BATCH}"
            ))?;
            let mut rows = query.query([cursor])?;
            while let Some(r) = rows.next()? {
                if consent::revoked(self.kind.id()) {
                    return Ok((false, false, 0));
                }
                count += 1;
                last = Some((
                    r.get::<_, i64>(0)?,
                    fingerprint((r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
                ));
                match decode(self.kind, r) {
                    Ok(Some(e)) => entries.push(e),
                    Ok(None) => running.push(r.get::<_, i64>(0)?),
                    Err(_) => bad += 1,
                }
            }
        }
        tx.commit()?;
        drop(db);
        if consent::revoked(self.kind.id()) {
            return Ok((false, false, 0));
        }
        let changed = !same || count > 0 || !entries.is_empty() || !missing.is_empty();
        if !same {
            b.pending.clear();
            b.cursor = 0;
            b.anchor = 0;
        }
        b.pending.extend(running);
        for idx in missing {
            b.pending.remove(&idx);
        }
        if let Some((idx, key)) = last {
            b.cursor = idx;
            b.anchor = key;
        }
        let l = &mut b.usage;
        for e in entries {
            b.pending.remove(&e.index);
            if e.ts < 1_577_836_800_000 || e.ts > now + 300_000 {
                bad += 1;
                continue;
            }
            if e.tok.total() == 0 || !b.ids.insert(e.identity) {
                continue;
            }
            if let Some(parent) = e.parent {
                l.task_parent.insert(e.session.clone(), parent);
            }
            let day = day_key(e.ts);
            if l.coverage_start.as_ref().is_none_or(|d| d > &day) {
                l.coverage_start = Some(day);
            }
            let id = l.task_root(&e.session);
            l.add(
                None,
                e.ts,
                &e.model,
                e.tok,
                Dup::First,
                Some(TaskRef {
                    id: &id,
                    project: &e.project,
                }),
                |_| None,
            );
        }
        if changed {
            l.merge_child_tasks();
        }
        Ok((changed, count == BATCH, bad))
    }
}

impl Source for AgentDb {
    fn id(&self) -> &'static str {
        self.kind.id()
    }
    fn scan(&mut self, now: i64, _: &mut dyn FnMut(PlatformSnapshot)) -> ScanOutcome {
        let path = self.home.as_deref().and_then(|h| self.kind.database(h));
        let (changed, more, failed_files) = path
            .as_ref()
            .map(|p| self.batch(p, now).unwrap_or((false, false, 1)))
            .unwrap_or_default();
        ScanOutcome {
            found: path.is_some() || !self.book.usage.days.is_empty(),
            changed,
            more,
            failed_files,
        }
    }
    fn save(&mut self) {
        let _ = store::save_json(&self.path, &self.book);
    }
    fn tasks(&self) -> Vec<TaskRow> {
        task_rows(self.id(), &self.book.usage.tasks)
    }
    fn snapshot(
        &self,
        status: &str,
        scanned_at_ms: Option<i64>,
        failed_files: usize,
        now: i64,
    ) -> PlatformSnapshot {
        let l = &self.book.usage;
        PlatformSnapshot {
            platform: self.id(),
            status: if failed_files > 0 { "partial" } else { status }.into(),
            home_label: format!("~/{}", self.kind.path()),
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
    use crate::common::{consent::Consent, service::now_ms};
    use std::fs;

    fn dataset(kind: Kind, wal: bool) -> (tempfile::TempDir, Connection, AgentDb, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join(kind.path());
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        let writer = Connection::open(&p).unwrap();
        if wal {
            writer.execute_batch("PRAGMA journal_mode=WAL").unwrap();
        }
        let mut source = AgentDb::new(kind, tmp.path().join("qa.json"));
        source.home = Some(tmp.path().to_owned());
        (tmp, writer, source, p)
    }
    #[test]
    fn running_rows_wait_for_valid_counts_across_restart() {
        let (tmp, w, mut a, _) = dataset(Kind::ZCode, true);
        let t = now_ms();
        w.execute_batch(&format!("CREATE TABLE model_usage(id TEXT PRIMARY KEY, session_id TEXT, model_id TEXT, started_at INTEGER,
            input_tokens INTEGER, output_tokens INTEGER, cache_read_input_tokens INTEGER, status TEXT);
            INSERT INTO model_usage VALUES('a','s','glm-5',{t},NULL,NULL,NULL,'running'),
                ('b','s','glm-5',{t},0,0,40,'running'),('c','s','glm-5',{t},0,0,0,'running');")).unwrap();
        a.scan(t, &mut |_| {});
        assert_eq!(a.book.pending.len(), 3);
        a.save();
        let load = |name: &str| {
            let mut s = AgentDb::new(Kind::ZCode, tmp.path().join(name));
            s.home = Some(tmp.path().to_owned());
            s
        };
        let mut re = load("qa.json");
        assert!(!re.scan(t, &mut |_| {}).changed);
        assert!(re.tasks().is_empty());
        w.execute_batch(
            "UPDATE model_usage SET input_tokens=100,output_tokens=20,
            cache_read_input_tokens=40,status='completed'",
        )
        .unwrap();
        assert!(re.scan(t, &mut |_| {}).changed);
        assert!(re.book.pending.is_empty());
        re.save();
        for mut s in [load("qa.json"), load("clean.json")] {
            s.scan(t, &mut |_| {});
            let tok = s.book.usage.cumulative().unwrap().0;
            assert_eq!((tok.total(), tok.cr), (360, 120));
            assert_eq!(s.tasks()[0].models[0].tok, tok);
            assert!(!s.scan(t, &mut |_| {}).changed);
        }
    }

    #[test]
    fn zcode_total_input_pending_parent_restart_and_read_only() {
        let (_tmp, w, mut a, path) = dataset(Kind::ZCode, true);
        let t = now_ms();
        w.execute_batch(&format!("CREATE TABLE session(id TEXT PRIMARY KEY,parent_id TEXT,directory TEXT,title TEXT);
        INSERT INTO session VALUES('child','parent','C:\\private-root\\blueprint','private-title');
        CREATE TABLE model_usage(id TEXT PRIMARY KEY,session_id TEXT,model_id TEXT,started_at INTEGER,input_tokens INTEGER,output_tokens INTEGER,reasoning_tokens INTEGER,cache_read_input_tokens INTEGER, cache_creation_input_tokens INTEGER,status TEXT);
        INSERT INTO model_usage VALUES('row1','child','glm-5',{t},150,30,10,80,15,'running');
        INSERT INTO model_usage VALUES('row2','child','glm-5',{t},150,30,10,80,15,'completed');")).unwrap();
        assert!(open_db(&path)
            .unwrap()
            .execute("DELETE FROM model_usage", [])
            .is_err());
        assert!(
            !a.scan_if_allowed(&Consent::upgraded(), t, &mut |_| {})
                .found
        );
        assert!(a.scan(t, &mut |_| {}).changed);
        assert!(!a.scan(t, &mut |_| {}).changed);
        let tok = a.book.usage.cumulative().unwrap().0;
        assert_eq!(
            (tok.inp, tok.cr, tok.cw, tok.total(), tok.cache_missing),
            (55, 80, 15, 180, 0)
        );
        a.save();
        let s = fs::read_to_string(&a.path).unwrap();
        assert!(!s.contains("private-root") && !s.contains("private-title"));
        let mut re = AgentDb::new(Kind::ZCode, a.path);
        re.home = a.home;
        w.execute("UPDATE model_usage SET status='completed'", [])
            .unwrap();
        assert!(re.scan(t, &mut |_| {}).changed);
        assert_eq!(re.book.usage.cumulative().unwrap().0.total(), 360);
        assert_eq!(re.tasks()[0].id, "parent");
        assert_eq!(re.tasks()[0].project, "blueprint");
        assert!(!re.scan(t, &mut |_| {}).changed);
        w.execute_batch("DELETE FROM model_usage WHERE id='row2'")
            .unwrap();
        re.scan(t, &mut |_| {});
        assert_eq!(re.book.usage.cumulative().unwrap().0.total(), 360);
    }
    #[test]
    fn minimax_fresh_input_project_and_partial_data() {
        let (_tmp, w, mut a, path) = dataset(Kind::MiniMax, false);
        let t = now_ms();
        w.execute_batch(&format!("CREATE TABLE local_runtime_sessions(session_id TEXT PRIMARY KEY, workspace_dir TEXT,project_workspace_dir TEXT,record_json TEXT);
        INSERT INTO local_runtime_sessions VALUES('m','/private-root/sub','/private-root/sketch','private-raw');
        CREATE TABLE local_runtime_token_usage(id INTEGER PRIMARY KEY,session_id TEXT,model TEXT,ts INTEGER,input_tokens INTEGER,output_tokens INTEGER,reasoning_tokens INTEGER,cache_read_tokens INTEGER,cache_write_tokens INTEGER,raw TEXT);
        INSERT INTO local_runtime_token_usage VALUES(1,'m','MiniMax-M2',{t},50,30,10,80,15,'private-raw');")).unwrap();
        let original = fs::read(&path).unwrap();
        assert!(a.scan(t, &mut |_| {}).changed);
        assert_eq!(a.book.usage.cumulative().unwrap().0.total(), 185);
        assert_eq!(a.tasks()[0].project, "sketch");
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        w.execute_batch(&format!(
            "INSERT INTO local_runtime_token_usage VALUES(2,'m',NULL,{t},50,30,10,NULL,0,'');
          INSERT INTO local_runtime_token_usage VALUES(3,'m',NULL,{t},-3,30,10,4,0,'');"
        ))
        .unwrap();
        assert_eq!(a.scan(t, &mut |_| {}).failed_files, 1);
        let tok = a.book.usage.cumulative().unwrap().0;
        assert_eq!((tok.total(), tok.cache_missing), (275, 1));
        a.save();
        assert!(!fs::read_to_string(&a.path).unwrap().contains("private-"));
        w.execute_batch("DROP TABLE local_runtime_token_usage")
            .unwrap();
        assert_eq!(a.scan(t, &mut |_| {}).failed_files, 1);
        assert_eq!(a.book.usage.cumulative().unwrap().0.total(), 275);
    }
    #[test]
    fn missing_cache_column_is_not_reported_as_zero_and_batch_is_resumable() {
        let (_tmp, w, mut a, _) = dataset(Kind::MiniMax, false);
        let t = now_ms();
        w.execute_batch(&format!("CREATE TABLE local_runtime_token_usage(id INTEGER PRIMARY KEY, session_id TEXT, ts INTEGER, input_tokens INTEGER, output_tokens INTEGER);
            WITH RECURSIVE seq(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM seq WHERE i<2051)
            INSERT INTO local_runtime_token_usage SELECT i,'session',{t},8,2 FROM seq;")).unwrap();
        assert!(a.scan(t, &mut |_| {}).more);
        a.save();
        let mut re = AgentDb::new(Kind::MiniMax, a.path);
        re.home = a.home;
        assert!(!re.scan(t, &mut |_| {}).more);
        let tok = re.book.usage.cumulative().unwrap().0;
        assert_eq!((tok.total(), tok.cache_missing), (20510, 3));
        assert!(!re.scan(t, &mut |_| {}).changed);
    }
    #[test]
    fn without_optional_session_table_and_replaced_db() {
        let (_tmp, w, mut a, _) = dataset(Kind::MiniMax, false);
        let t = now_ms();
        w.execute_batch(&format!("CREATE TABLE local_runtime_token_usage(id INTEGER PRIMARY KEY,session_id TEXT,model TEXT,ts INTEGER,input_tokens INTEGER,output_tokens INTEGER,reasoning_tokens INTEGER,cache_read_tokens INTEGER,cache_write_tokens INTEGER);
        INSERT INTO local_runtime_token_usage VALUES(1,'one','MiniMax-M2',{t},1,1,0,0,0);")).unwrap();
        assert!(a.scan(t, &mut |_| {}).changed);
        w.execute_batch("UPDATE local_runtime_token_usage SET session_id='two'")
            .unwrap();
        assert!(a.scan(t, &mut |_| {}).changed);
        assert_eq!(a.tasks().len(), 2);
        assert_eq!(a.book.usage.cumulative().unwrap().0.total(), 4);
    }
}
