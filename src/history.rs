//! 本地观看历史。
//!
//! 只保存播放位置与重新打开所需的来源，不同步 Bangumi。条目按最近观看
//! 排序；接近片尾或自然播完的记录标记为完成，不再建议续播。

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::player::PlaybackProgress;

const STORE_VERSION: u32 = 1;
const MAX_ITEMS: usize = 100;

/// 少于这个秒数不创建续播记录，避免打开即退出的条目占满列表。
pub const MIN_RESUME_SECONDS: u64 = 5;
/// 观看进度达到 90% 视为完成；24 分钟正片大约落在片尾曲开头。
pub const FINISH_RATIO_NUM: u64 = 9;
pub const FINISH_RATIO_DEN: u64 = 10;
/// 长片额外允许“最后 100 秒”算完成。
pub const FINISH_TAIL_SECONDS: u64 = 100;
/// 短片只按 90% 判断，避免“最后 100 秒”在几分钟的视频里过早触发。
pub const SHORT_VIDEO_SECONDS: u64 = 10 * 60;

/// 是否已经看完。用 90% 解决片尾曲：正片结束、ED 刚开始时就已经算看完；
/// 短片没有 ED 可等，只认 90%，不会因为“最后 100 秒”在几分钟的视频里
/// 提前标掉。
pub fn is_finished(position: u64, duration: u64) -> bool {
    if duration == 0 {
        return false;
    }
    let position = position.min(duration);
    let ratio_done =
        position.saturating_mul(FINISH_RATIO_DEN) >= duration.saturating_mul(FINISH_RATIO_NUM);
    if duration < SHORT_VIDEO_SECONDS {
        return ratio_done;
    }
    ratio_done || position.saturating_add(FINISH_TAIL_SECONDS) >= duration
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Local,
    Magnet,
    #[serde(rename = "pikpak")]
    PikPak,
    Torrent,
}

impl SourceKind {
    pub fn from_source(source: &str) -> Self {
        if source.starts_with("magnet:") {
            Self::Magnet
        } else if source.starts_with("http://") || source.starts_with("https://") {
            Self::Torrent
        } else {
            Self::Local
        }
    }

