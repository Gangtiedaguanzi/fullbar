//! 各平台共用的部分：token 计数、低负载读文件、逐日账本、快照、后台服务、联网、账本导入。

pub mod consent;
pub mod days;
pub mod import;
pub mod ledger;
pub mod net;
pub mod reader;
pub mod service;
pub mod snapshot;
pub mod store;
pub mod tok;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Clone, Debug)]
pub struct FileInfo {
    pub path: PathBuf,
    /// 在账本里的键（相对路径，正斜杠）
    pub key: String,
    pub size: u64,
    pub mtime_ms: i64,
}

pub fn mtime_ms(md: &fs::Metadata) -> i64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 递归列出 `dir` 下满足 `want(文件名)` 的文件；键是相对 `base` 的路径加前缀 `tag`。
pub fn walk_files(base: &Path, dir: &Path, tag: &str, want: &dyn Fn(&str) -> bool, out: &mut Vec<FileInfo>, depth: u32) {
    if depth > 8 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        let path = e.path();
        if ft.is_dir() {
            walk_files(base, &path, tag, want, out, depth + 1);
        } else if ft.is_file() {
            let name = e.file_name().to_string_lossy().to_string();
            if !want(&name) {
                continue;
            }
            let Ok(md) = e.metadata() else { continue };
            let rel = path.strip_prefix(base).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            out.push(FileInfo { key: format!("{tag}{rel}"), path, size: md.len(), mtime_ms: mtime_ms(&md) });
        }
    }
}
