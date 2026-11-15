//! 启动时用于乐观展示的本地会话快照。
//!
//! 这里只保存昵称、头像地址和上次收藏列表，不保存 access token、
//! refresh token 或密码；令牌仍然只存在系统钥匙串。

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::bangumi::auth::SessionView;
use crate::bangumi::cache::Cache;
use crate::bangumi::model::{Episode, EpisodeItem, Page};

const SNAPSHOT_KEY: &str = "session-snapshot";
const SNAPSHOT_TTL: Duration = Duration::from_secs(365 * 24 * 60 * 60);
const DEFAULT_COLLECTION_TYPE: i32 = 3;
const COLLECTION_TYPES: std::ops::RangeInclusive<i32> = 0..=5;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub username: String,
    pub nickname: String,
    pub avatar: String,
    pub collection_type: i32,
    // 旧版单列表快照的字段，只用于首次迁移。
    #[serde(default)]
    pub collections_json: String,
    #[serde(default)]
    pub collections_total: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionSnapshot {
    pub collection_type: i32,
    pub collections_json: String,
    pub collections_total: i32,
}

impl Default for SessionSnapshot {
    fn default() -> Self {
        Self {
            username: String::new(),
            nickname: String::new(),
            avatar: String::new(),
            collection_type: DEFAULT_COLLECTION_TYPE,
            collections_json: "[]".to_owned(),
            collections_total: 0,
        }
    }
}

impl SessionSnapshot {
    pub fn from_view(view: &SessionView) -> Self {
        Self {
            username: view.username.clone(),
            nickname: view.nickname.clone(),
            avatar: view.avatar.clone(),
            ..Self::default()
        }
    }

    pub fn has_identity(&self) -> bool {
        !self.username.trim().is_empty() || !self.nickname.trim().is_empty()
    }
}

pub struct SnapshotStore {
    cache: Cache,
}

impl SnapshotStore {
    pub fn new() -> Self {
        Self {
            cache: Cache::new(),
        }
    }

    #[cfg(test)]
    pub fn at(cache: Cache) -> Self {
        Self { cache }
    }

    pub fn load(&self) -> Option<SessionSnapshot> {
        self.cache
            .load::<SessionSnapshot>(SNAPSHOT_KEY, SNAPSHOT_TTL)
            .map(|cached| cached.data)
            .filter(SessionSnapshot::has_identity)
    }

    pub fn save(&self, snapshot: &SessionSnapshot) -> Result<(), String> {
        let mut snapshot = snapshot.clone();
        snapshot.collections_json.clear();
        snapshot.collections_total = 0;
        self.cache.store(SNAPSHOT_KEY, &snapshot)
    }

    pub fn select_type(&self, collection_type: i32) {
        let Some(mut snapshot) = self.load() else {
            return;
        };
        if snapshot.collection_type == collection_type {
            return;
        }
        snapshot.collection_type = collection_type;
        let _ = self.save(&snapshot);
    }

    /// 同步读取剧集快照，让详情页在后台刷新开始前就能渲染旧列表。
    pub fn load_episodes(&self, id: i32) -> Option<(Vec<EpisodeItem>, i32)> {
        let key = format!("episodes-{id}-0");
        let page = self.cache.load::<Page<Episode>>(&key, Duration::ZERO)?.data;
        Some((
            page.data.iter().map(EpisodeItem::from).collect(),
            page.total,
        ))
    }

    pub fn load_collections(&self, collection_type: i32) -> Option<CollectionSnapshot> {
        let key = collection_key(collection_type);
        if let Some(cached) = self.cache.load::<CollectionSnapshot>(&key, SNAPSHOT_TTL) {
            return Some(cached.data);
        }

        let legacy = self.load()?;
        if legacy.collection_type != collection_type
            || legacy.collections_json.trim().is_empty()
            || legacy.collections_json.trim() == "[]"
        {
            return None;
        }
        let snapshot = CollectionSnapshot {
            collection_type,
            collections_json: legacy.collections_json,
            collections_total: legacy.collections_total,
        };
        let _ = self.save_collections(&snapshot);
        Some(snapshot)
    }

    pub fn save_collections(&self, snapshot: &CollectionSnapshot) -> Result<(), String> {
        self.cache
            .store(&collection_key(snapshot.collection_type), snapshot)
    }

