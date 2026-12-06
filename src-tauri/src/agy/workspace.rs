//! Antigravity 对话的工作区文件夹名（任务页的项目名）和父对话（子 agent 对话并进主对话）。
//!
//! 来源：`~/.gemini/antigravity{,-cli}/conversation_summaries.db` 表 conversation_summaries，
//! **只查 conversation_id、workspace_uris、parent_conversation_id 三列**（用户 2026-12-05 同意；标题、预览、摘要等列一律不碰）。
//! 只读、不加锁打开（`mode=ro&immutable=1`：不写 -wal / -shm，不影响 Antigravity 自己读写）；
//! 读到的工作区只取最后一段文件夹名，只在内存里用，记进账本的也只有这个名字。

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use crate::common::ledger::folder_name;

/// 一个对话在索引库里的两项：工作区文件夹名、父对话 id
#[derive(Debug, Default, PartialEq)]
pub struct Row {
    pub folder: Option<String>,
    pub parent: Option<String>,
}

/// 对话 id → 工作区文件夹名和父对话
pub fn index(db: &Path) -> HashMap<String, Row> {
    let mut out = HashMap::new();
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let Ok(c) = Connection::open_with_flags(sqlite_uri(db), flags) else { return out };
    // 老版本的库可能没有 parent_conversation_id 列：退回只查两列
    let full = "SELECT conversation_id, workspace_uris, parent_conversation_id FROM conversation_summaries";
    let two = "SELECT conversation_id, workspace_uris, NULL FROM conversation_summaries";
    let Ok(mut st) = c.prepare(full).or_else(|_| c.prepare(two)) else { return out };
    let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?))) else { return out };
    for (cid, uris, parent) in rows.flatten() {
        let row = Row { folder: uris.as_deref().and_then(first_folder), parent: parent.filter(|p| !p.is_empty() && p != &cid) };
        out.insert(cid, row);
    }
    out
}

/// `["file:///c:/work/demo-app"]` → `demo-app`（取第一个工作区）
fn first_folder(json: &str) -> Option<String> {
    let list: Vec<String> = serde_json::from_str(json).ok()?;
    let uri = list.into_iter().find(|u| !u.is_empty())?;
    let path = uri.strip_prefix("file://").unwrap_or(&uri);
    let name = folder_name(&percent_decode(path));
    (!name.is_empty()).then_some(name)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h << 4 | l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// SQLite 的 file: URI（只读 + immutable）；路径里会被当成 URI 语法的字符转义掉
fn sqlite_uri(db: &Path) -> String {
    let p = db.to_string_lossy().replace('\\', "/");
    let mut esc = String::with_capacity(p.len() + 8);
    for ch in p.chars() {
        match ch {
            '%' => esc.push_str("%25"),
            '?' => esc.push_str("%3f"),
            '#' => esc.push_str("%23"),
            ' ' => esc.push_str("%20"),
            c => esc.push(c),
        }
    }
    let lead = if esc.starts_with('/') { "" } else { "/" };
    format!("file://{lead}{esc}?mode=ro&immutable=1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_from_workspace_uris() {
        assert_eq!(first_folder(r#"["file:///c:/work/demo-app"]"#).as_deref(), Some("demo-app"));
        assert_eq!(first_folder(r#"["file:///c%3A/work/notes%20site/"]"#).as_deref(), Some("notes site"));
        assert_eq!(first_folder(r#"["file:///home/u/%E7%A4%BA%E4%BE%8B"]"#).as_deref(), Some("示例"));
        assert_eq!(first_folder(""), None);
        assert_eq!(first_folder("[]"), None);
    }

    #[test]
    fn reads_only_the_two_columns_from_a_real_sqlite_file() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("conversation summaries.db");
        {
            let c = Connection::open(&db).unwrap();
            c.execute_batch(
                "CREATE TABLE conversation_summaries (conversation_id TEXT, title TEXT, workspace_uris TEXT, parent_conversation_id TEXT);
                 INSERT INTO conversation_summaries VALUES ('c-1', 'x', '[\"file:///c:/work/demo-app\"]', '');
                 INSERT INTO conversation_summaries VALUES ('c-2', 'y', '', 'c-1');
                 INSERT INTO conversation_summaries VALUES ('c-3', 'z', NULL, NULL);",
            )
            .unwrap();
        }
        let m = index(&db);
        assert_eq!(m.len(), 3);
        assert_eq!(m["c-1"], Row { folder: Some("demo-app".into()), parent: None });
        assert_eq!(m["c-2"], Row { folder: None, parent: Some("c-1".into()) });
        assert_eq!(m["c-3"], Row::default());
    }
}
