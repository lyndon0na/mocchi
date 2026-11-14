//! 本地搜索历史。
//!
//! 只保存最近手动提交的搜索词，按最近使用排序；不联网、不同步。

use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const STORE_VERSION: u32 = 1;
const MAX_ITEMS: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoreFile {
    version: u32,
    items: Vec<String>,
}

pub struct SearchHistory {
    path: PathBuf,
    items: Vec<String>,
}

impl SearchHistory {
    pub fn new() -> Self {
        Self::at(default_path())
    }

    pub fn at(path: PathBuf) -> Self {
        let items = load(&path);
        Self { path, items }
    }

    pub fn items(&self) -> &[String] {
        &self.items
    }

    pub fn json(&self) -> String {
        serde_json::to_string(&self.items).unwrap_or_else(|_| "[]".to_owned())
    }

    pub fn record(&mut self, keyword: &str) -> bool {
        let keyword = keyword.trim();
        if keyword.is_empty() {
            return false;
        }
        if self.items.first().is_some_and(|item| item == keyword) {
            return false;
        }
        self.items.retain(|item| item != keyword);
        self.items.insert(0, keyword.to_owned());
        self.items.truncate(MAX_ITEMS);
        if let Err(error) = self.save() {
            eprintln!("[ani-qt] 写入搜索历史失败：{error}");
        }
        true
    }

    pub fn clear(&mut self) -> bool {
        if self.items.is_empty() {
            return false;
        }
        self.items.clear();
        if let Err(error) = self.save() {
            eprintln!("[ani-qt] 清空搜索历史失败：{error}");
        }
        true
    }

    fn save(&self) -> Result<(), String> {
        let parent = self
            .path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(|error| format!("创建目录失败：{error}"))?;
        let file = StoreFile {
            version: STORE_VERSION,
            items: self.items.clone(),
        };
        let bytes = serde_json::to_vec(&file).map_err(|error| format!("序列化失败：{error}"))?;
        let temp = self
            .path
            .with_extension(format!("tmp-{}", std::process::id()));
        let mut handle = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temp)
            .map_err(|error| format!("写入临时文件失败：{error}"))?;
        handle
            .write_all(&bytes)
            .map_err(|error| format!("写入临时文件失败：{error}"))?;
        drop(handle);
        fs::rename(&temp, &self.path).map_err(|error| {
            let _ = fs::remove_file(&temp);
            format!("提交失败：{error}")
        })
    }
}

impl Default for SearchHistory {
    fn default() -> Self {
        Self::new()
    }
}

fn default_path() -> PathBuf {
    if let Some(path) = std::env::var_os("ANI_SEARCH_HISTORY_FILE") {
        if !path.is_empty() {
            return PathBuf::from(path);
        }
    }
    let root = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|home| home.join(".local").join("state"))
        })
        .unwrap_or_else(|| PathBuf::from(".ani-qt-state"));
    root.join("ani-qt").join("search-history.json")
}

fn load(path: &Path) -> Vec<String> {
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    let Ok(file) = serde_json::from_slice::<StoreFile>(&bytes) else {
        return Vec::new();
    };
    if file.version != STORE_VERSION {
        return Vec::new();
    }
    let mut items = Vec::new();
    for item in file.items {
        let item = item.trim().to_owned();
        if item.is_empty() || items.contains(&item) {
            continue;
        }
        items.push(item);
        if items.len() >= MAX_ITEMS {
            break;
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_dedupes_and_limits() {
        let dir = std::env::temp_dir().join(format!("ani-search-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut history = SearchHistory::at(dir.join("search.json"));
        assert!(history.record("  孤独摇滚 "));
        assert!(history.record("轻音少女"));
        assert!(history.record("孤独摇滚"));
        assert_eq!(
            history.items(),
            &["孤独摇滚".to_owned(), "轻音少女".to_owned()]
        );
        for index in 0..12 {
            history.record(&format!("关键词 {index}"));
        }
        assert_eq!(history.items().len(), MAX_ITEMS);
        assert_eq!(history.items()[0], "关键词 11");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn persists_and_clears() {
        let dir = std::env::temp_dir().join(format!("ani-search-clear-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("search.json");
        let mut history = SearchHistory::at(path.clone());
        assert!(!history.record("   "));
        assert!(history.record("赛博朋克"));
        let reloaded = SearchHistory::at(path.clone());
        assert_eq!(reloaded.items(), &["赛博朋克".to_owned()]);
        assert_eq!(reloaded.json(), "[\"赛博朋克\"]");
        let mut history = SearchHistory::at(path.clone());
        assert!(history.clear());
        assert!(SearchHistory::at(path).items().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