    /// 续播沿用上次实际播放方式：只有上次确实走 PikPak 才重新取链，
    /// 回退 BT 的记录直接复用本地缓存。
    pub fn resumes_with_pikpak(self) -> bool {
        matches!(self, Self::PikPak)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryItem {
    pub key: String,
    pub subject_id: i32,
    pub episode: f64,
    #[serde(default)]
    pub source_episode: Option<u32>,
    pub episode_type: i32,
    #[serde(default)]
    pub episode_id: i32,
    pub title: String,
    pub subject_title: String,
    pub episode_label: String,
    pub cover: String,
    pub source: String,
    pub source_kind: SourceKind,
    pub subtitle: String,
    pub position: u64,
    pub duration: u64,
    pub updated_at: u64,
    pub completed: bool,
}

impl HistoryItem {
    pub fn progress(&self) -> f64 {
        if self.duration == 0 {
            0.0
        } else {
            (self.position as f64 / self.duration as f64).clamp(0.0, 1.0)
        }
    }

    pub fn resumeable(&self) -> bool {
        !self.completed
            && self.duration > 0
            && self.position >= MIN_RESUME_SECONDS
            && !is_finished(self.position, self.duration)
    }

    pub fn resume_progress(&self) -> Option<PlaybackProgress> {
        self.resumeable().then_some(PlaybackProgress {
            seconds: self.position,
            duration: self.duration,
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct PlaybackMeta {
    pub subject_id: i32,
    pub episode: f64,
    pub source_episode: Option<u32>,
    pub episode_type: i32,
    pub episode_id: i32,
    pub title: String,
    pub subject_title: String,
    pub episode_label: String,
    pub cover: String,
    pub source: String,
    pub source_kind: Option<SourceKind>,
    pub subtitle: String,
}

impl PlaybackMeta {
    pub fn key(&self) -> String {
        if self.subject_id > 0 {
            episode_key(self.subject_id, self.episode_type, self.episode)
        } else {
            match self.source_kind.unwrap_or(SourceKind::Local) {
                SourceKind::Local => local_key(&self.source),
                SourceKind::Magnet | SourceKind::PikPak | SourceKind::Torrent => source_key(
                    self.source_kind.unwrap_or(SourceKind::Torrent),
                    &self.source,
                ),
            }
        }
    }

    fn source_kind(&self) -> SourceKind {
        self.source_kind
            .unwrap_or_else(|| SourceKind::from_source(&self.source))
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct StoreFile {
    version: u32,
    items: Vec<HistoryItem>,
}

#[derive(Debug, Serialize)]
struct ContinueItem<'a> {
    key: &'a str,
    subject_id: i32,
    episode: f64,
    episode_type: i32,
    title: &'a str,
    subject_title: &'a str,
    episode_label: &'a str,
    cover: &'a str,
    source_kind: SourceKind,
    position: u64,
    duration: u64,
    progress: f64,
    updated_at: u64,
}

impl<'a> From<&'a HistoryItem> for ContinueItem<'a> {
    fn from(item: &'a HistoryItem) -> Self {
        Self {
            key: &item.key,
            subject_id: item.subject_id,
            episode: item.episode,
            episode_type: item.episode_type,
            title: &item.title,
            subject_title: &item.subject_title,
            episode_label: &item.episode_label,
            cover: &item.cover,
            source_kind: item.source_kind,
            position: item.position,
            duration: item.duration,
            progress: item.progress(),
            updated_at: item.updated_at,
        }
    }
}

pub struct HistoryStore {
    path: PathBuf,
    items: Vec<HistoryItem>,
}

impl HistoryStore {
    pub fn new() -> Self {
        Self::at(default_path())
    }

    pub fn at(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let items = load_items(&path);
        Self { path, items }
    }

    pub fn entries(&self) -> &[HistoryItem] {
        &self.items
    }

    #[cfg(test)]
    pub fn items(&self) -> &[HistoryItem] {
        &self.items
    }

    pub fn active_items(&self) -> Vec<&HistoryItem> {
        self.items.iter().filter(|item| item.resumeable()).collect()
    }

    pub fn active_json(&self) -> String {
        let items: Vec<ContinueItem<'_>> = self
            .active_items()
            .into_iter()
            .map(ContinueItem::from)
            .collect();
        serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_owned())
    }

    pub fn get(&self, key: &str) -> Option<&HistoryItem> {
        self.items.iter().find(|item| item.key == key)
    }

    pub fn resume_for(&self, key: &str) -> Option<PlaybackProgress> {
        self.get(key)?.resume_progress()
    }

    /// 写入一条进度。位置没变化时返回 `false`，避免重复刷新 QML。
    pub fn record(
        &mut self,
        meta: &PlaybackMeta,
        position: u64,
        duration: u64,
        completed: bool,
    ) -> bool {
        if duration == 0 || meta.source.is_empty() {
            return false;
        }
        let key = meta.key();
        let position = position.min(duration);
        let existing = self.items.iter().position(|item| item.key == key);
        if position < MIN_RESUME_SECONDS && existing.is_none() && !completed {
            return false;
        }

        let item = HistoryItem {
            key: key.clone(),
            subject_id: meta.subject_id,
            episode: meta.episode,
            source_episode: meta.source_episode,
            episode_type: meta.episode_type,
            episode_id: meta.episode_id,
            title: meta.title.clone(),
            subject_title: meta.subject_title.clone(),
            episode_label: meta.episode_label.clone(),
            cover: meta.cover.clone(),
            source: meta.source.clone(),
            source_kind: meta.source_kind(),
            subtitle: meta.subtitle.clone(),
            position,
            duration,
            updated_at: now_secs(),
            completed,
        };

        let unchanged = existing.is_some_and(|index| {
            let current = &self.items[index];
            current.position == item.position
                && current.duration == item.duration
                && current.completed == item.completed
                && current.source == item.source
                && current.source_kind == item.source_kind
                && current.title == item.title
                && current.episode_id == item.episode_id
        });
        if unchanged {
            return false;
        }

        if let Some(index) = existing {
            self.items.remove(index);
        }
        self.items.insert(0, item);
        self.items
            .sort_by(|left, right| right.updated_at.cmp(&left.updated_at));
        self.items.truncate(MAX_ITEMS);
        if let Err(error) = self.save() {
            eprintln!("[ani-qt] 写入观看历史失败：{error}");
        }
        true
    }

    pub fn remove(&mut self, key: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|item| item.key != key);
        let removed = self.items.len() != before;
        if removed {
            if let Err(error) = self.save() {
                eprintln!("[ani-qt] 写入观看历史失败：{error}");
            }
        }
        removed
    }

    fn save(&self) -> Result<(), String> {
        let parent = self
            .path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(|error| format!("创建目录失败：{error}"))?;
        set_dir_permissions(parent);

        let file = StoreFile {
            version: STORE_VERSION,
            items: self.items.clone(),
        };
        let bytes = serde_json::to_vec(&file).map_err(|error| format!("序列化失败：{error}"))?;
        let temp = self
            .path
            .with_extension(format!("tmp-{}", std::process::id()));
        fs::write(&temp, bytes).map_err(|error| format!("写入临时文件失败：{error}"))?;
        set_file_permissions(&temp);
        fs::rename(&temp, &self.path).map_err(|error| {
            let _ = fs::remove_file(&temp);
            format!("提交失败：{error}")
        })
    }
}

impl Default for HistoryStore {
    fn default() -> Self {
        Self::new()
    }
}

fn default_path() -> PathBuf {
    if let Some(path) = std::env::var_os("ANI_HISTORY_FILE") {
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
    root.join("ani-qt").join("playback.json")
}

fn load_items(path: &Path) -> Vec<HistoryItem> {
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    let Ok(file) = serde_json::from_slice::<StoreFile>(&bytes) else {
        return Vec::new();
    };
    if file.version != STORE_VERSION {
        return Vec::new();
    }

    let mut seen = HashSet::new();
    let mut items: Vec<HistoryItem> = file
        .items
        .into_iter()
        .filter(|item| !item.key.is_empty() && !item.source.is_empty())
        .filter(|item| seen.insert(item.key.clone()))
        .map(|mut item| {
            if item.duration > 0 {
                item.position = item.position.min(item.duration);
            }
            item
        })
        .collect();
    items.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));
    items.truncate(MAX_ITEMS);
    items
}

pub fn episode_key(subject_id: i32, episode_type: i32, episode: f64) -> String {
    format!(
        "episode:{subject_id}:{episode_type}:{:.3}",
        normalize_episode(episode)
    )
}

fn local_key(path: &str) -> String {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path));
    format!("local:{}", canonical.to_string_lossy())
}

fn source_key(kind: SourceKind, source: &str) -> String {
    let prefix = match kind {
        // 磁力的本地 BT 与 PikPak 秒传共用一条记录，换播放方式仍能续播。
        SourceKind::Magnet | SourceKind::PikPak => "magnet",
        SourceKind::Torrent => "torrent",
        SourceKind::Local => "local",
    };
    format!("{prefix}:{:016x}", fnv1a(source.as_bytes()))
}

fn normalize_episode(episode: f64) -> f64 {
    if episode.is_finite() && episode >= 0.0 {
        episode
    } else {
        0.0
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(unix)]
fn set_dir_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
}

#[cfg(not(unix))]
fn set_dir_permissions(_path: &Path) {}

#[cfg(unix)]
fn set_file_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn set_file_permissions(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(source: &str) -> PlaybackMeta {
        PlaybackMeta {
            title: "测试番 · 第 1 集".to_owned(),
            subject_title: "测试番".to_owned(),
            episode_label: "第 1 集".to_owned(),
            source: source.to_owned(),
            source_kind: Some(SourceKind::Magnet),
            ..PlaybackMeta::default()
        }
    }

    #[test]
    fn records_dedupes_and_reloads_progress() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("playback.json");
        let mut store = HistoryStore::at(&path);
        let mut first = meta("magnet:?xt=urn:btih:first");
        first.subject_id = 42;
        first.episode = 3.0;
        first.episode_type = 0;
        first.episode_id = 9003;
        assert!(store.record(&first, 30, 120, false));
        assert!(!store.record(&first, 30, 120, false));
        assert!(store.record(&first, 45, 120, false));
        assert_eq!(store.items().len(), 1);
        assert_eq!(store.items()[0].position, 45);
        assert_eq!(store.items()[0].key, episode_key(42, 0, 3.0));

        let reloaded = HistoryStore::at(&path);
        assert_eq!(reloaded.items().len(), 1);
        assert_eq!(reloaded.items()[0].position, 45);
        assert_eq!(reloaded.items()[0].episode_id, 9003);
        assert_eq!(
            reloaded.resume_for(&episode_key(42, 0, 3.0)),
            Some(PlaybackProgress {
                seconds: 45,
                duration: 120
            })
        );
    }

