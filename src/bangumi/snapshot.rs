//! 启动时用于乐观展示的本地会话快照。
//!
//! 这里只保存昵称、头像地址和上次收藏列表，不保存 access token、
//! refresh token 或密码；令牌仍然只存在系统钥匙串。

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::bangumi::auth::SessionView;
use crate::bangumi::cache::{Cache, Cached};
use crate::bangumi::model::{
    Episode, EpisodeItem, Page, SubjectCard, SubjectCharacter, SubjectDetail, SubjectRecItem,
    SubjectRelationItem, SubjectView,
};

const SNAPSHOT_KEY: &str = "session-snapshot";
const ON_DECK_KEY: &str = "on-deck";
const BACKLOG_KEY: &str = "on-deck-backlog";
const PENDING_WATCHES_KEY: &str = "pending-episode-watches";
const LOCAL_WATCHES_KEY: &str = "local-episode-watches";
const EXPLORE_KEY_PREFIX: &str = "explore-v6";
const SNAPSHOT_TTL: Duration = Duration::from_secs(365 * 24 * 60 * 60);
/// 超过这个时长的已看快照只标记为不新鲜，仍然用于首屏展示；
/// 进详情一定会重新校验，服务不可用时保留旧快照而不是清空。
const EPISODE_STATES_TTL: Duration = Duration::from_secs(10 * 60);
const ON_DECK_TTL: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// 探索页首屏变化很慢，20 分钟内直接复用；更旧的缓存先展示再后台刷新。
const EXPLORE_TTL: Duration = Duration::from_secs(20 * 60);
pub(crate) const EXPLORE_MAX_STALE_SECS: u64 = 24 * 60 * 60;
const DEFAULT_COLLECTION_TYPE: i32 = 3;
const COLLECTION_TYPES: std::ops::RangeInclusive<i32> = 0..=5;

pub(crate) fn subject_characters_key(id: i32) -> String {
    format!("subject-characters-v5-{id}")
}

pub(crate) fn subject_relations_key(id: i32) -> String {
    format!("subject-relations-v2-{id}")
}

pub(crate) fn subject_recs_key(id: i32) -> String {
    format!("subject-recs-v2-{id}")
}

#[derive(Debug, Default)]
pub struct SubjectExtrasSnapshot {
    pub characters: Option<Page<SubjectCharacter>>,
    pub relations: Option<Vec<SubjectRelationItem>>,
    pub recs: Option<Vec<SubjectRecItem>>,
}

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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExploreFeed {
    pub recent: Vec<SubjectCard>,
    pub season_top: Vec<SubjectCard>,
    pub recent_finished: Vec<SubjectCard>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ExploreSection {
    Recent,
    SeasonTop,
    RecentFinished,
}

impl ExploreSection {
    pub const ALL: [Self; 3] = [Self::Recent, Self::SeasonTop, Self::RecentFinished];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Recent => "recent",
            Self::SeasonTop => "seasonTop",
            Self::RecentFinished => "recentFinished",
        }
    }

    pub fn from_key(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|section| section.key() == value)
    }

    fn cache_key(self, show_nsfw: bool) -> String {
        format!(
            "{EXPLORE_KEY_PREFIX}-{}-{}",
            if show_nsfw { "nsfw" } else { "sfw" },
            self.key()
        )
    }
}

/// 按账号缓存的已看状态，只用于详情页首屏，不代替网络校验。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EpisodeStatesSnapshot {
    #[serde(default)]
    pub collected: bool,
    #[serde(default)]
    pub watched_total: i32,
    #[serde(default)]
    pub states: BTreeMap<i32, i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OnDeckSnapshot {
    pub items_json: String,
    pub updated_at: u64,
}

