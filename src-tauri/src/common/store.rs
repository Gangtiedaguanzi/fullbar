//! App 自己数据目录里的 JSON 文件：原子写（先写 .tmp，旧文件留作 .bak，再改名），读不到正本时退回 .bak。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::Serialize;

pub fn bak_path(path: &Path) -> PathBuf {
    path.with_extension("json.bak")
}

/// 读正本，坏了或版本不对（`ok` 返回 false）就读 .bak；都不行返回 None。
pub fn load_json<T: DeserializeOwned>(path: &Path, ok: impl Fn(&T) -> bool) -> Option<T> {
    for p in [path.to_path_buf(), bak_path(path)] {
        if let Ok(text) = fs::read_to_string(&p) {
            if let Ok(v) = serde_json::from_str::<T>(&text) {
                if ok(&v) {
                    return Some(v);
                }
            }
        }
    }
    None
}

pub fn save_json<T: Serialize>(path: &Path, v: &T) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_vec(v).map_err(io::Error::other)?;
    fs::write(&tmp, data)?;
    if path.exists() {
        let _ = fs::copy(path, bak_path(path));
    }
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_to_bak_when_main_is_corrupt() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.json");
        save_json(&p, &vec![1, 2]).unwrap();
        save_json(&p, &vec![1, 2, 3]).unwrap();
        fs::write(&p, b"{broken").unwrap();
        let v: Vec<i32> = load_json(&p, |_: &Vec<i32>| true).unwrap();
        assert_eq!(v, vec![1, 2]);
    }
}