    #[test]
    fn history_keeps_the_source_episode_for_resume() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("playback.json");
        let mut store = HistoryStore::at(&path);
        let mut item = meta("magnet:?xt=urn:btih:continuity");
        item.subject_id = 42;
        item.episode = 55.0;
        item.source_episode = Some(3);
        assert!(store.record(&item, 30, 120, false));

        let reloaded = HistoryStore::at(&path);
        assert_eq!(reloaded.items()[0].episode, 55.0);
        assert_eq!(reloaded.items()[0].source_episode, Some(3));
    }

    #[test]
    fn completed_and_near_end_items_do_not_resume() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = HistoryStore::at(dir.path().join("playback.json"));
        let item = meta("magnet:?xt=urn:btih:completed");
        assert!(store.record(&item, 119, 120, true));
        assert!(store.active_items().is_empty());
        assert_eq!(store.resume_for(&item.key()), None);

        assert!(store.record(&item, 90, 120, false));
        assert_eq!(store.active_items().len(), 1);
        assert!(store.record(&item, 110, 120, false));
        assert!(store.active_items().is_empty());
    }

    #[test]
    fn finish_threshold_handles_ed_and_short_videos() {
        // 24 分钟正片：90% 是 21:36，正好在常见 ED 开头。
        assert!(!is_finished(1295, 1440));
        assert!(is_finished(1296, 1440));

        // 12 分钟：最后 100 秒也会触发 (10:20)。
        assert!(!is_finished(619, 720));
        assert!(is_finished(620, 720));

        // 5 分钟短片只按 90% 判断，不会在 3:20 提前标掉。
        assert!(!is_finished(200, 300));
        assert!(is_finished(270, 300));

        assert!(!is_finished(0, 0));
    }

    #[test]
    fn short_or_zero_progress_does_not_create_an_item() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = HistoryStore::at(dir.path().join("playback.json"));
        let item = meta("magnet:?xt=urn:btih:short");
        assert!(!store.record(&item, 0, 120, false));
        assert!(!store.record(&item, 4, 120, false));
        assert!(store.items().is_empty());
    }

    #[test]
    fn corrupt_store_is_ignored_and_removal_persists() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("playback.json");
        fs::write(&path, b"{not json").expect("write");
        assert!(HistoryStore::at(&path).items().is_empty());

        let mut store = HistoryStore::at(&path);
        let item = meta("magnet:?xt=urn:btih:remove");
        assert!(store.record(&item, 30, 120, false));
        assert!(store.remove(&item.key()));
        assert!(HistoryStore::at(&path).items().is_empty());
    }

    #[test]
    fn source_keys_are_stable_and_do_not_expose_full_urls() {
        let source = "magnet:?xt=urn:btih:abc";
        let mut item = meta(source);
        let key = item.key();
        assert!(key.starts_with("magnet:"));
        assert!(!key.contains("urn:btih"));
        item.source = "magnet:?xt=urn:btih:different".to_owned();
        assert_ne!(key, item.key());
    }

    #[test]
    fn continue_json_exposes_progress_for_qml() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = HistoryStore::at(dir.path().join("playback.json"));
        let item = meta("magnet:?xt=urn:btih:json");
        assert!(store.record(&item, 30, 120, false));
        let json: serde_json::Value =
            serde_json::from_str(&store.active_json()).expect("continue json");
        assert_eq!(json[0]["progress"], 0.25);
        assert_eq!(json[0]["episode_label"], "第 1 集");
        // 首页要按最近播放排序，排序键必须透给 QML。
        assert!(json[0]["updated_at"].as_u64().unwrap_or(0) > 0);
        assert!(json[0].get("source").is_none(), "来源不应透给 QML");
    }

    #[test]
    fn pikpak_source_keeps_the_magnet_and_is_visible_to_qml() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = HistoryStore::at(dir.path().join("playback.json"));
        let mut item = meta("magnet:?xt=urn:btih:pikpak");
        item.source_kind = Some(SourceKind::PikPak);
        // 与本地 BT 共用 magnet 键，回退 BT 后仍能接着看。
        assert!(item.key().starts_with("magnet:"));
        let mut bt = item.clone();
        bt.source_kind = Some(SourceKind::Magnet);
        assert_eq!(bt.key(), item.key());
        assert!(store.record(&item, 30, 120, false));

        let json: serde_json::Value =
            serde_json::from_str(&store.active_json()).expect("continue json");
        assert_eq!(json[0]["source_kind"], "pikpak");
    }

    #[test]
    fn resume_only_reuses_pikpak_when_it_played_last_time() {
        assert!(SourceKind::PikPak.resumes_with_pikpak());
        assert!(!SourceKind::Magnet.resumes_with_pikpak());
        assert!(!SourceKind::Torrent.resumes_with_pikpak());
        assert!(!SourceKind::Local.resumes_with_pikpak());
    }

    #[test]
    fn switching_from_pikpak_to_bt_updates_the_saved_route() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = HistoryStore::at(dir.path().join("playback.json"));
        let mut item = meta("magnet:?xt=urn:btih:fallback");
        item.source_kind = Some(SourceKind::PikPak);
        assert!(store.record(&item, 30, 120, false));

        item.source_kind = Some(SourceKind::Magnet);
        assert!(store.record(&item, 30, 120, false));
        assert_eq!(store.items()[0].source_kind, SourceKind::Magnet);
    }
}