/// 断网时没有提交成功的已看状态；联网后按账号重放。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingEpisodeWatch {
    pub username: String,
    pub subject_id: i32,
    pub episode_id: i32,
    pub watched: bool,
    /// 入队前最后一次看到的状态；用来计算服务端尚未包含的进度增量。
    #[serde(default)]
    pub previous: i32,
    /// 是否是正片；旧队列没有这个字段时按正片处理，避免进度少算。
    #[serde(default = "pending_is_main")]
    pub is_main: bool,
    /// 剧集类型：0 为正片；旧队列按正片处理。
    #[serde(default)]
    pub episode_type: i32,
    /// 播完时条目还没收藏：重放前先把条目加入收藏。
    #[serde(default)]
    pub ensure_collection: bool,
}

fn pending_is_main() -> bool {
    true
}

/// 未收藏时先记在本机的已看；等用户收藏后再上传。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalEpisodeWatch {
    pub username: String,
    pub subject_id: i32,
    pub episode_id: i32,
    #[serde(default = "local_is_main")]
    pub is_main: bool,
}

fn local_is_main() -> bool {
    true
}

pub fn upsert_local_watch(items: &mut Vec<LocalEpisodeWatch>, entry: LocalEpisodeWatch) {
    if let Some(existing) = items.iter_mut().find(|item| {
        item.username == entry.username
            && item.subject_id == entry.subject_id
            && item.episode_id == entry.episode_id
    }) {
        existing.is_main = entry.is_main;
    } else {
        items.push(entry);
    }
}

pub fn remove_local_watch(
    items: &mut Vec<LocalEpisodeWatch>,
    username: &str,
    subject_id: i32,
    episode_id: i32,
) -> bool {
    let before = items.len();
    items.retain(|item| {
        !(item.username == username
            && item.subject_id == subject_id
            && item.episode_id == episode_id)
    });
    before != items.len()
}

/// 一次观看状态改动相对服务端基线的已看增量。
pub fn watch_progress_delta(watched: bool, previous: i32) -> i32 {
    if watched {
        if previous != 2 {
            1
        } else {
            0
        }
    } else if previous == 2 {
        -1
    } else {
        0
    }
}

impl PendingEpisodeWatch {
    /// 服务端卡片尚未包含的已看增量；用入队前看到的状态做基线。
    pub fn progress_delta(&self) -> i32 {
        watch_progress_delta(self.watched, self.previous)
    }
}

/// 同一个账号的同一条剧集只保留最后一次意图，避免反复点击堆积。
pub fn upsert_pending_watch(items: &mut Vec<PendingEpisodeWatch>, entry: PendingEpisodeWatch) {
    let desired = if entry.watched { 2 } else { 0 };
    if let Some(index) = items.iter().position(|item| {
        item.username == entry.username
            && item.subject_id == entry.subject_id
            && item.episode_id == entry.episode_id
    }) {
        // 改回服务端原状态时整条取消，避免多算一次反向进度。
        if desired == items[index].previous {
            items.remove(index);
            return;
        }
        items[index].watched = entry.watched;
        items[index].is_main = entry.is_main;
        items[index].episode_type = entry.episode_type;
        items[index].ensure_collection |= entry.ensure_collection;
    } else {
        items.push(entry);
    }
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
    state: Cache,
}

impl SnapshotStore {
    pub fn new() -> Self {
        let cache = Cache::new();
        let state = Cache::state();
        migrate_watch_state(&cache, &state);
        Self { cache, state }
    }

    #[cfg(test)]
    pub fn at(cache: Cache) -> Self {
        Self {
            state: cache.clone(),
            cache,
        }
    }