    pub fn clear_collections(&self) {
        for collection_type in COLLECTION_TYPES {
            let _ = self.cache.remove(&collection_key(collection_type));
        }
    }

    pub fn clear(&self) {
        let _ = self.cache.remove(SNAPSHOT_KEY);
        self.clear_collections();
    }
}

impl Default for SnapshotStore {
    fn default() -> Self {
        Self::new()
    }
}

fn collection_key(collection_type: i32) -> String {
    format!("collections-{collection_type}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> SessionView {
        SessionView {
            username: "tester".to_owned(),
            nickname: "Tester".to_owned(),
            avatar: "https://example.invalid/avatar.jpg".to_owned(),
        }
    }

    #[test]
    fn snapshot_roundtrip_keeps_content_without_identity_filters_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = SnapshotStore::at(Cache::at(dir.path()));
        let mut snapshot = SessionSnapshot::from_view(&view());
        snapshot.collection_type = 1;
        store.save(&snapshot).expect("save");

        let loaded = store.load().expect("load");
        assert_eq!(loaded.username, "tester");
        assert_eq!(loaded.collection_type, 1);

        store
            .save_collections(&CollectionSnapshot {
                collection_type: 1,
                collections_json: r#"[{"id":1}]"#.to_owned(),
                collections_total: 1,
            })
            .expect("save collections");
        let collections = store.load_collections(1).expect("cached collections");
        assert_eq!(collections.collections_json, r#"[{"id":1}]"#);
        assert!(store.load_collections(3).is_none());

        store.save(&SessionSnapshot::default()).expect("save empty");
        assert!(store.load().is_none());
    }

    #[test]
    fn selecting_type_persists_without_touching_collections() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = SnapshotStore::at(Cache::at(dir.path()));
        let mut snapshot = SessionSnapshot::from_view(&view());
        snapshot.collection_type = 3;
        store.save(&snapshot).expect("save");
        store
            .save_collections(&CollectionSnapshot {
                collection_type: 3,
                collections_json: r#"[{"id":3}]"#.to_owned(),
                collections_total: 1,
            })
            .expect("save collections");

        store.select_type(1);
        assert_eq!(store.load().expect("session").collection_type, 1);
        assert!(store.load_collections(3).is_some());
    }

    #[test]
    fn legacy_single_list_is_migrated_to_selected_type() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = Cache::at(dir.path());
        let mut legacy = SessionSnapshot::from_view(&view());
        legacy.collection_type = 5;
        legacy.collections_json = r#"[{"id":5}]"#.to_owned();
        legacy.collections_total = 1;
        cache.store(SNAPSHOT_KEY, &legacy).expect("legacy snapshot");

        let store = SnapshotStore::at(Cache::at(dir.path()));
        let collections = store.load_collections(5).expect("migrated");
        assert_eq!(collections.collections_json, r#"[{"id":5}]"#);
        assert!(store.load_collections(1).is_none());
    }

    #[test]
    fn clear_removes_session_and_all_collection_caches() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = SnapshotStore::at(Cache::at(dir.path()));
        store
            .save(&SessionSnapshot::from_view(&view()))
            .expect("save");
        for collection_type in 0..=5 {
            store
                .save_collections(&CollectionSnapshot {
                    collection_type,
                    collections_json: "[]".to_owned(),
                    collections_total: 0,
                })
                .expect("save collections");
        }
        store.clear();
        assert!(store.load().is_none());
        for collection_type in 0..=5 {
            assert!(store.load_collections(collection_type).is_none());
        }
    }

    #[test]
    fn episode_snapshot_is_read_even_when_it_is_stale() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = Cache::at(dir.path());
        let page = Page {
            total: 12,
            limit: 100,
            offset: 0,
            data: vec![Episode {
                id: 7,
                ep: 1.0,
                name: "第一话".to_owned(),
                ..Episode::default()
            }],
        };
        cache.store("episodes-42-0", &page).expect("store");

        let store = SnapshotStore::at(Cache::at(dir.path()));
        let (items, total) = store.load_episodes(42).expect("episode snapshot");
        assert_eq!(total, 12);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, 7);
        assert_eq!(items[0].number, "1");
        assert!(store.load_episodes(43).is_none());
    }
}
