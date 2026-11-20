//! 本地观看历史。
//!
//! 只保存播放位置与重新打开所需的来源，不同步 Bangumi。条目按最近观看
//! 排序；接近片尾或自然播完的记录标记为完成，不再建议续播。

use std::collections::HashSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::media::{MediaRef, PlaybackMeta, SourceKind};
use crate::player::PlaybackProgress;
use crate::store;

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryItem {
    pub key: String,
    #[serde(flatten)]
    pub media: MediaRef,
    pub position: u64,
    pub duration: u64,
    pub updated_at: u64,
    pub completed: bool,
}

impl HistoryItem {
    pub fn source_kind(&self) -> SourceKind {
        self.media.source_kind()
    }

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
            subject_id: item.media.subject_id,
            episode: item.media.episode,
            episode_type: item.media.episode_type,
            title: &item.media.title,
            subject_title: &item.media.subject_title,
            episode_label: &item.media.episode_label,
            cover: &item.media.cover,
            source_kind: item.source_kind(),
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

        let mut media = meta.clone();
        media.source_kind = Some(meta.source_kind());
        let item = HistoryItem {
            key: key.clone(),
            media,
            position,
            duration,
            updated_at: store::now_secs(),
            completed,
        };

        let unchanged = existing.is_some_and(|index| {
            let current = &self.items[index];
            current.position == item.position
                && current.duration == item.duration
                && current.completed == item.completed
                && current.media.source == item.media.source
                && current.source_kind() == item.source_kind()
                && current.media.title == item.media.title
                && current.media.episode_id == item.media.episode_id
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
        let file = StoreFile {
            version: STORE_VERSION,
            items: self.items.clone(),
        };
        store::write_json_atomic(&self.path, &file)
    }
}

impl Default for HistoryStore {
    fn default() -> Self {
        Self::new()
    }
}

fn default_path() -> PathBuf {
    store::state_path("ANI_HISTORY_FILE", "playback.json")
}

fn load_items(path: &std::path::Path) -> Vec<HistoryItem> {
    let Some(file) = store::read_json::<StoreFile>(path) else {
        return Vec::new();
    };
    if file.version != STORE_VERSION {
        return Vec::new();
    }

    let mut seen = HashSet::new();
    let mut items: Vec<HistoryItem> = file
        .items
        .into_iter()
        .filter(|item| !item.key.is_empty() && !item.media.source.is_empty())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::episode_key;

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
        assert_eq!(reloaded.items()[0].media.episode_id, 9003);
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
        assert_eq!(reloaded.items()[0].media.episode, 55.0);
        assert_eq!(reloaded.items()[0].media.source_episode, Some(3));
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
        std::fs::write(&path, b"{not json").expect("write");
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
        assert_eq!(store.items()[0].source_kind(), SourceKind::Magnet);
    }

    #[test]
    fn legacy_flat_history_json_still_loads() {
        let item: HistoryItem = serde_json::from_str(
            r#"{
                "key": "episode:42:0:3.000",
                "subject_id": 42,
                "episode": 3.0,
                "source_episode": 2,
                "episode_type": 0,
                "episode_id": 9003,
                "title": "测试番 · 第 3 集",
                "subject_title": "测试番",
                "episode_label": "第 3 集",
                "cover": "",
                "source": "magnet:?xt=urn:btih:legacy",
                "source_kind": "pikpak",
                "subtitle": "",
                "position": 30,
                "duration": 120,
                "updated_at": 1,
                "completed": false
            }"#,
        )
        .expect("legacy history");
        assert_eq!(item.media.episode, 3.0);
        assert_eq!(item.media.source_episode, Some(2));
        assert_eq!(item.source_kind(), SourceKind::PikPak);
    }
}