    #[cfg(test)]
    pub fn at_dirs(cache: Cache, state: Cache) -> Self {
        Self { cache, state }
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

    /// 详情元数据变化很慢，进页面时先出旧内容，再让 worker 决定是否刷新。
    pub fn load_subject(&self, id: i32) -> Option<SubjectView> {
        let key = format!("subject-{id}");
        let detail = self.cache.load::<SubjectDetail>(&key, Duration::ZERO)?.data;
        Some(SubjectView::from(&detail))
    }

    /// 详情页扩展模块（角色 / 关联 / 推荐）：进页面时同步读取缓存，
    /// 不等 worker 回包，离线也能直接展示上次结果。
    pub fn load_subject_extras(&self, id: i32) -> SubjectExtrasSnapshot {
        SubjectExtrasSnapshot {
            characters: self
                .cache
                .load::<Page<SubjectCharacter>>(&subject_characters_key(id), Duration::ZERO)
                .map(|cached| cached.data),
            relations: self
                .cache
                .load::<Vec<SubjectRelationItem>>(&subject_relations_key(id), Duration::ZERO)
                .map(|cached| cached.data),
            recs: self
                .cache
                .load::<Vec<SubjectRecItem>>(&subject_recs_key(id), Duration::ZERO)
                .map(|cached| cached.data),
        }
    }

    /// 读取已看快照用于首屏。
    ///
    /// 过期也照常返回，只把 `fresh` 置假：Bangumi 服务不可用时宁可先显示
    /// 上次拉到的已看，也不要清成一整片未看。
    pub fn load_episode_states(
        &self,
        username: &str,
        id: i32,
    ) -> Option<Cached<EpisodeStatesSnapshot>> {
        self.load_episode_states_with_ttl(username, id, EPISODE_STATES_TTL)
    }

    fn load_episode_states_with_ttl(
        &self,
        username: &str,
        id: i32,
        ttl: Duration,
    ) -> Option<Cached<EpisodeStatesSnapshot>> {
        let key = episode_states_key(username, id);
        self.cache.load::<EpisodeStatesSnapshot>(&key, ttl)
    }

    pub fn save_episode_states(
        &self,
        username: &str,
        id: i32,
        snapshot: &EpisodeStatesSnapshot,
    ) -> Result<(), String> {
        self.cache
            .store(&episode_states_key(username, id), snapshot)
    }

    pub fn clear_episode_states(&self, username: &str) {
        let _ = self
            .cache
            .remove_prefix(&format!("episode-states-{}-", user_key(username)));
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

    /// 注意按 NSFW 开关分桶，切换设置后不能继续显示上一次的推荐快照。
    pub fn load_explore_section(
        &self,
        show_nsfw: bool,
        section: ExploreSection,
    ) -> Option<Cached<Vec<SubjectCard>>> {
        self.cache.load(&section.cache_key(show_nsfw), EXPLORE_TTL)
    }

    pub fn save_explore_section(
        &self,
        show_nsfw: bool,
        section: ExploreSection,
        items: &[SubjectCard],
    ) -> Result<(), String> {
        self.cache
            .store(&section.cache_key(show_nsfw), &items.to_vec())
    }

    pub fn load_explore(&self, show_nsfw: bool) -> ExploreFeed {
        let mut feed = ExploreFeed::default();
        for section in ExploreSection::ALL {
            let Some(cached) = self
                .load_explore_section(show_nsfw, section)
                .filter(|cached| cached.age_secs <= EXPLORE_MAX_STALE_SECS)
            else {
                continue;
            };
            match section {
                ExploreSection::Recent => feed.recent = cached.data,
                ExploreSection::SeasonTop => feed.season_top = cached.data,
                ExploreSection::RecentFinished => feed.recent_finished = cached.data,
            }
        }
        feed
    }

    pub fn load_on_deck(&self) -> Option<OnDeckSnapshot> {
        self.cache
            .load::<OnDeckSnapshot>(ON_DECK_KEY, ON_DECK_TTL)
            .map(|cached| cached.data)
            .filter(|snapshot| !snapshot.items_json.trim().is_empty())
    }

    pub fn save_on_deck(&self, items_json: &str) -> Result<(), String> {
        self.cache.store(
            ON_DECK_KEY,
            &OnDeckSnapshot {
                items_json: items_json.to_owned(),
                updated_at: now_secs(),
            },
        )
    }

    pub fn load_backlog(&self) -> Option<OnDeckSnapshot> {
        self.cache
            .load::<OnDeckSnapshot>(BACKLOG_KEY, ON_DECK_TTL)
            .map(|cached| cached.data)
            .filter(|snapshot| !snapshot.items_json.trim().is_empty())
    }

    pub fn save_backlog(&self, items_json: &str) -> Result<(), String> {
        self.cache.store(
            BACKLOG_KEY,
            &OnDeckSnapshot {
                items_json: items_json.to_owned(),
                updated_at: now_secs(),
            },
        )
    }

    /// 待同步队列不设过期时间，即使登录过期或长时间离线也要保留。
    pub fn load_pending_watches(&self) -> Vec<PendingEpisodeWatch> {
        self.state
            .load::<Vec<PendingEpisodeWatch>>(PENDING_WATCHES_KEY, Duration::ZERO)
            .map(|cached| cached.data)
            .unwrap_or_default()
    }

    pub fn save_pending_watches(&self, items: &[PendingEpisodeWatch]) -> Result<(), String> {
        if items.is_empty() {
            return self.state.remove(PENDING_WATCHES_KEY);
        }
        self.state.store(PENDING_WATCHES_KEY, &items.to_vec())
    }

    /// 本机已看同样不设过期时间，用户可能很久以后才点收藏。
    pub fn load_local_watches(&self) -> Vec<LocalEpisodeWatch> {
        self.state
            .load::<Vec<LocalEpisodeWatch>>(LOCAL_WATCHES_KEY, Duration::ZERO)
            .map(|cached| cached.data)
            .unwrap_or_default()
    }

    pub fn save_local_watches(&self, items: &[LocalEpisodeWatch]) -> Result<(), String> {
        if items.is_empty() {
            return self.state.remove(LOCAL_WATCHES_KEY);
        }
        self.state.store(LOCAL_WATCHES_KEY, &items.to_vec())
    }

    pub fn clear_collections(&self) {
        for collection_type in COLLECTION_TYPES {
            let _ = self.cache.remove(&collection_key(collection_type));
        }
        let _ = self.cache.remove(ON_DECK_KEY);
        let _ = self.cache.remove(BACKLOG_KEY);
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

fn migrate_watch_state(cache: &Cache, state: &Cache) {
    for key in [PENDING_WATCHES_KEY, LOCAL_WATCHES_KEY] {
        if state
            .load::<serde_json::Value>(key, Duration::ZERO)
            .is_some()
        {
            continue;
        }
        let Some(legacy) = cache.load::<serde_json::Value>(key, Duration::ZERO) else {
            continue;
        };
        if state.store(key, &legacy.data).is_ok() {
            let _ = cache.remove(key);
        }
    }
}

fn collection_key(collection_type: i32) -> String {
    format!("collections-{collection_type}")
}

fn episode_states_key(username: &str, id: i32) -> String {
    format!("episode-states-{}-{id}", user_key(username))
}

/// 用户名可能含任意字符，缓存文件名只接受 ASCII；用稳定哈希避免脱敏后撞名。
fn user_key(username: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in username.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use crate::bangumi::model::{CollectionCard, SubjectCard};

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
    fn on_deck_snapshot_roundtrips_and_clears_with_collections() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = SnapshotStore::at(Cache::at(dir.path()));
        store
            .save_on_deck(r#"[{"subject_id":1}]"#)
            .expect("save on-deck");
        let snapshot = store.load_on_deck().expect("on-deck");
        assert_eq!(snapshot.items_json, r#"[{"subject_id":1}]"#);
        assert!(snapshot.updated_at > 0);

        store.clear_collections();
        assert!(store.load_on_deck().is_none());
        assert!(store.load_backlog().is_none());
    }

    #[test]
    fn backlog_snapshot_roundtrips() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = SnapshotStore::at(Cache::at(dir.path()));
        store
            .save_backlog(r#"[{"subject_id":2}]"#)
            .expect("save backlog");
        let snapshot = store.load_backlog().expect("backlog");
        assert_eq!(snapshot.items_json, r#"[{"subject_id":2}]"#);
        assert!(snapshot.updated_at > 0);
    }

    #[test]
    fn explore_snapshot_roundtrips_sections_per_nsfw_bucket() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = SnapshotStore::at(Cache::at(dir.path()));
        let recent = vec![SubjectCard {
            id: 1,
            title: "近期".to_owned(),
            ..SubjectCard::default()
        }];
        let season_top = vec![SubjectCard {
            id: 2,
            title: "本季".to_owned(),
            ..SubjectCard::default()
        }];
        let recent_finished = vec![SubjectCard {
            id: 3,
            title: "完结".to_owned(),
            ..SubjectCard::default()
        }];
        store
            .save_explore_section(true, ExploreSection::Recent, &recent)
            .expect("save recent");
        store
            .save_explore_section(true, ExploreSection::SeasonTop, &season_top)
            .expect("save season top");
        store
            .save_explore_section(true, ExploreSection::RecentFinished, &recent_finished)
            .expect("save recent finished");

        let loaded_recent = store
            .load_explore_section(true, ExploreSection::Recent)
            .expect("recent snapshot");
        assert!(loaded_recent.fresh);
        assert_eq!(loaded_recent.data[0].id, 1);
        assert!(store
            .load_explore_section(false, ExploreSection::Recent)
            .is_none());

        let loaded = store.load_explore(true);
        assert_eq!(loaded.recent[0].id, 1);
        assert_eq!(loaded.season_top[0].id, 2);
        assert_eq!(loaded.recent_finished[0].id, 3);

        let empty = store.load_explore(false);
        assert!(empty.recent.is_empty());
        assert!(empty.season_top.is_empty());
        assert!(empty.recent_finished.is_empty());
    }

    #[test]
    fn explore_sections_are_cached_independently() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = SnapshotStore::at(Cache::at(dir.path()));
        let recent = vec![SubjectCard {
            id: 1,
            title: "近期".to_owned(),
            ..SubjectCard::default()
        }];
        store
            .save_explore_section(true, ExploreSection::Recent, &recent)
            .expect("save recent");
        assert!(store
            .load_explore_section(true, ExploreSection::SeasonTop)
            .is_none());
        assert!(store.load_explore(true).season_top.is_empty());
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

    #[test]
    fn pending_watches_roundtrip_and_keep_latest_intent() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = SnapshotStore::at(Cache::at(dir.path()));
        let mut items = Vec::new();
        upsert_pending_watch(
            &mut items,
            PendingEpisodeWatch {
                username: "tester".to_owned(),
                subject_id: 42,
                episode_id: 7,
                watched: true,
                previous: 0,
                is_main: true,
                episode_type: 0,
                ensure_collection: false,
            },
        );
        upsert_pending_watch(
            &mut items,
            PendingEpisodeWatch {
                username: "tester".to_owned(),
                subject_id: 42,
                episode_id: 8,
                watched: true,
                previous: 0,
                is_main: true,
                episode_type: 0,
                ensure_collection: false,
            },
        );
        upsert_pending_watch(
            &mut items,
            PendingEpisodeWatch {
                username: "tester".to_owned(),
                subject_id: 42,
                episode_id: 7,
                watched: false,
                previous: 0,
                is_main: false,
                episode_type: 0,
                ensure_collection: false,
            },
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].episode_id, 8);

        store.save_pending_watches(&items).expect("save pending");
        let loaded = store.load_pending_watches();
        assert_eq!(loaded, items);

        store.save_pending_watches(&[]).expect("clear pending");
        assert!(store.load_pending_watches().is_empty());
    }

    #[test]
    fn pending_watch_delta_uses_entry_baseline() {
        let entry = |watched, previous| PendingEpisodeWatch {
            username: "tester".to_owned(),
            subject_id: 42,
            episode_id: 7,
            watched,
            previous,
            is_main: true,
            episode_type: 0,
            ensure_collection: false,
        };
        // 未收藏/想看 → 已看，服务端已看数要 +1。
        assert_eq!(entry(true, 0).progress_delta(), 1);
        assert_eq!(entry(true, 1).progress_delta(), 1);
        // 服务端本来就是已看，没有增量。
        assert_eq!(entry(true, 2).progress_delta(), 0);
        // 已看 → 取消，服务端已看数要 -1。
        assert_eq!(entry(false, 2).progress_delta(), -1);
        // 想看 → 取消，已看数不变。
        assert_eq!(entry(false, 1).progress_delta(), 0);
        assert_eq!(entry(false, 0).progress_delta(), 0);
    }

    #[test]
    fn pending_watch_merge_keeps_ensure_collection() {
        let mut items = Vec::new();
        let entry = |ensure_collection| PendingEpisodeWatch {
            username: "tester".to_owned(),
            subject_id: 42,
            episode_id: 7,
            watched: true,
            previous: 0,
            is_main: true,
            episode_type: 0,
            ensure_collection,
        };
        upsert_pending_watch(&mut items, entry(true));
        upsert_pending_watch(&mut items, entry(false));
        assert_eq!(items.len(), 1);
        assert!(items[0].ensure_collection);
    }

    #[test]
    fn local_watches_roundtrip_and_dedupe() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = SnapshotStore::at(Cache::at(dir.path()));
        let entry = |subject_id, episode_id| LocalEpisodeWatch {
            username: "tester".to_owned(),
            subject_id,
            episode_id,
            is_main: true,
        };
        let mut items = Vec::new();
        upsert_local_watch(&mut items, entry(42, 7));
        upsert_local_watch(&mut items, entry(42, 7));
        upsert_local_watch(&mut items, entry(43, 1));
        assert_eq!(items.len(), 2);

        store.save_local_watches(&items).expect("save local");
        assert_eq!(store.load_local_watches(), items);

        assert!(remove_local_watch(&mut items, "tester", 42, 7));
        assert!(!remove_local_watch(&mut items, "tester", 42, 7));
        store.save_local_watches(&items).expect("save local");
        assert_eq!(store.load_local_watches().len(), 1);

        store.save_local_watches(&[]).expect("clear local");
        assert!(store.load_local_watches().is_empty());
    }

    #[test]
    fn watch_queues_are_stored_in_state_and_migrate_from_cache() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = Cache::at(dir.path().join("cache"));
        let state = Cache::at(dir.path().join("state"));
        let pending = vec![PendingEpisodeWatch {
            username: "tester".to_owned(),
            subject_id: 42,
            episode_id: 7,
            watched: true,
            previous: 0,
            is_main: true,
            episode_type: 0,
            ensure_collection: false,
        }];
        cache
            .store(PENDING_WATCHES_KEY, &pending)
            .expect("legacy pending");
        migrate_watch_state(&cache, &state);

        let store = SnapshotStore::at_dirs(cache.clone(), state.clone());
        assert_eq!(store.load_pending_watches(), pending);
        assert!(cache
            .load::<Vec<PendingEpisodeWatch>>(PENDING_WATCHES_KEY, Duration::ZERO)
            .is_none());

        let local = vec![LocalEpisodeWatch {
            username: "tester".to_owned(),
            subject_id: 42,
            episode_id: 7,
            is_main: true,
        }];
        store.save_local_watches(&local).expect("save local");
        assert!(state
            .load::<Vec<LocalEpisodeWatch>>(LOCAL_WATCHES_KEY, Duration::ZERO)
            .is_some());
        assert!(cache
            .load::<Vec<LocalEpisodeWatch>>(LOCAL_WATCHES_KEY, Duration::ZERO)
            .is_none());
    }

    #[test]
    fn cached_collection_cards_restore_for_offline_progress() {
        let items: Vec<CollectionCard> = serde_json::from_str(
            r#"[{"id":42,"name":"Test","name_cn":"","title":"","cover":"","score":0.0,"rank":0,"date":"","eps":12,"collection_total":0,"summary":"","ep_status":3,"collection_type":3,"rate":0,"updated_at":""}]"#,
        )
        .expect("collection cards");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].subject.id, 42);
        assert_eq!(items[0].ep_status, 3);
    }

    #[test]
    fn subject_snapshot_is_read_even_when_it_is_stale() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = Cache::at(dir.path());
        cache
            .store(
                "subject-42",
                &SubjectDetail {
                    id: 42,
                    name: "Test".to_owned(),
                    total_episodes: 12,
                    ..SubjectDetail::default()
                },
            )
            .expect("store");

        let store = SnapshotStore::at(Cache::at(dir.path()));
        let view = store.load_subject(42).expect("subject snapshot");
        assert_eq!(view.id, 42);
        assert_eq!(view.title, "Test");
        assert_eq!(view.total_episodes, 12);
        assert!(store.load_subject(43).is_none());
    }

    #[test]
    fn subject_extras_snapshot_is_read_from_cache() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = Cache::at(dir.path());
        cache
            .store(
                &subject_characters_key(42),
                &Page {
                    total: 2,
                    limit: 1,
                    offset: 0,
                    data: vec![SubjectCharacter {
                        id: 7,
                        name: "Alice".to_owned(),
                        name_cn: "爱丽丝".to_owned(),
                        role: 1,
                        avatar: "https://example.invalid/a.jpg".to_owned(),
                        casts: vec!["葵".to_owned()],
                    }],
                },
            )
            .expect("store characters");
        cache
            .store(
                &subject_relations_key(42),
                &vec![SubjectRelationItem {
                    subject: SubjectCard {
                        id: 9,
                        subject_type: 2,
                        title: "前传".to_owned(),
                        ..SubjectCard::default()
                    },
                    relation: "前传".to_owned(),
                }],
            )
            .expect("store relations");
        cache
            .store(
                &subject_recs_key(42),
                &vec![SubjectRecItem {
                    subject: SubjectCard {
                        id: 10,
                        subject_type: 2,
                        title: "推荐".to_owned(),
                        ..SubjectCard::default()
                    },
                    sim: 80,
                    count: 3,
                }],
            )
            .expect("store recs");

        let store = SnapshotStore::at(Cache::at(dir.path()));
        let extras = store.load_subject_extras(42);
        let characters = extras.characters.expect("characters snapshot");
        assert_eq!(characters.total, 2);
        assert_eq!(characters.data[0].name_cn, "爱丽丝");
        let relations = extras.relations.expect("relations snapshot");
        assert_eq!(relations.len(), 1);
        assert_eq!(relations[0].relation, "前传");
        let recs = extras.recs.expect("recs snapshot");
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].sim, 80);

        let missing = store.load_subject_extras(43);
        assert!(missing.characters.is_none());
        assert!(missing.relations.is_none());
        assert!(missing.recs.is_none());
    }

    #[test]
    fn episode_states_are_scoped_per_account_and_clearable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = SnapshotStore::at(Cache::at(dir.path()));
        let mut states = BTreeMap::new();
        states.insert(7, 2);
        states.insert(8, 0);
        let snapshot = EpisodeStatesSnapshot {
            collected: true,
            watched_total: 1,
            states,
        };
        store
            .save_episode_states("tester", 42, &snapshot)
            .expect("save states");
        store
            .save_episode_states("other", 42, &EpisodeStatesSnapshot::default())
            .expect("save other");

        let loaded = store.load_episode_states("tester", 42).expect("cached");
        assert!(loaded.fresh);
        assert!(loaded.data.collected);
        assert_eq!(loaded.data.watched_total, 1);
        assert_eq!(loaded.data.states.get(&7), Some(&2));
        assert!(store.load_episode_states("tester", 43).is_none());

        // 过了新鲜期也要能读出来，只是标记为旧快照。
        let stale = store
            .load_episode_states_with_ttl("tester", 42, Duration::ZERO)
            .expect("stale");
        assert!(!stale.fresh);
        assert_eq!(stale.data.states.get(&7), Some(&2));

        store.clear_episode_states("tester");
        assert!(store.load_episode_states("tester", 42).is_none());
        assert!(store.load_episode_states("other", 42).is_some());
    }
}
