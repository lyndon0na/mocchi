//! 首页「移除」的本机隐藏名单。
//!
//! 只记录 `subject_id` 和隐藏时间，不存临时状态：条目是否该重新出现，
//! 由 QML 比较「最新播出日期 / 本机最近播放时间」是否晚于隐藏时间来判定。
//! 这样出新集或者重新播放都会自动回到首页，后台不用维护额外回调。

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HiddenEntry {
    pub subject_id: i32,
    pub hidden_at: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct HiddenFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    items: Vec<HiddenEntry>,
}

pub struct HomeHiddenStore {
    path: PathBuf,
    entries: Vec<HiddenEntry>,
}

impl HomeHiddenStore {
    pub fn new() -> Self {
        Self::at(default_path())
    }

    pub fn at(path: PathBuf) -> Self {
        let entries = load(&path);
        Self { path, entries }
    }

    pub fn hidden_at(&self, subject_id: i32) -> Option<u64> {
        self.entries
            .iter()
            .find(|entry| entry.subject_id == subject_id)
            .map(|entry| entry.hidden_at)
    }

    /// 隐藏一条；重复隐藏只刷新时间，不产生重复项。
    pub fn hide(&mut self, subject_id: i32) -> bool {
        if subject_id <= 0 {
            return false;
        }
        let now = now_secs();
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.subject_id == subject_id)
        {
            entry.hidden_at = now;
        } else {
            self.entries.push(HiddenEntry {
                subject_id,
                hidden_at: now,
            });
        }
        let _ = self.save();
        true
    }

    pub fn unhide(&mut self, subject_id: i32) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.subject_id != subject_id);
        if self.entries.len() == before {
            return false;
        }
        let _ = self.save();
        true
    }

    pub fn json(&self) -> String {
        serde_json::to_string(&self.entries).unwrap_or_else(|_| "[]".to_owned())
    }

    fn save(&self) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let file = HiddenFile {
            version: 1,
            items: self.entries.clone(),
        };
        let text = serde_json::to_string_pretty(&file).map_err(|error| error.to_string())?;
        fs::write(&self.path, text).map_err(|error| error.to_string())
    }
}

impl Default for HomeHiddenStore {
    fn default() -> Self {
        Self::new()
    }
}

fn load(path: &PathBuf) -> Vec<HiddenEntry> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<HiddenFile>(&text)
        .map(|file| file.items)
        .unwrap_or_default()
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

fn default_path() -> PathBuf {
    let root = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
        })
        .unwrap_or_else(|| PathBuf::from("."));
    root.join("ani-qt/home-hidden.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hide_unhide_and_reload() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("home-hidden.json");
        let mut store = HomeHiddenStore::at(path.clone());
        assert!(store.hidden_at(7).is_none());

        assert!(store.hide(7));
        assert!(!store.hide(0), "无效条目不应写入");
        let first = store.hidden_at(7).expect("hidden");

        let reloaded = HomeHiddenStore::at(path.clone());
        assert_eq!(reloaded.hidden_at(7), Some(first));

        assert!(store.unhide(7));
        assert!(!store.unhide(7), "重复撤销应返回 false");
        assert!(HomeHiddenStore::at(path).hidden_at(7).is_none());
    }
}
