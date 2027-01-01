//! Bangumi QML 桥接。网络与 keyring 都在后台线程，GUI 线程只排空事件。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::pin::Pin;
use std::sync::{mpsc::Sender, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use cxx_qt::CxxQtType;
use cxx_qt_lib::QString;
use serde::Serialize;

use crate::bangumi::api::BrowseQuery;
use crate::bangumi::auth::SessionView;
use crate::bangumi::model::{CollectionCard, EpisodeItem, SubjectCard, SubjectView};
use crate::bangumi::on_deck::{BacklogItem, OnDeckItem};
use crate::bangumi::page::merge_page;
use crate::bangumi::snapshot::{
    remove_local_watch, upsert_local_watch, upsert_pending_watch, watch_progress_delta,
    CollectionSnapshot, EpisodeStatesSnapshot, ExploreFeed, ExploreSection, LocalEpisodeWatch,
    PendingEpisodeWatch, SessionSnapshot, SnapshotStore,
};
use crate::bangumi::worker::{self, Command, Event, PendingWatchOutcome, PendingWatchResult};

const SESSION_RETRY_LIMIT: u8 = 3;
const PENDING_SYNC_BACKOFF_START: u64 = 5;
const PENDING_SYNC_BACKOFF_MAX: u64 = 60;
const EPISODE_THUMBNAILS_ENABLED: bool = false;
/// 追番列表第一页的短缓存：短时间内重复进出页面或切回分类不再请求网络。
const COLLECTIONS_TTL: Duration = Duration::from_secs(60);

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QString, status, READ, NOTIFY = changed)]
        #[qproperty(QString, error, READ, NOTIFY = changed)]
        #[qproperty(bool, busy, READ, NOTIFY = changed)]
        #[qproperty(bool, restoring, READ, NOTIFY = changed)]
        #[qproperty(bool, session_checked, cxx_name = "sessionChecked", READ, NOTIFY = changed)]
        #[qproperty(bool, logged_in, cxx_name = "loggedIn", READ, NOTIFY = changed)]
        #[qproperty(bool, session_expired, cxx_name = "sessionExpired", READ, NOTIFY = changed)]
        #[qproperty(QString, username, READ, NOTIFY = changed)]
        #[qproperty(QString, nickname, READ, NOTIFY = changed)]
        #[qproperty(QString, avatar, READ, NOTIFY = changed)]
        #[qproperty(bool, auth_available, cxx_name = "authAvailable", READ, NOTIFY = changed)]
        #[qproperty(QString, oauth_url, cxx_name = "oauthUrl", READ, NOTIFY = changed)]
        #[qproperty(QString, search_json, cxx_name = "searchJson", READ, NOTIFY = changed)]
        #[qproperty(i32, search_total, cxx_name = "searchTotal", READ, NOTIFY = changed)]
        #[qproperty(i32, search_offset, cxx_name = "searchOffset", READ, NOTIFY = changed)]
        #[qproperty(bool, search_has_more, cxx_name = "searchHasMore", READ, NOTIFY = changed)]
        #[qproperty(QString, search_sort, cxx_name = "searchSort", READ, NOTIFY = changed)]
        #[qproperty(QString, search_history_json, cxx_name = "searchHistoryJson", READ, NOTIFY = changed)]
        #[qproperty(bool, search_busy, cxx_name = "searchBusy", READ, NOTIFY = changed)]
        #[qproperty(QString, browse_json, cxx_name = "browseJson", READ, NOTIFY = changed)]
        #[qproperty(i32, browse_total, cxx_name = "browseTotal", READ, NOTIFY = changed)]
        #[qproperty(i32, browse_offset, cxx_name = "browseOffset", READ, NOTIFY = changed)]
        #[qproperty(bool, browse_has_more, cxx_name = "browseHasMore", READ, NOTIFY = changed)]
        #[qproperty(bool, browse_busy, cxx_name = "browseBusy", READ, NOTIFY = changed)]
        #[qproperty(QString, browse_error, cxx_name = "browseError", READ, NOTIFY = changed)]
        #[qproperty(QString, explore_json, cxx_name = "exploreJson", READ, NOTIFY = changed)]
        #[qproperty(bool, explore_busy, cxx_name = "exploreBusy", READ, NOTIFY = changed)]
        #[qproperty(bool, explore_loaded, cxx_name = "exploreLoaded", READ, NOTIFY = changed)]
        #[qproperty(QString, explore_error, cxx_name = "exploreError", READ, NOTIFY = changed)]
        #[qproperty(QString, calendar_json, cxx_name = "calendarJson", READ, NOTIFY = changed)]
        #[qproperty(bool, calendar_busy, cxx_name = "calendarBusy", READ, NOTIFY = changed)]
        #[qproperty(bool, calendar_loaded, cxx_name = "calendarLoaded", READ, NOTIFY = changed)]
        #[qproperty(QString, calendar_error, cxx_name = "calendarError", READ, NOTIFY = changed)]
        #[qproperty(QString, collections_json, cxx_name = "collectionsJson", READ, NOTIFY = changed)]
        #[qproperty(i32, collections_total, cxx_name = "collectionsTotal", READ, NOTIFY = changed)]
        #[qproperty(i32, collections_offset, cxx_name = "collectionsOffset", READ, NOTIFY = changed)]
        #[qproperty(bool, collections_has_more, cxx_name = "collectionsHasMore", READ, NOTIFY = changed)]
        #[qproperty(i32, collection_type, cxx_name = "collectionType", READ, NOTIFY = changed)]
        #[qproperty(QString, subject_json, cxx_name = "subjectJson", READ, NOTIFY = changed)]
        #[qproperty(i32, subject_id, cxx_name = "subjectId", READ, NOTIFY = changed)]
        #[qproperty(QString, characters_json, cxx_name = "charactersJson", READ, NOTIFY = changed)]
        #[qproperty(i32, characters_total, cxx_name = "charactersTotal", READ, NOTIFY = changed)]
        #[qproperty(QString, relations_json, cxx_name = "relationsJson", READ, NOTIFY = changed)]
        #[qproperty(QString, recs_json, cxx_name = "recsJson", READ, NOTIFY = changed)]
        #[qproperty(bool, subject_extras_loading, cxx_name = "subjectExtrasLoading", READ, NOTIFY = changed)]
        #[qproperty(QString, episodes_json, cxx_name = "episodesJson", READ, NOTIFY = changed)]
        #[qproperty(i32, episodes_total, cxx_name = "episodesTotal", READ, NOTIFY = changed)]
        #[qproperty(i32, episodes_offset, cxx_name = "episodesOffset", READ, NOTIFY = changed)]
        #[qproperty(bool, episodes_has_more, cxx_name = "episodesHasMore", READ, NOTIFY = changed)]
        #[qproperty(bool, episodes_loading, cxx_name = "episodesLoading", READ, NOTIFY = changed)]
        #[qproperty(bool, episode_thumbs_active, cxx_name = "episodeThumbsActive", READ, NOTIFY = changed)]
        #[qproperty(QString, episode_comments_json, cxx_name = "episodeCommentsJson", READ, NOTIFY = changed)]
        #[qproperty(i32, episode_comments_episode_id, cxx_name = "episodeCommentsEpisodeId", READ, NOTIFY = changed)]
        #[qproperty(bool, episode_comments_loading, cxx_name = "episodeCommentsLoading", READ, NOTIFY = changed)]
        #[qproperty(QString, episode_comments_error, cxx_name = "episodeCommentsError", READ, NOTIFY = changed)]
        #[qproperty(QString, on_deck_json, cxx_name = "onDeckJson", READ, NOTIFY = changed)]
        #[qproperty(QString, backlog_json, cxx_name = "backlogJson", READ, NOTIFY = changed)]
        #[qproperty(bool, on_deck_loading, cxx_name = "onDeckLoading", READ, NOTIFY = changed)]
        #[qproperty(f64, on_deck_updated_at, cxx_name = "onDeckUpdatedAt", READ, NOTIFY = changed)]
        #[qproperty(QString, on_deck_error, cxx_name = "onDeckError", READ, NOTIFY = changed)]
        #[qproperty(QString, episode_states_json, cxx_name = "episodeStatesJson", READ, NOTIFY = changed)]
        #[qproperty(bool, episode_states_ready, cxx_name = "episodeStatesReady", READ, NOTIFY = changed)]
        #[qproperty(bool, episode_states_collected, cxx_name = "episodeStatesCollected", READ, NOTIFY = changed)]
        #[qproperty(i32, episode_watched_total, cxx_name = "episodeWatchedTotal", READ, NOTIFY = changed)]
        #[qproperty(i32, episode_state_pending_id, cxx_name = "episodeStatePendingId", READ, NOTIFY = changed)]
        #[qproperty(bool, episode_batch_pending, cxx_name = "episodeBatchPending", READ, NOTIFY = changed)]
        #[qproperty(i32, pending_watch_count, cxx_name = "pendingWatchCount", READ, NOTIFY = changed)]
        #[qproperty(i32, subject_collection_type, cxx_name = "subjectCollectionType", READ, NOTIFY = changed)]
        #[qproperty(i32, subject_rate, cxx_name = "subjectRate", READ, NOTIFY = changed)]
        #[qproperty(QString, subject_comment, cxx_name = "subjectComment", READ, NOTIFY = changed)]
        #[qproperty(bool, collection_pending, cxx_name = "collectionPending", READ, NOTIFY = changed)]
        #[qproperty(QString, collection_notice, cxx_name = "collectionNotice", READ, NOTIFY = changed)]
        #[qproperty(i32, moving_subject_id, cxx_name = "movingSubjectId", READ, NOTIFY = changed)]
        type Bangumi = super::BangumiRust;

        #[qsignal]
        fn changed(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "restoreSession"]
        fn restore_session(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "hydrateLocal"]
        fn hydrate_local(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "ensureSession"]
        fn ensure_session(self: Pin<&mut Self>);

        #[qinvokable]
        fn search(self: Pin<&mut Self>, keyword: QString, offset: i32);

        #[qinvokable]
        #[cxx_name = "setSearchSort"]
        fn set_search_sort(self: Pin<&mut Self>, sort: QString);

        #[qinvokable]
        #[cxx_name = "rememberSearch"]
        fn remember_search(self: Pin<&mut Self>, keyword: QString);

        #[qinvokable]
        #[cxx_name = "clearSearchHistory"]
        fn clear_search_history(self: Pin<&mut Self>);

        #[qinvokable]
        fn explore(self: Pin<&mut Self>, sections: QString);

        #[qinvokable]
        #[cxx_name = "loadCalendar"]
        fn load_calendar(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "refreshCalendar"]
        fn refresh_calendar(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "browse"]
        fn browse(
            self: Pin<&mut Self>,
            region: QString,
            kind: QString,
            tag: QString,
            year_from: i32,
            year_to: i32,
            season: i32,
            sort: QString,
            offset: i32,
        );

        #[qinvokable]
        #[cxx_name = "clearBrowseError"]
        fn clear_browse_error(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "loadCollections"]
        fn load_collections(self: Pin<&mut Self>, collection_type: i32, offset: i32);

        #[qinvokable]
        #[cxx_name = "refreshCollections"]
        fn refresh_collections_now(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "rememberCollectionType"]
        fn remember_collection_type(self: Pin<&mut Self>, collection_type: i32);

        #[qinvokable]
        #[cxx_name = "loadSubject"]
        fn load_subject(self: Pin<&mut Self>, id: i32);

        #[qinvokable]
        #[cxx_name = "loadSubjectExtras"]
        fn load_subject_extras(self: Pin<&mut Self>, id: i32);

        #[qinvokable]
        #[cxx_name = "loadEpisodes"]
        fn load_episodes(self: Pin<&mut Self>, id: i32, offset: i32);

        #[qinvokable]
        #[cxx_name = "loadEpisodeThumbnails"]
        fn load_episode_thumbnails(self: Pin<&mut Self>, id: i32);

        #[qinvokable]
        #[cxx_name = "loadEpisodeComments"]
        fn load_episode_comments(self: Pin<&mut Self>, episode_id: i32);

        #[qinvokable]
        #[cxx_name = "refreshOnDeck"]
        fn refresh_on_deck(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "toggleEpisodeWatched"]
        fn toggle_episode_watched(self: Pin<&mut Self>, episode_id: i32, watched: bool);

        #[qinvokable]
        #[cxx_name = "markEpisodeWatched"]
        fn mark_episode_watched(self: Pin<&mut Self>, subject_id: i32, episode_id: i32);

        #[qinvokable]
        #[cxx_name = "resolveEpisodeWatch"]
        fn resolve_episode_watch(
            self: Pin<&mut Self>,
            subject_id: i32,
            episode_id: i32,
            episode_type: i32,
        );

        #[qinvokable]
        #[cxx_name = "toggleLocalEpisodeWatched"]
        fn toggle_local_episode_watched(self: Pin<&mut Self>, episode_id: i32, watched: bool);

        #[qinvokable]
        #[cxx_name = "markEpisodesThroughLocal"]
        fn mark_episodes_through_local(self: Pin<&mut Self>, episode_id: i32);

        #[qinvokable]
        #[cxx_name = "markEpisodesThrough"]
        fn mark_episodes_through(self: Pin<&mut Self>, episode_id: i32);

        #[qinvokable]
        #[cxx_name = "syncPendingWatches"]
        fn sync_pending_watches(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "setSubjectCollection"]
        fn set_subject_collection(self: Pin<&mut Self>, collection_type: i32);

        #[qinvokable]
        #[cxx_name = "moveSubjectToWatched"]
        fn move_subject_to_watched(self: Pin<&mut Self>, subject_id: i32);

        #[qinvokable]
        #[cxx_name = "clearCollectionNotice"]
        fn clear_collection_notice(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "setSubjectRating"]
        fn set_subject_rating(self: Pin<&mut Self>, rate: i32);

        #[qinvokable]
        #[cxx_name = "setSubjectComment"]
        fn set_subject_comment(self: Pin<&mut Self>, comment: QString);

        #[qinvokable]
        #[cxx_name = "loginWithToken"]
        fn login_with_token(self: Pin<&mut Self>, token: QString);

        #[qinvokable]
        #[cxx_name = "startOAuth"]
        fn start_oauth(self: Pin<&mut Self>);

        #[qinvokable]
        fn logout(self: Pin<&mut Self>);

        #[qinvokable]
        fn tick(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "clearError"]
        fn clear_error(self: Pin<&mut Self>);

        #[qinvokable]
        fn shutdown(self: &Self);
    }
}

pub struct BangumiRust {
    status: QString,
    error: QString,
    busy: bool,
    busy_count: i32,
    restoring: bool,
    session_checked: bool,
    session_retry_at: Option<Instant>,
    session_retries: u8,
    optimistic: bool,
    logged_in: bool,
    session_expired: bool,
    username: QString,
    nickname: QString,
    avatar: QString,
    auth_available: bool,
    disable_auth: bool,
    oauth_url: QString,
    search_json: QString,
    search_total: i32,
    search_offset: i32,
    search_has_more: bool,
    search_sort: QString,
    search_keyword: String,
    search_history: crate::search_history::SearchHistory,
    search_history_json: QString,
    search_busy: bool,
    browse_json: QString,
    browse_total: i32,
    browse_offset: i32,
    browse_has_more: bool,
    browse_busy: bool,
    browse_error: QString,
    explore_json: QString,
    explore_busy: bool,
    explore_loaded: bool,
    explore_error: QString,
    explore_pending_sections: Vec<ExploreSection>,
    calendar_json: QString,
    calendar_busy: bool,
    calendar_loaded: bool,
    calendar_error: QString,
    show_nsfw: bool,
    collections_json: QString,
    collections_total: i32,
    collections_offset: i32,
    collections_has_more: bool,
    collection_type: i32,
    /// 各分类第一页最近一次成功拉到的时间，用于短 TTL 复用。
    collections_loaded_at: HashMap<i32, Instant>,
    /// 当前有效请求对应的分类；只跟踪第一页，用于避免重复请求同一分类。
    collections_in_flight: Option<i32>,
    subject_json: QString,
    subject_id: i32,
    characters_json: QString,
    characters_total: i32,
    relations_json: QString,
    recs_json: QString,
    subject_extras_loading: bool,
    subject_extras_subject_id: i32,
    subject_extras_generation: u64,
    episodes_json: QString,
    episodes_total: i32,
    episodes_offset: i32,
    episodes_has_more: bool,
    episodes_loading: bool,
    episodes_subject_id: i32,
    /// AniList 分集缩略图：集号 -> URL，只作用于本篇。
    episode_thumbs: BTreeMap<i32, String>,
    episode_thumbs_subject_id: i32,
    /// 当前条目是否拿到任何分集缩略图；为假时详情页回退紧凑网格。
    episode_thumbs_active: bool,
    episode_comments_json: QString,
    episode_comments_episode_id: i32,
    episode_comments_loading: bool,
    episode_comments_error: QString,
    on_deck_json: QString,
    backlog_json: QString,
    on_deck_loading: bool,
    on_deck_updated_at: f64,
    on_deck_error: QString,
    episode_states_json: QString,
    episode_states_ready: bool,
    episode_states_collected: bool,
    /// 当前已看状态是否来自本地快照（还没跟服务端核对）。
    episode_states_hydrated: bool,
    episode_watched_total: i32,
    episode_state_pending_id: i32,
    episode_state_previous: i32,
    episode_batch_pending: bool,
    episode_batch_previous: Vec<(i32, i32)>,
    pending_watch_count: i32,
    subject_collection_type: i32,
    subject_rate: i32,
    subject_comment: QString,
    collection_pending: bool,
    collection_previous_type: i32,
    collection_previous_rate: i32,
    collection_previous_comment: QString,
    collection_notice: QString,
    moving_subject_id: i32,
    move_generation: u64,
    events: Arc<Mutex<Vec<Event>>>,
    worker: OnceLock<Sender<Command>>,
    search_generation: u64,
    browse_generation: u64,
    explore_generation: u64,
    calendar_generation: u64,
    collections_generation: u64,
    subject_generation: u64,
    episodes_generation: u64,
    episode_thumbs_generation: u64,
    episode_comments_generation: u64,
    on_deck_generation: u64,
    episode_states_generation: u64,
    search_items: Vec<SubjectCard>,
    browse_items: Vec<SubjectCard>,
    collection_items: Vec<CollectionCard>,
    subject_view: Option<SubjectView>,
    episode_items: Vec<EpisodeItem>,
    episode_states: BTreeMap<i32, i32>,
    pending_watches: Vec<PendingEpisodeWatch>,
    /// 未收藏时先记在本机的已看，用户收藏后上传。
    local_watches: Vec<LocalEpisodeWatch>,
    local_upload_pending: HashSet<i32>,
    /// 上传被服务端永久拒绝的条目，等用户有新动作再重试。
    local_upload_blocked: HashSet<i32>,
    pending_syncing: bool,
    pending_sync_at: Option<Instant>,
    pending_backoff: u64,
    snapshot: SnapshotStore,
}

impl Default for BangumiRust {
    fn default() -> Self {
        let events = Arc::new(Mutex::new(Vec::new()));
        let search_history = crate::search_history::SearchHistory::new();
        let search_history_json = QString::from(search_history.json().as_str());
        let auth_available = std::env::var("MOCHI_BANGUMI_CLIENT_ID")
            .ok()
            .is_some_and(|value| !value.trim().is_empty())
            && std::env::var("MOCHI_BANGUMI_CLIENT_SECRET")
                .ok()
                .is_some_and(|value| !value.trim().is_empty());
        let disable_auth = std::env::var_os("MOCHI_BANGUMI_DISABLE_AUTH").is_some();
        let snapshot_store = SnapshotStore::new();
        let pending_watches = snapshot_store.load_pending_watches();
        let local_watches = snapshot_store.load_local_watches();
        let snapshot = if disable_auth {
            None
        } else {
            snapshot_store.load()
        };
        let has_snapshot = snapshot.is_some();
        let mut selected_type = snapshot
            .as_ref()
            .map(|snapshot| snapshot.collection_type)
            .unwrap_or(3);
        if !(0..=5).contains(&selected_type) {
            selected_type = 3;
        }
        let cached = if has_snapshot {
            snapshot_store.load_collections(selected_type)
        } else {
            None
        };
        let cached_on_deck = if has_snapshot {
            snapshot_store.load_on_deck()
        } else {
            None
        };
        let cached_backlog = if has_snapshot {
            snapshot_store.load_backlog()
        } else {
            None
        };
        let show_nsfw = crate::settings::show_nsfw();
        let explore_json = explore_snapshot_json(&snapshot_store, show_nsfw);
        let (on_deck_json, on_deck_updated_at) = cached_on_deck
            .map(|snapshot| (snapshot.items_json, snapshot.updated_at as f64))
            .unwrap_or_else(|| ("[]".to_owned(), 0.0));
        let backlog_json = cached_backlog
            .map(|snapshot| snapshot.items_json)
            .unwrap_or_else(|| "[]".to_owned());
        let SessionSnapshot {
            username,
            nickname,
            avatar,
            ..
        } = snapshot.unwrap_or_default();
        let pending_watch_count = if username.trim().is_empty() {
            0
        } else {
            pending_watches
                .iter()
                .filter(|item| item.username == username)
                .count() as i32
        };
        let (collections_json, collections_total) = cached
            .map(|cached| (cached.collections_json, cached.collections_total))
            .unwrap_or_else(|| ("[]".to_owned(), 0));
        Self {
            status: QString::from(if has_snapshot {
                "本地缓存 · 未校验登录"
            } else {
                "未登录"
            }),
            error: QString::default(),
            busy: false,
            busy_count: 0,
            restoring: false,
            session_checked: false,
            session_retry_at: None,
            session_retries: 0,
            optimistic: has_snapshot,
            logged_in: has_snapshot,
            session_expired: false,
            username: QString::from(username.as_str()),
            nickname: QString::from(nickname.as_str()),
            avatar: QString::from(avatar.as_str()),
            auth_available: auth_available && !disable_auth,
            disable_auth,
            oauth_url: QString::default(),
            search_json: QString::from("[]"),
            search_total: 0,
            search_offset: 0,
            search_has_more: false,
            search_sort: QString::from("match"),
            search_keyword: String::new(),
            search_history,
            search_history_json,
            search_busy: false,
            browse_json: QString::from("[]"),
            browse_total: 0,
            browse_offset: 0,
            browse_has_more: false,
            browse_busy: false,
            browse_error: QString::default(),
            explore_json,
            explore_busy: false,
            explore_loaded: false,
            explore_error: QString::default(),
            explore_pending_sections: Vec::new(),
            calendar_json: QString::from("[]"),
            calendar_busy: false,
            calendar_loaded: false,
            calendar_error: QString::default(),
            show_nsfw,
            collections_json: QString::from(collections_json.as_str()),
            collections_total,
            collections_offset: 0,
            collections_has_more: false,
            collection_type: selected_type,
            collections_loaded_at: HashMap::new(),
            collections_in_flight: None,
            subject_json: QString::from("null"),
            subject_id: 0,
            characters_json: QString::from("[]"),
            characters_total: 0,
            relations_json: QString::from("[]"),
            recs_json: QString::from("[]"),
            subject_extras_loading: false,
            subject_extras_subject_id: 0,
            subject_extras_generation: 0,
            episodes_json: QString::from("[]"),
            episodes_total: 0,
            episodes_offset: 0,
            episodes_has_more: false,
            episodes_loading: false,
            episodes_subject_id: 0,
            episode_thumbs: BTreeMap::new(),
            episode_thumbs_subject_id: 0,
            episode_thumbs_active: false,
            episode_comments_json: QString::from("[]"),
            episode_comments_episode_id: 0,
            episode_comments_loading: false,
            episode_comments_error: QString::default(),
            on_deck_json: QString::from(on_deck_json.as_str()),
            backlog_json: QString::from(backlog_json.as_str()),
            on_deck_loading: false,
            on_deck_updated_at,
            on_deck_error: QString::default(),
            episode_states_json: QString::from("{}"),
            episode_states_ready: false,
            episode_states_collected: false,
            episode_states_hydrated: false,
            episode_watched_total: 0,
            episode_state_pending_id: 0,
            episode_state_previous: 0,
            episode_batch_pending: false,
            episode_batch_previous: Vec::new(),
            pending_watch_count,
            subject_collection_type: 0,
            subject_rate: 0,
            subject_comment: QString::default(),
            collection_pending: false,
            collection_previous_type: 0,
            collection_previous_rate: 0,
            collection_previous_comment: QString::default(),
            collection_notice: QString::default(),
            moving_subject_id: 0,
            move_generation: 0,
            events,
            worker: OnceLock::new(),
            search_generation: 0,
            browse_generation: 0,
            explore_generation: 0,
            calendar_generation: 0,
            collections_generation: 0,
            subject_generation: 0,
            episodes_generation: 0,
            episode_thumbs_generation: 0,
            episode_comments_generation: 0,
            on_deck_generation: 0,
            episode_states_generation: 0,
            search_items: Vec::new(),
            browse_items: Vec::new(),
            collection_items: serde_json::from_str(&collections_json).unwrap_or_default(),
            subject_view: None,
            episode_items: Vec::new(),
            episode_states: BTreeMap::new(),
            pending_watches,
            local_watches,
            local_upload_pending: HashSet::new(),
            local_upload_blocked: HashSet::new(),
            pending_syncing: false,
            pending_sync_at: None,
            pending_backoff: PENDING_SYNC_BACKOFF_START,
            snapshot: snapshot_store,
        }
    }
}

impl BangumiRust {
    /// 首次需要发送命令时才启动后台线程。
    fn sender(&self) -> Sender<Command> {
        self.worker
            .get_or_init(|| worker::spawn(Arc::clone(&self.events)))
            .clone()
    }

    fn enqueue(&mut self, command: Command) {
        self.busy_count = self.busy_count.saturating_add(1);
        self.busy = true;
        if self.sender().send(command).is_err() {
            self.busy_count = self.busy_count.saturating_sub(1);
            self.busy = self.busy_count > 0;
            self.error = QString::from("Bangumi 后台服务已停止");
        }
    }

    fn finish_one(&mut self) {
        self.busy_count = self.busy_count.saturating_sub(1);
        self.busy = self.busy_count > 0;
    }

    fn start_next_explore(&mut self) {
        if self.explore_pending_sections.is_empty() {
            self.explore_busy = false;
            return;
        }
        let sections = std::mem::take(&mut self.explore_pending_sections);
        self.explore_busy = true;
        self.explore_error = QString::default();
        self.enqueue(Command::Explore {
            generation: self.explore_generation,
            sections,
        });
    }

    fn request_calendar(&mut self, force: bool) {
        if self.calendar_busy {
            return;
        }
        self.calendar_generation = self.calendar_generation.wrapping_add(1);
        let generation = self.calendar_generation;
        self.calendar_busy = true;
        self.calendar_error = QString::default();
        self.enqueue(Command::Calendar { generation, force });
    }

    /// 切到条目时先用本地缓存填充角色 / 关联 / 推荐，避免等待网络回包。
    fn hydrate_subject_extras(&mut self, id: i32) {
        let extras = self.snapshot.load_subject_extras(id);
        if let Some(page) = extras.characters {
            self.characters_total = page.total.max(page.data.len() as i32);
            self.characters_json = json_qstring(&page.data);
        } else {
            self.characters_total = 0;
            self.characters_json = QString::from("[]");
        }
        self.relations_json = match extras.relations {
            Some(items) => json_qstring(&items),
            None => QString::from("[]"),
        };
        self.recs_json = match extras.recs {
            Some(items) => json_qstring(&items),
            None => QString::from("[]"),
        };
    }

    fn merge_search_page(&mut self, items: Vec<SubjectCard>, offset: i32, total: i32) {
        let cursor = merge_page(
            &mut self.search_items,
            items,
            offset,
            total,
            |left, right| left.id == right.id,
        );
        self.search_json = json_qstring(&self.search_items);
        self.search_total = cursor.total;
        self.search_offset = cursor.offset;
        self.search_has_more = cursor.has_more;
    }

    fn merge_browse_page(&mut self, items: Vec<SubjectCard>, offset: i32, total: i32) {
        let cursor = merge_page(
            &mut self.browse_items,
            items,
            offset,
            total,
            |left, right| left.id == right.id,
        );
        self.browse_json = json_qstring(&self.browse_items);
        self.browse_total = cursor.total;
        self.browse_offset = cursor.offset;
        self.browse_has_more = cursor.has_more;
    }

    fn collections_loaded_recently(&self, collection_type: i32) -> bool {
        self.collections_loaded_at
            .get(&collection_type)
            .is_some_and(|loaded_at| loaded_at.elapsed() < COLLECTIONS_TTL)
    }

    fn invalidate_collections_cache(&mut self) {
        self.collections_loaded_at.clear();
        if self.collections_in_flight.take().is_some() {
            self.collections_generation = self.collections_generation.wrapping_add(1);
        }
    }

    fn request_collections_page(&mut self, collection_type: i32, offset: i32) {
        self.collections_generation = self.collections_generation.wrapping_add(1);
        let generation = self.collections_generation;
        self.collections_in_flight = (offset == 0).then_some(collection_type);
        self.enqueue(Command::Collections {
            collection_type,
            offset,
            generation,
        });
    }

    fn merge_collection_page(&mut self, items: Vec<CollectionCard>, offset: i32, total: i32) {
        let items = items
            .into_iter()
            .map(|mut item| {
                let delta = self.pending_progress_delta(item.subject.id);
                if delta != 0 {
                    item.ep_status = (item.ep_status + delta).max(0);
                }
                item
            })
            .collect::<Vec<_>>();
        let cursor = merge_page(
            &mut self.collection_items,
            items,
            offset,
            total,
            |left, right| left.subject.id == right.subject.id,
        );
        self.collections_json = json_qstring(&self.collection_items);
        self.collections_total = cursor.total;
        self.collections_offset = cursor.offset;
        self.collections_has_more = cursor.has_more;
        if offset == 0 {
            self.persist_collections();
        }
    }

    fn merge_episode_page(&mut self, items: Vec<EpisodeItem>, offset: i32, total: i32) {
        let cursor = merge_page(
            &mut self.episode_items,
            items,
            offset,
            total,
            |left, right| left.id == right.id,
        );
        self.apply_episode_thumbnails();
        self.episodes_total = cursor.total;
        self.episodes_offset = cursor.offset;
        self.episodes_has_more = cursor.has_more;
    }

    /// 把已拿到的 AniList 缩略图按集号挂到本篇剧集上，并重新序列化。
    fn apply_episode_thumbnails(&mut self) {
        let thumbs = &self.episode_thumbs;
        for item in &mut self.episode_items {
            item.thumbnail = if item.ep_type == 0 {
                thumbs
                    .get(&(item.ep.round() as i32))
                    .cloned()
                    .unwrap_or_default()
            } else {
                String::new()
            };
        }
        self.episodes_json = json_qstring(&self.episode_items);
    }

    fn start_session_check(&mut self) {
        self.restoring = true;
        self.error = QString::default();
        self.status = QString::from(if self.logged_in {
            "正在验证登录…"
        } else {
            "正在恢复登录…"
        });
        self.enqueue(Command::RestoreSession);
    }

    fn clear_episode_states(&mut self) {
        self.episode_states.clear();
        self.episode_states_json = QString::from("{}");
        self.episode_states_ready = false;
        self.episode_states_collected = false;
        self.episode_states_hydrated = false;
        self.episode_watched_total = 0;
        self.episode_state_pending_id = 0;
        self.episode_state_previous = 0;
    }

    fn clear_subject_collection(&mut self) {
        self.subject_collection_type = 0;
        self.subject_rate = 0;
        self.collection_pending = false;
        self.collection_previous_type = 0;
        self.collection_previous_rate = 0;
    }

    fn reload_episode_states(&mut self) {
        if self.subject_id <= 0 {
            self.clear_episode_states();
            return;
        }
        if !self.hydrate_episode_states() {
            self.clear_episode_states();
        }
        self.episode_states_generation = self.episode_states_generation.wrapping_add(1);
        let generation = self.episode_states_generation;
        self.enqueue(Command::EpisodeStates {
            id: self.subject_id,
            generation,
        });
    }

    /// 先用本地快照铺上已看状态，避免瓦片先全亮再跳变。
    ///
    /// 快照过期也照用：Bangumi 不可用时至少能看到上次拉到的已看，
    /// 等网络结果回来再整体覆盖。返回是否铺上了快照。
    fn hydrate_episode_states(&mut self) -> bool {
        let username = self.username.to_string();
        if username.trim().is_empty() || self.subject_id <= 0 {
            return false;
        }
        let has_pending = self.has_pending_for_subject(self.subject_id);
        let Some(cached) = self
            .snapshot
            .load_episode_states(&username, self.subject_id)
        else {
            return false;
        };
        let cached = cached.data;
        self.episode_states = cached
            .states
            .into_iter()
            .filter(|(_, state)| *state != 0)
            .collect();
        self.episode_watched_total = cached.watched_total;
        self.episode_states_collected = cached.collected;
        self.episode_states_ready = cached.collected;
        self.episode_states_hydrated = true;
        if has_pending {
            self.episode_watched_total =
                self.overlay_pending_states(self.subject_id, self.episode_watched_total);
        }
        self.episode_watched_total =
            self.overlay_local_states(self.subject_id, self.episode_watched_total);
        self.episode_states_json = json_object_qstring(&self.episode_states);
        true
    }

    fn persist_episode_states(&self) {
        if self.subject_id <= 0 {
            return;
        }
        let username = self.username.to_string();
        if username.trim().is_empty() {
            return;
        }
        let snapshot = EpisodeStatesSnapshot {
            collected: self.episode_states_collected,
            watched_total: self.episode_watched_total,
            states: self.episode_states.clone(),
        };
        let _ = self
            .snapshot
            .save_episode_states(&username, self.subject_id, &snapshot);
    }

    fn pending_for_current_user(&self) -> Vec<PendingEpisodeWatch> {
        let username = self.username.to_string();
        if username.trim().is_empty() {
            return Vec::new();
        }
        self.pending_watches
            .iter()
            .filter(|item| item.username == username)
            .cloned()
            .collect()
    }

    fn has_pending_for_current_user(&self) -> bool {
        self.pending_count_for_current_user() > 0
    }

    fn has_pending_for_subject(&self, subject_id: i32) -> bool {
        let username = self.username.to_string();
        !username.trim().is_empty()
            && self
                .pending_watches
                .iter()
                .any(|item| item.username == username && item.subject_id == subject_id)
    }

    fn pending_count_for_current_user(&self) -> usize {
        let username = self.username.to_string();
        if username.trim().is_empty() {
            return 0;
        }
        self.pending_watches
            .iter()
            .filter(|item| item.username == username)
            .count()
    }

    fn local_watches_for_subject(&self, subject_id: i32) -> Vec<LocalEpisodeWatch> {
        let username = self.username.to_string();
        if username.trim().is_empty() || subject_id <= 0 {
            return Vec::new();
        }
        self.local_watches
            .iter()
            .filter(|item| item.username == username && item.subject_id == subject_id)
            .cloned()
            .collect()
    }

    fn has_local_watches_for(&self, subject_id: i32) -> bool {
        let username = self.username.to_string();
        if username.trim().is_empty() {
            return false;
        }
        self.local_watches
            .iter()
            .any(|item| item.username == username && item.subject_id == subject_id)
    }

    fn persist_local_watches(&mut self) {
        let _ = self.snapshot.save_local_watches(&self.local_watches);
    }

    fn store_local_watch(&mut self, subject_id: i32, episode_id: i32, is_main: bool) -> bool {
        let username = self.username.to_string();
        if username.trim().is_empty() || subject_id <= 0 || episode_id <= 0 {
            return false;
        }
        upsert_local_watch(
            &mut self.local_watches,
            LocalEpisodeWatch {
                username,
                subject_id,
                episode_id,
                is_main,
            },
        );
        self.local_upload_blocked.remove(&subject_id);
        self.persist_local_watches();
        true
    }

    fn drop_local_watch(&mut self, subject_id: i32, episode_id: i32) -> bool {
        let username = self.username.to_string();
        if username.trim().is_empty() {
            return false;
        }
        let removed =
            remove_local_watch(&mut self.local_watches, &username, subject_id, episode_id);
        if removed {
            self.persist_local_watches();
        }
        removed
    }

    fn cancel_pending_watch(&mut self, subject_id: i32, episode_id: i32) -> bool {
        let username = self.username.to_string();
        if username.trim().is_empty() {
            return false;
        }
        let before = self.pending_watches.len();
        self.pending_watches.retain(|item| {
            !(item.username == username
                && item.subject_id == subject_id
                && item.episode_id == episode_id)
        });
        let changed = self.pending_watches.len() != before;
        if changed {
            self.persist_pending_watches();
        }
        changed
    }

    /// 把本机已看叠到服务端状态上；服务端已经看过的集不重复计数。
    fn overlay_local_states(&mut self, subject_id: i32, mut total: i32) -> i32 {
        for item in self.local_watches_for_subject(subject_id) {
            if self
                .episode_states
                .get(&item.episode_id)
                .copied()
                .unwrap_or(0)
                == 2
            {
                continue;
            }
            self.episode_states.insert(item.episode_id, 2);
            if item.is_main {
                total += 1;
            }
        }
        total.max(0)
    }

    /// 当前页显示一集本机已看。
    fn mark_local_ui(&mut self, subject_id: i32, episode_id: i32, is_main: bool) {
        if subject_id != self.subject_id {
            return;
        }
        if self.episode_states.get(&episode_id).copied().unwrap_or(0) != 2 {
            self.episode_states.insert(episode_id, 2);
            if is_main {
                self.episode_watched_total += 1;
            }
        }
        self.episode_states_json = json_object_qstring(&self.episode_states);
        self.persist_episode_states();
    }

    fn start_local_upload(&mut self, subject_id: i32) -> bool {
        if self.local_upload_blocked.contains(&subject_id) {
            return false;
        }
        if !self.local_upload_pending.insert(subject_id) {
            return false;
        }
        let episode_ids = self
            .local_watches_for_subject(subject_id)
            .into_iter()
            .map(|item| item.episode_id)
            .collect::<Vec<_>>();
        if episode_ids.is_empty() {
            self.local_upload_pending.remove(&subject_id);
            return false;
        }
        self.status = QString::from(format!("正在上传 {} 集本机已看…", episode_ids.len()).as_str());
        self.enqueue(Command::UploadLocalWatches {
            id: subject_id,
            episode_ids,
        });
        true
    }

    /// 服务端列表还没包含的集数变化，用来把番剧库进度条对齐到本机乐观状态。
    fn pending_progress_delta(&self, subject_id: i32) -> i32 {
        let username = self.username.to_string();
        if username.trim().is_empty() {
            return 0;
        }
        self.pending_watches
            .iter()
            .filter(|item| {
                item.username == username && item.subject_id == subject_id && item.is_main
            })
            .map(|item| item.progress_delta())
            .sum()
    }

    fn persist_pending_watches(&mut self) {
        let _ = self.snapshot.save_pending_watches(&self.pending_watches);
        self.pending_watch_count = self.pending_count_for_current_user() as i32;
    }

    fn persist_collections(&self) {
        let _ = self.snapshot.save_collections(&CollectionSnapshot {
            collection_type: self.collection_type,
            collections_json: self.collections_json.to_string(),
            collections_total: self.collections_total,
        });
    }

    /// 把失败的状态改动排进持久化队列，同一集只保留最新意图。
    fn queue_pending_watch(
        &mut self,
        subject_id: i32,
        episode_id: i32,
        watched: bool,
        is_main: bool,
        previous: i32,
        episode_type: i32,
        ensure_collection: bool,
    ) -> bool {
        let queued = self.upsert_pending_watch(
            subject_id,
            episode_id,
            watched,
            is_main,
            previous,
            episode_type,
            ensure_collection,
        );
        if queued {
            self.persist_pending_watches();
            self.defer_pending_sync();
        }
        queued
    }

    /// 正片判断：当前页有剧集列表时按 ep_type，其他条目按正片处理。
    fn episode_is_main(&self, subject_id: i32, episode_id: i32) -> bool {
        if subject_id != self.subject_id || self.episode_items.is_empty() {
            return true;
        }
        self.episode_items
            .iter()
            .any(|item| item.id == episode_id && item.ep_type == 0)
    }

    fn queue_pending_watches(
        &mut self,
        subject_id: i32,
        previous: &[(i32, i32)],
        watched: bool,
    ) -> bool {
        let mut changed = false;
        for (episode_id, state) in previous {
            changed |=
                self.upsert_pending_watch(subject_id, *episode_id, watched, true, *state, 0, false);
        }
        if changed {
            self.persist_pending_watches();
            self.defer_pending_sync();
        }
        changed
    }

    fn defer_pending_sync(&mut self) {
        if self.pending_sync_at.is_none() {
            self.pending_sync_at = Some(Instant::now() + Duration::from_secs(self.pending_backoff));
        }
    }

    fn upsert_pending_watch(
        &mut self,
        subject_id: i32,
        episode_id: i32,
        watched: bool,
        is_main: bool,
        previous: i32,
        episode_type: i32,
        ensure_collection: bool,
    ) -> bool {
        let username = self.username.to_string();
        if username.trim().is_empty() || subject_id <= 0 || episode_id <= 0 {
            return false;
        }
        upsert_pending_watch(
            &mut self.pending_watches,
            PendingEpisodeWatch {
                username,
                subject_id,
                episode_id,
                watched,
                previous,
                is_main,
                episode_type,
                ensure_collection,
            },
        );
        true
    }

    /// 把待同步改动叠到当前状态上，并同步修正已看总数。
    fn overlay_pending_states(&mut self, subject_id: i32, mut total: i32) -> i32 {
        let username = self.username.to_string();
        if username.trim().is_empty() {
            return total;
        }
        let pending = self
            .pending_watches
            .iter()
            .filter(|item| item.username == username && item.subject_id == subject_id)
            .cloned()
            .collect::<Vec<_>>();
        for item in pending {
            let desired = if item.watched { 2 } else { 0 };
            let previous = self
                .episode_states
                .get(&item.episode_id)
                .copied()
                .unwrap_or(0);
            if previous == desired {
                continue;
            }
            if item.watched {
                self.episode_states.insert(item.episode_id, 2);
            } else {
                self.episode_states.remove(&item.episode_id);
            }
            if item.is_main {
                total += watch_progress_delta(item.watched, previous);
            }
        }
        total.max(0)
    }

    /// 在线提交成功后清掉同一条目的旧排队记录。
    fn resolve_pending_watch(&mut self, subject_id: i32, episode_id: i32) {
        let username = self.username.to_string();
        let before = self.pending_watches.len();
        self.pending_watches.retain(|item| {
            !(item.username == username
                && item.subject_id == subject_id
                && item.episode_id == episode_id)
        });
        if self.pending_watches.len() != before {
            self.persist_pending_watches();
        }
    }

    fn resolve_pending_watches(&mut self, subject_id: i32, episode_ids: &[i32]) {
        let username = self.username.to_string();
        let before = self.pending_watches.len();
        self.pending_watches.retain(|item| {
            !(item.username == username
                && item.subject_id == subject_id
                && episode_ids.contains(&item.episode_id))
        });
        if self.pending_watches.len() != before {
            self.persist_pending_watches();
        }
    }

    /// 重放结果只移除仍然匹配当前意图的条目，避免覆盖用户刚做出的新操作。
    fn take_replayed_watch(&mut self, item: &PendingEpisodeWatch) -> bool {
        let Some(index) = self.pending_watches.iter().position(|pending| {
            pending.username == item.username
                && pending.subject_id == item.subject_id
                && pending.episode_id == item.episode_id
        }) else {
            return false;
        };
        if self.pending_watches[index].watched != item.watched {
            return false;
        }
        self.pending_watches.remove(index);
        true
    }

    fn apply_synced_watch(&mut self, item: &PendingEpisodeWatch) {
        if item.subject_id != self.subject_id || !self.episode_states_ready {
            return;
        }
        let desired = if item.watched { 2 } else { 0 };
        let previous = self
            .episode_states
            .get(&item.episode_id)
            .copied()
            .unwrap_or(0);
        if previous == desired {
            return;
        }
        if item.watched {
            self.episode_states.insert(item.episode_id, 2);
        } else {
            self.episode_states.remove(&item.episode_id);
        }
        self.episode_states_json = json_object_qstring(&self.episode_states);
        let delta = if item.watched && previous != 2 {
            1
        } else if !item.watched && previous == 2 {
            -1
        } else {
            0
        };
        if delta != 0 && item.is_main {
            self.update_collection_progress(item.subject_id, delta);
            self.episode_watched_total = (self.episode_watched_total + delta).max(0);
        }
        self.persist_episode_states();
    }

    /// 服务端永久拒绝后，把本地的乐观状态退回入队前的基线。
    fn rollback_pending_watch(&mut self, item: &PendingEpisodeWatch) {
        if item.subject_id != self.subject_id || !self.episode_states_ready {
            return;
        }
        if item.previous == 0 {
            self.episode_states.remove(&item.episode_id);
        } else {
            self.episode_states.insert(item.episode_id, item.previous);
        }
        self.episode_states_json = json_object_qstring(&self.episode_states);
        if item.is_main {
            let delta = item.progress_delta();
            self.episode_watched_total = (self.episode_watched_total - delta).max(0);
        }
        self.persist_episode_states();
    }

    fn start_pending_sync(&mut self) {
        let items = self.pending_for_current_user();
        if items.is_empty() {
            self.pending_sync_at = None;
            return;
        }
        self.pending_syncing = true;
        self.pending_sync_at = None;
        self.enqueue(Command::ReplayEpisodeWatches { items });
    }

    fn finish_pending_sync(
        &mut self,
        results: Vec<PendingWatchResult>,
        error: Option<String>,
    ) -> usize {
        self.pending_syncing = false;
        let mut retry = false;
        let mut synced = 0usize;
        let mut changed = false;
        let mut ensured_current = false;
        for result in results {
            match result.outcome {
                PendingWatchOutcome::Synced => {
                    if self.take_replayed_watch(&result.item) {
                        changed = true;
                        synced += 1;
                        self.apply_synced_watch(&result.item);
                        self.drop_local_watch(result.item.subject_id, result.item.episode_id);
                        if result.item.ensure_collection
                            && result.item.subject_id == self.subject_id
                        {
                            ensured_current = true;
                        }
                    }
                }
                PendingWatchOutcome::Retry => retry = true,
                PendingWatchOutcome::LocalOnly => {
                    if self.take_replayed_watch(&result.item) {
                        changed = true;
                        self.store_local_watch(
                            result.item.subject_id,
                            result.item.episode_id,
                            result.item.is_main,
                        );
                        self.mark_local_ui(
                            result.item.subject_id,
                            result.item.episode_id,
                            result.item.is_main,
                        );
                    }
                }
                PendingWatchOutcome::Rejected => {
                    if self.take_replayed_watch(&result.item) {
                        changed = true;
                        if result.item.ensure_collection {
                            // 服务端拒绝写条目进度：保留本机记录，用户收藏后还能上传。
                            self.store_local_watch(
                                result.item.subject_id,
                                result.item.episode_id,
                                result.item.is_main,
                            );
                            self.mark_local_ui(
                                result.item.subject_id,
                                result.item.episode_id,
                                result.item.is_main,
                            );
                        } else {
                            let delta = result.item.progress_delta();
                            self.rollback_pending_watch(&result.item);
                            if result.item.is_main && delta != 0 {
                                self.update_collection_progress(result.item.subject_id, -delta);
                            }
                        }
                    }
                    if let Some(message) = result.error {
                        eprintln!("[mocchi] 放弃同步观看进度：{message}");
                    }
                }
            }
        }
        if changed {
            self.persist_pending_watches();
        }
        if retry {
            self.pending_backoff = (self.pending_backoff * 2).min(PENDING_SYNC_BACKOFF_MAX);
            self.pending_sync_at = Some(Instant::now() + Duration::from_secs(self.pending_backoff));
            if self.logged_in {
                let pending = self.pending_count_for_current_user();
                self.status =
                    QString::from(format!("{pending} 条观看进度待网络恢复后同步").as_str());
            }
            if let Some(message) = error {
                eprintln!("[mocchi] 观看进度暂未同步：{message}");
            }
        } else {
            self.pending_backoff = PENDING_SYNC_BACKOFF_START;
            if synced > 0 {
                self.status = QString::from(format!("已同步 {synced} 条观看进度").as_str());
                self.refresh_collections();
            }
            if self.has_pending_for_current_user() {
                self.pending_sync_at =
                    Some(Instant::now() + Duration::from_secs(PENDING_SYNC_BACKOFF_START));
            }
        }
        if ensured_current {
            // 补收藏后原来「未收藏」的快照已过期，重新拉一次已看状态。
            self.reload_episode_states();
        }
        synced
    }

    fn refresh_collections(&mut self) {
        if !self.logged_in {
            return;
        }
        self.invalidate_collections_cache();
        self.collections_offset = 0;
        self.collections_has_more = false;
        let collection_type = self.collection_type;
        self.request_collections_page(collection_type, 0);
    }

    fn update_collection_progress(&mut self, subject_id: i32, delta: i32) {
        self.invalidate_collections_cache();
        if let Some(item) = self
            .collection_items
            .iter_mut()
            .find(|item| item.subject.id == subject_id)
        {
            item.ep_status = (item.ep_status + delta).max(0);
            self.collections_json = json_qstring(&self.collection_items);
            self.persist_collections();
        }
        self.update_on_deck_progress(subject_id, delta);
    }

    /// 首页待看卡片的已看数和剩余集数也叠上乐观增量。
    fn update_on_deck_progress(&mut self, subject_id: i32, delta: i32) {
        if delta == 0 {
            return;
        }
        let text = self.on_deck_json.to_string();
        if let Ok(mut items) = serde_json::from_str::<Vec<OnDeckItem>>(&text) {
            if let Some(index) = items.iter().position(|item| item.subject_id == subject_id) {
                let item = &mut items[index];
                item.ep_status = (item.ep_status + delta).max(0);
                item.unwatched = (item.unwatched - delta).max(0);
                if item.unwatched <= 0 {
                    // 追平后改成 `waiting` 而不是删掉：首页只靠 `waiting` 压住
                    // 本机的旧进度卡，删掉会让残留的续播记录重新冒出来。
                    item.unwatched = 0;
                    item.kind = "waiting".to_owned();
                }
                self.on_deck_json = json_qstring(&items);
                let _ = self
                    .snapshot
                    .save_on_deck(self.on_deck_json.to_string().as_str());
            }
        }
        self.update_backlog_progress(subject_id, delta);
    }

    /// 「继续」列表的进度同样先叠本机增量；看完的留给 QML 过滤，
    /// 避免用户取消已看时条目被直接删掉。
    fn update_backlog_progress(&mut self, subject_id: i32, delta: i32) {
        let text = self.backlog_json.to_string();
        let Ok(mut items) = serde_json::from_str::<Vec<BacklogItem>>(&text) else {
            return;
        };
        let Some(item) = items.iter_mut().find(|item| item.subject_id == subject_id) else {
            return;
        };
        item.ep_status = (item.ep_status + delta).max(0);
        self.backlog_json = json_qstring(&items);
        let _ = self
            .snapshot
            .save_backlog(self.backlog_json.to_string().as_str());
    }

    /// 从「继续」的待看 / 已看完缓存里移除一个已移到「看过」的条目，
    /// 返回标题用于提示；同时把当前收藏列表里的同条目去掉。
    fn remove_completed_subject(&mut self, subject_id: i32) -> String {
        let mut title = String::new();
        if let Ok(mut items) =
            serde_json::from_str::<Vec<BacklogItem>>(self.backlog_json.to_string().as_str())
        {
            if let Some(index) = items.iter().position(|item| item.subject_id == subject_id) {
                let item = items.remove(index);
                title = [item.title, item.name_cn, item.name]
                    .into_iter()
                    .find(|value| !value.trim().is_empty())
                    .unwrap_or_default();
                self.backlog_json = json_qstring(&items);
                let _ = self
                    .snapshot
                    .save_backlog(self.backlog_json.to_string().as_str());
            }
        }
        if let Ok(mut items) =
            serde_json::from_str::<Vec<OnDeckItem>>(self.on_deck_json.to_string().as_str())
        {
            if let Some(index) = items.iter().position(|item| item.subject_id == subject_id) {
                let item = items.remove(index);
                if title.trim().is_empty() {
                    title = [item.title, item.name_cn, item.name]
                        .into_iter()
                        .find(|value| !value.trim().is_empty())
                        .unwrap_or_default();
                }
                self.on_deck_json = json_qstring(&items);
                let _ = self
                    .snapshot
                    .save_on_deck(self.on_deck_json.to_string().as_str());
            }
        }
        if let Some(index) = self
            .collection_items
            .iter()
            .position(|item| item.subject.id == subject_id)
        {
            // 「全部」和「看过」里条目仍应保留，只更新分类；其他分类（如在看）
            // 里直接移除，避免等刷新前还显示在旧分类下。
            if self.collection_type == 0 || self.collection_type == 2 {
                self.collection_items[index].collection_type = 2;
                self.collections_json = json_qstring(&self.collection_items);
            } else {
                self.collection_items.remove(index);
                self.collections_json = json_qstring(&self.collection_items);
                self.collections_total = (self.collections_total - 1).max(0);
            }
            self.persist_collections();
        }
        title
    }

    fn set_session(&mut self, view: Option<SessionView>, error: Option<String>, expired: bool) {
        self.session_expired = expired;
        let previous_user = self.username.to_string();
        if let Some(error) = error {
            self.error = QString::from(error.as_str());
        }
        if let Some(view) = view {
            self.error = QString::default();
            self.optimistic = true;
            let same_user = self.logged_in && self.username.to_string() == view.username;
            if !same_user {
                self.invalidate_collections_cache();
                self.snapshot.clear_collections();
                if !previous_user.is_empty() {
                    self.snapshot.clear_episode_states(&previous_user);
                }
                self.on_deck_json = QString::from("[]");
                self.backlog_json = QString::from("[]");
                self.on_deck_updated_at = 0.0;
                self.moving_subject_id = 0;
                self.move_generation = self.move_generation.wrapping_add(1);
                self.collection_notice = QString::default();
            }
            self.logged_in = true;
            self.username = QString::from(view.username.as_str());
            self.pending_watch_count = self.pending_count_for_current_user() as i32;
            self.nickname = QString::from(if view.nickname.trim().is_empty() {
                view.username.as_str()
            } else {
                view.nickname.as_str()
            });
            self.avatar = QString::from(view.avatar.as_str());
            self.status = QString::from("已登录");
            self.session_expired = false;
            let selected_type = self
                .snapshot
                .load()
                .map(|snapshot| snapshot.collection_type)
                .filter(|collection_type| (0..=5).contains(collection_type))
                .unwrap_or(self.collection_type);
            self.collection_type = selected_type;
            let mut snapshot = SessionSnapshot::from_view(&view);
            snapshot.nickname = self.nickname.to_string();
            snapshot.collection_type = selected_type;
            let _ = self.snapshot.save(&snapshot);
            self.pending_backoff = PENDING_SYNC_BACKOFF_START;
            if self.has_pending_for_current_user() {
                self.pending_sync_at = Some(Instant::now());
            }
            self.reload_episode_states();
        } else {
            self.snapshot.clear();
            if !previous_user.is_empty() {
                self.snapshot.clear_episode_states(&previous_user);
            }
            self.invalidate_collections_cache();
            self.optimistic = false;
            self.logged_in = false;
            self.username = QString::default();
            self.pending_watch_count = 0;
            self.nickname = QString::default();
            self.avatar = QString::default();
            self.collection_items.clear();
            self.collections_json = QString::from("[]");
            self.collections_total = 0;
            self.collections_offset = 0;
            self.collections_has_more = false;
            self.clear_episode_states();
            self.clear_subject_collection();
            self.on_deck_json = QString::from("[]");
            self.backlog_json = QString::from("[]");
            self.on_deck_loading = false;
            self.on_deck_updated_at = 0.0;
            self.on_deck_error = QString::default();
            self.moving_subject_id = 0;
            self.move_generation = self.move_generation.wrapping_add(1);
            self.collection_notice = QString::default();
            self.pending_sync_at = None;
            self.pending_backoff = PENDING_SYNC_BACKOFF_START;
            self.status = QString::from(if expired {
                "登录已过期，请重新登录"
            } else {
                "未登录"
            });
        }
    }
}

fn json_qstring<T: Serialize>(value: &T) -> QString {
    let text = serde_json::to_string(value).unwrap_or_else(|_| "[]".to_owned());
    QString::from(text.as_str())
}

fn json_object_qstring<T: Serialize>(value: &T) -> QString {
    let text = serde_json::to_string(value).unwrap_or_else(|_| "{}".to_owned());
    QString::from(text.as_str())
}

fn explore_snapshot_json(store: &SnapshotStore, show_nsfw: bool) -> QString {
    json_object_qstring(&store.load_explore(show_nsfw))
}

fn parse_explore_sections(value: &str) -> Vec<ExploreSection> {
    value
        .split(',')
        .filter_map(|key| ExploreSection::from_key(key.trim()))
        .collect()
}

impl qobject::Bangumi {
    fn notify(mut self: Pin<&mut Self>) {
        self.as_mut().changed();
    }

    /// 启动时只恢复到本地快照，不读钥匙串、不联网。
    pub fn hydrate_local(mut self: Pin<&mut Self>) {
        let mut rust = self.as_mut().rust_mut();
        rust.restoring = false;
        rust.session_retry_at = None;
        rust.status = QString::from(if rust.disable_auth {
            "未登录"
        } else if rust.logged_in {
            "本地缓存 · 未校验登录"
        } else {
            "未登录"
        });
        drop(rust);
        self.as_mut().notify();
    }

    /// 真正需要账号时（追番、详情、设置）才校验一次会话。
    pub fn ensure_session(mut self: Pin<&mut Self>) {
        let mut rust = self.as_mut().rust_mut();
        if rust.disable_auth || rust.restoring || rust.session_checked {
            drop(rust);
            return;
        }
        rust.session_retries = 0;
        rust.session_retry_at = None;
        rust.start_session_check();
        drop(rust);
        self.as_mut().notify();
    }

    pub fn restore_session(mut self: Pin<&mut Self>) {
        let mut rust = self.as_mut().rust_mut();
        if rust.disable_auth {
            rust.status = QString::from("未登录");
            rust.restoring = false;
            drop(rust);
            self.as_mut().notify();
            return;
        }
        rust.session_retries = 0;
        rust.session_retry_at = None;
        rust.start_session_check();
        drop(rust);
        self.as_mut().notify();
    }

    pub fn search(mut self: Pin<&mut Self>, keyword: QString, offset: i32) {
        let keyword = keyword.to_string();
        let mut rust = self.as_mut().rust_mut();
        rust.search_generation = rust.search_generation.wrapping_add(1);
        let generation = rust.search_generation;
        let offset = offset.max(0);
        if offset == 0 {
            rust.search_items.clear();
            rust.search_json = QString::from("[]");
        }
        rust.search_offset = offset;
        rust.search_has_more = false;
        rust.error = QString::default();
        rust.status = QString::from("正在搜索…");
        rust.search_keyword = keyword.clone();
        let sort = rust.search_sort.to_string();
        rust.search_busy = true;
        rust.enqueue(Command::Search {
            keyword,
            sort,
            offset,
            generation,
        });
        drop(rust);
        self.as_mut().notify();
    }

    pub fn set_search_sort(mut self: Pin<&mut Self>, sort: QString) {
        let sort = sort.to_string();
        if !matches!(sort.as_str(), "match" | "heat" | "rank" | "score") {
            return;
        }
        let mut rust = self.as_mut().rust_mut();
        if rust.search_sort == QString::from(sort.as_str()) {
            return;
        }
        rust.search_sort = QString::from(sort.as_str());
        let keyword = rust.search_keyword.trim().to_owned();
        if keyword.is_empty() {
            drop(rust);
            self.as_mut().notify();
            return;
        }
        rust.search_generation = rust.search_generation.wrapping_add(1);
        let generation = rust.search_generation;
        rust.search_items.clear();
        rust.search_json = QString::from("[]");
        rust.search_offset = 0;
        rust.search_has_more = false;
        rust.error = QString::default();
        rust.status = QString::from("正在搜索…");
        rust.search_busy = true;
        rust.enqueue(Command::Search {
            keyword,
            sort,
            offset: 0,
            generation,
        });
        drop(rust);
        self.as_mut().notify();
    }

    pub fn remember_search(mut self: Pin<&mut Self>, keyword: QString) {
        let keyword = keyword.to_string();
        let mut rust = self.as_mut().rust_mut();
        if rust.search_history.record(&keyword) {
            rust.search_history_json = QString::from(rust.search_history.json().as_str());
        }
        drop(rust);
        self.as_mut().notify();
    }

    pub fn clear_search_history(mut self: Pin<&mut Self>) {
        let mut rust = self.as_mut().rust_mut();
        if rust.search_history.clear() {
            rust.search_history_json = QString::from(rust.search_history.json().as_str());
        }
        drop(rust);
        self.as_mut().notify();
    }

    /// 只请求当前进入视口的分区；连续滚动时合并排队，不并发发请求。
    pub fn explore(mut self: Pin<&mut Self>, sections: QString) {
        let requested = parse_explore_sections(&sections.to_string());
        if requested.is_empty() {
            return;
        }
        let mut rust = self.as_mut().rust_mut();
        for section in requested {
            if !rust.explore_pending_sections.contains(&section) {
                rust.explore_pending_sections.push(section);
            }
        }
        if !rust.explore_busy {
            rust.start_next_explore();
        }
        drop(rust);
        self.as_mut().notify();
    }

    pub fn load_calendar(mut self: Pin<&mut Self>) {
        {
            let mut rust = self.as_mut().rust_mut();
            rust.request_calendar(false);
        }
        self.as_mut().notify();
    }

    pub fn refresh_calendar(mut self: Pin<&mut Self>) {
        {
            let mut rust = self.as_mut().rust_mut();
            rust.request_calendar(true);
        }
        self.as_mut().notify();
    }

    pub fn browse(
        mut self: Pin<&mut Self>,
        region: QString,
        kind: QString,
        tag: QString,
        year_from: i32,
        year_to: i32,
        season: i32,
        sort: QString,
        offset: i32,
    ) {
        let region = region.to_string();
        let kind = kind.to_string();
        let tag = tag.to_string();
        let sort = match sort.to_string().as_str() {
            "score" => "score".to_owned(),
            "rank" => "rank".to_owned(),
            _ => "heat".to_owned(),
        };
        let mut year_from = year_from;
        let mut year_to = year_to;
        if year_from <= 0 || year_to < year_from {
            year_from = 0;
            year_to = 0;
        }
        let mut season = season.clamp(0, 4);
        if year_from == 0 || year_from != year_to {
            season = 0;
        }
        let query = BrowseQuery {
            region: region.trim().to_owned(),
            kind: kind.trim().to_owned(),
            tag: tag.trim().to_owned(),
            year_from,
            year_to,
            season,
            sort,
        };
        let mut rust = self.as_mut().rust_mut();
        rust.browse_generation = rust.browse_generation.wrapping_add(1);
        let generation = rust.browse_generation;
        let offset = offset.max(0);
        if offset == 0 {
            rust.browse_items.clear();
            rust.browse_json = QString::from("[]");
        }
        rust.browse_offset = offset;
        rust.browse_has_more = false;
        rust.browse_error = QString::default();
        rust.browse_busy = true;
        rust.enqueue(Command::Browse {
            query,
            offset,
            generation,
        });
        drop(rust);
        self.as_mut().notify();
    }

    pub fn clear_browse_error(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().browse_error = QString::default();
        self.as_mut().notify();
    }

    pub fn load_collections(mut self: Pin<&mut Self>, collection_type: i32, offset: i32) {
        let mut rust = self.as_mut().rust_mut();
        if !rust.logged_in {
            rust.error = QString::from("请先登录 Bangumi");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        let offset = offset.max(0);
        let previous_type = rust.collection_type;
        let type_changed = collection_type != previous_type;
        if type_changed {
            rust.collection_items.clear();
            rust.collections_json = QString::from("[]");
            rust.collections_total = 0;
            rust.collections_offset = 0;
            rust.collections_has_more = false;
            if let Some(cached) = rust.snapshot.load_collections(collection_type) {
                rust.collections_json = QString::from(cached.collections_json.as_str());
                rust.collection_items =
                    serde_json::from_str(&cached.collections_json).unwrap_or_default();
                rust.collections_total = cached.collections_total;
            }
        }
        rust.collection_type = collection_type;
        if type_changed {
            rust.snapshot.select_type(collection_type);
        }
        if offset == 0 {
            let loaded_recently = rust.collections_loaded_recently(collection_type);
            let same_request_in_flight = rust.collections_in_flight == Some(collection_type);
            if loaded_recently || same_request_in_flight {
                if type_changed
                    && rust
                        .collections_in_flight
                        .is_some_and(|in_flight| in_flight != collection_type)
                {
                    // 切到已缓存的分类时不再等旧分类的在途请求，避免回包覆盖新列表。
                    rust.collections_generation = rust.collections_generation.wrapping_add(1);
                    rust.collections_in_flight = None;
                }
                if loaded_recently {
                    rust.error = QString::default();
                    rust.status = QString::from("收藏已更新");
                }
                drop(rust);
                self.as_mut().notify();
                return;
            }
            rust.collections_offset = 0;
            rust.collections_has_more = false;
        }
        rust.error = QString::default();
        rust.status = QString::from("正在读取收藏…");
        rust.request_collections_page(collection_type, offset);
        drop(rust);
        self.as_mut().notify();
    }

    pub fn refresh_collections_now(mut self: Pin<&mut Self>) {
        let mut rust = self.as_mut().rust_mut();
        if !rust.logged_in {
            rust.error = QString::from("请先登录 Bangumi");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        rust.invalidate_collections_cache();
        rust.collections_offset = 0;
        rust.collections_has_more = false;
        rust.error = QString::default();
        rust.status = QString::from("正在读取收藏…");
        let collection_type = rust.collection_type;
        rust.request_collections_page(collection_type, 0);
        drop(rust);
        self.as_mut().notify();
    }

    pub fn remember_collection_type(self: Pin<&mut Self>, collection_type: i32) {
        if (0..=5).contains(&collection_type) {
            self.rust().snapshot.select_type(collection_type);
        }
    }

    pub fn load_subject(mut self: Pin<&mut Self>, id: i32) {
        let mut rust = self.as_mut().rust_mut();
        rust.subject_generation = rust.subject_generation.wrapping_add(1);
        let generation = rust.subject_generation;
        if rust.subject_extras_subject_id != id {
            rust.subject_extras_subject_id = id;
            rust.hydrate_subject_extras(id);
            rust.subject_extras_loading = false;
            rust.subject_extras_generation = rust.subject_extras_generation.wrapping_add(1);
        }
        rust.subject_id = id;
        rust.episodes_loading = false;
        rust.clear_subject_collection();
        if let Some(view) = rust.snapshot.load_subject(id) {
            rust.subject_view = Some(view);
            rust.subject_json = json_qstring(rust.subject_view.as_ref().expect("subject view"));
            rust.status = QString::from("本地缓存 · 正在刷新…");
        } else {
            rust.subject_view = None;
            rust.subject_json = QString::from("null");
            rust.status = QString::from("正在读取详情…");
        }
        rust.error = QString::default();
        rust.enqueue(Command::Subject { id, generation });
        rust.reload_episode_states();
        drop(rust);
        self.as_mut().notify();
    }

    pub fn load_subject_extras(mut self: Pin<&mut Self>, id: i32) {
        if id <= 0 {
            return;
        }
        let mut rust = self.as_mut().rust_mut();
        if rust.subject_extras_subject_id != id {
            rust.subject_extras_subject_id = id;
            rust.hydrate_subject_extras(id);
        }
        rust.subject_extras_generation = rust.subject_extras_generation.wrapping_add(1);
        let generation = rust.subject_extras_generation;
        rust.subject_extras_loading = true;
        rust.enqueue(Command::SubjectExtras { id, generation });
        drop(rust);
        self.as_mut().notify();
    }

    pub fn load_episodes(mut self: Pin<&mut Self>, id: i32, offset: i32) {
        let mut rust = self.as_mut().rust_mut();
        rust.episodes_generation = rust.episodes_generation.wrapping_add(1);
        let generation = rust.episodes_generation;
        let offset = offset.max(0);
        // 同一部番刷新时保留上一份快照，等新数据到了再整体替换；
        // 切换条目或分页加载才清空列表。
        let same_subject = rust.episodes_subject_id == id;
        if !same_subject {
            rust.episode_items.clear();
            rust.episode_thumbs.clear();
            rust.episode_thumbs_subject_id = 0;
            rust.episode_thumbs_active = false;
            rust.episodes_json = QString::from("[]");
            rust.episodes_total = 0;
            rust.episodes_offset = 0;
            rust.episodes_has_more = false;
        }
        if offset == 0 && rust.episode_items.is_empty() {
            if let Some((items, total)) = rust.snapshot.load_episodes(id) {
                rust.episode_items = items;
                rust.episodes_json = json_qstring(&rust.episode_items);
                rust.episodes_total = total;
                rust.episodes_offset = rust.episode_items.len() as i32;
                rust.episodes_has_more = rust.episodes_offset < rust.episodes_total;
            }
        }
        rust.episodes_subject_id = id;
        if offset > 0 {
            rust.episodes_offset = offset;
            rust.episodes_has_more = false;
        }
        rust.episodes_loading = true;
        rust.error = QString::default();
        rust.status = QString::from("正在读取剧集…");
        rust.enqueue(Command::Episodes {
            id,
            offset,
            generation,
        });
        drop(rust);
        self.as_mut().notify();
    }

    pub fn load_episode_thumbnails(mut self: Pin<&mut Self>, id: i32) {
        if !EPISODE_THUMBNAILS_ENABLED {
            let mut rust = self.as_mut().rust_mut();
            rust.episode_thumbs.clear();
            rust.episode_thumbs_subject_id = 0;
            rust.episode_thumbs_active = false;
            drop(rust);
            self.as_mut().notify();
            return;
        }
        if id <= 0 {
            return;
        }
        let mut rust = self.as_mut().rust_mut();
        if rust.episode_thumbs_subject_id != id {
            rust.episode_thumbs.clear();
            rust.episode_thumbs_subject_id = id;
            rust.episode_thumbs_active = false;
        }
        rust.episode_thumbs_generation = rust.episode_thumbs_generation.wrapping_add(1);
        let generation = rust.episode_thumbs_generation;
        rust.enqueue(Command::EpisodeThumbnails { id, generation });
        drop(rust);
        self.as_mut().notify();
    }

    pub fn load_episode_comments(mut self: Pin<&mut Self>, episode_id: i32) {
        let episode_id = episode_id.max(0);
        {
            let mut rust = self.as_mut().rust_mut();
            rust.episode_comments_generation = rust.episode_comments_generation.wrapping_add(1);
            let generation = rust.episode_comments_generation;
            if rust.episode_comments_episode_id != episode_id {
                rust.episode_comments_episode_id = episode_id;
                rust.episode_comments_json = QString::from("[]");
            }
            rust.episode_comments_error = QString::default();
            rust.episode_comments_loading = episode_id > 0;
            if episode_id > 0 {
                rust.enqueue(Command::EpisodeComments {
                    episode_id,
                    generation,
                });
            }
        }
        self.as_mut().notify();
    }

    pub fn refresh_on_deck(mut self: Pin<&mut Self>) {
        let mut rust = self.as_mut().rust_mut();
        if rust.disable_auth || !rust.logged_in {
            rust.on_deck_loading = false;
            drop(rust);
            return;
        }
        rust.on_deck_generation = rust.on_deck_generation.wrapping_add(1);
        let generation = rust.on_deck_generation;
        rust.on_deck_loading = true;
        rust.on_deck_error = QString::default();
        rust.enqueue(Command::OnDeck { generation });
        drop(rust);
        self.as_mut().notify();
    }

    pub fn toggle_episode_watched(mut self: Pin<&mut Self>, episode_id: i32, watched: bool) {
        let mut rust = self.as_mut().rust_mut();
        if episode_id <= 0 || rust.subject_id <= 0 {
            return;
        }
        if !rust.episode_states_ready {
            rust.error = QString::from("请先登录 Bangumi 并收藏本条目");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        if rust.episode_state_pending_id != 0 {
            return;
        }
        let previous = rust.episode_states.get(&episode_id).copied().unwrap_or(0);
        let desired = if watched { 2 } else { 0 };
        if previous == desired {
            return;
        }
        if watched {
            rust.episode_states.insert(episode_id, 2);
        } else {
            rust.episode_states.remove(&episode_id);
        }
        rust.episode_states_json = json_object_qstring(&rust.episode_states);
        rust.episode_state_previous = previous;
        rust.episode_state_pending_id = episode_id;
        rust.error = QString::default();
        rust.status = QString::from(if watched {
            "正在标记已看…"
        } else {
            "正在取消已看…"
        });
        let id = rust.subject_id;
        let generation = rust.subject_generation;
        rust.enqueue(Command::SetEpisodeWatched {
            id,
            episode_id,
            watched,
            generation,
        });
        drop(rust);
        self.as_mut().notify();
    }

    /// 播放器自动标记：不弹错误、不打断播放。
    /// 当前详情页就是该条目时走乐观更新；从历史续播等其他条目时只发请求，
    /// 结果不污染正在看的页面。
    pub fn mark_episode_watched(mut self: Pin<&mut Self>, subject_id: i32, episode_id: i32) {
        if subject_id <= 0 || episode_id <= 0 {
            return;
        }
        let mut rust = self.as_mut().rust_mut();
        if !rust.logged_in {
            eprintln!("[mocchi] 跳过标记已看：未登录 Bangumi");
            return;
        }
        let same_subject = rust.subject_id == subject_id;
        if same_subject {
            if !rust.episode_states_ready || rust.episode_state_pending_id != 0 {
                eprintln!("[mocchi] 跳过标记已看：本集状态还没加载完或正在提交");
                return;
            }
            let previous = rust.episode_states.get(&episode_id).copied().unwrap_or(0);
            if previous == 2 {
                eprintln!("[mocchi] 跳过标记已看：episode={episode_id} 本来就是已看");
                return;
            }
            rust.episode_states.insert(episode_id, 2);
            rust.episode_states_json = json_object_qstring(&rust.episode_states);
            rust.episode_state_previous = previous;
            rust.episode_state_pending_id = episode_id;
            rust.error = QString::default();
            rust.status = QString::from("正在标记已看…");
        }
        let generation = if same_subject {
            rust.subject_generation
        } else {
            0
        };
        rust.enqueue(Command::SetEpisodeWatched {
            id: subject_id,
            episode_id,
            watched: true,
            generation,
        });
        drop(rust);
        self.as_mut().notify();
    }

    /// 播放器自动标记：已收藏直接写；未收藏时单集条目补成看过，
    /// 多集条目只记在本机，等用户收藏后再上传。
    pub fn resolve_episode_watch(
        mut self: Pin<&mut Self>,
        subject_id: i32,
        episode_id: i32,
        episode_type: i32,
    ) {
        if subject_id <= 0 || episode_id <= 0 {
            return;
        }
        let mut rust = self.as_mut().rust_mut();
        if !rust.logged_in {
            eprintln!("[mocchi] 跳过本机已看记录：未登录 Bangumi");
            return;
        }
        rust.enqueue(Command::ResolveEpisodeWatch {
            id: subject_id,
            episode_id,
            episode_type,
        });
        drop(rust);
        self.as_mut().notify();
    }

    /// 未收藏时手动勾选只写本机，等用户收藏后统一上传。
    pub fn toggle_local_episode_watched(mut self: Pin<&mut Self>, episode_id: i32, watched: bool) {
        let mut rust = self.as_mut().rust_mut();
        if episode_id <= 0 || rust.subject_id <= 0 {
            return;
        }
        if rust.username.to_string().trim().is_empty() {
            rust.error = QString::from("请先登录 Bangumi");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        let subject_id = rust.subject_id;
        let is_main = rust.episode_is_main(subject_id, episode_id);
        let currently = rust.episode_states.get(&episode_id).copied().unwrap_or(0) == 2;
        if currently == watched {
            return;
        }
        if watched {
            rust.store_local_watch(subject_id, episode_id, is_main);
            rust.mark_local_ui(subject_id, episode_id, is_main);
            rust.status = QString::from("已在本机标记，收藏后同步");
        } else {
            rust.drop_local_watch(subject_id, episode_id);
            rust.cancel_pending_watch(subject_id, episode_id);
            if rust.episode_states.remove(&episode_id).is_some() && is_main {
                rust.episode_watched_total = (rust.episode_watched_total - 1).max(0);
            }
            rust.episode_states_json = json_object_qstring(&rust.episode_states);
            rust.persist_episode_states();
            rust.status = QString::from("已取消本机已看");
        }
        rust.error = QString::default();
        drop(rust);
        self.as_mut().notify();
    }

    /// 未收藏时的「标记到本集及之前」，只写本机。
    pub fn mark_episodes_through_local(mut self: Pin<&mut Self>, episode_id: i32) {
        let mut rust = self.as_mut().rust_mut();
        if episode_id <= 0 || rust.subject_id <= 0 {
            return;
        }
        if rust.username.to_string().trim().is_empty() {
            rust.error = QString::from("请先登录 Bangumi");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        let Some(position) = rust
            .episode_items
            .iter()
            .find(|item| item.id == episode_id && item.ep_type == 0)
            .map(|item| if item.ep > 0.0 { item.ep } else { item.sort })
        else {
            return;
        };
        let subject_id = rust.subject_id;
        let mut ids = Vec::new();
        for item in &rust.episode_items {
            if item.ep_type != 0 || item.id <= 0 {
                continue;
            }
            let item_position = if item.ep > 0.0 { item.ep } else { item.sort };
            if item_position <= position
                && rust.episode_states.get(&item.id).copied().unwrap_or(0) != 2
            {
                ids.push(item.id);
            }
        }
        if ids.is_empty() {
            rust.status = QString::from("这些剧集都已看过");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        for id in &ids {
            rust.store_local_watch(subject_id, *id, true);
            rust.mark_local_ui(subject_id, *id, true);
        }
        rust.error = QString::default();
        rust.status = QString::from(format!("已在本机标记 {} 集，收藏后同步", ids.len()).as_str());
        drop(rust);
        self.as_mut().notify();
    }

    pub fn mark_episodes_through(mut self: Pin<&mut Self>, episode_id: i32) {
        let mut rust = self.as_mut().rust_mut();
        if episode_id <= 0 || rust.subject_id <= 0 {
            return;
        }
        if !rust.episode_states_ready {
            rust.error = QString::from("请先登录 Bangumi 并收藏本条目");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        if rust.episode_batch_pending
            || rust.episode_state_pending_id != 0
            || rust.collection_pending
        {
            return;
        }
        let Some(position) = rust
            .episode_items
            .iter()
            .find(|item| item.id == episode_id && item.ep_type == 0)
            .map(|item| if item.ep > 0.0 { item.ep } else { item.sort })
        else {
            return;
        };
        let mut ids = Vec::new();
        let mut previous = Vec::new();
        for item in &rust.episode_items {
            if item.ep_type != 0 || item.id <= 0 {
                continue;
            }
            let item_position = if item.ep > 0.0 { item.ep } else { item.sort };
            if item_position > position {
                continue;
            }
            let state = rust.episode_states.get(&item.id).copied().unwrap_or(0);
            if state == 2 {
                continue;
            }
            ids.push(item.id);
            previous.push((item.id, state));
        }
        if ids.is_empty() {
            rust.status = QString::from("这些剧集都已看过");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        for id in &ids {
            rust.episode_states.insert(*id, 2);
        }
        rust.episode_states_json = json_object_qstring(&rust.episode_states);
        rust.episode_batch_previous = previous;
        rust.episode_batch_pending = true;
        rust.error = QString::default();
        rust.status = QString::from(format!("正在标记 {} 集…", ids.len()).as_str());
        let id = rust.subject_id;
        let generation = rust.subject_generation;
        rust.enqueue(Command::SetEpisodeRange {
            id,
            episode_ids: ids,
            generation,
        });
        drop(rust);
        self.as_mut().notify();
    }

    /// 设置页手动触发一次观看进度补同步。
    pub fn sync_pending_watches(mut self: Pin<&mut Self>) {
        let mut rust = self.as_mut().rust_mut();
        if rust.disable_auth || !rust.logged_in || rust.pending_syncing {
            drop(rust);
            self.as_mut().notify();
            return;
        }
        if !rust.has_pending_for_current_user() {
            rust.status = QString::from("没有待同步的观看进度");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        rust.pending_backoff = PENDING_SYNC_BACKOFF_START;
        rust.pending_sync_at = None;
        rust.status = QString::from("正在同步观看进度…");
        rust.start_pending_sync();
        drop(rust);
        self.as_mut().notify();
    }

    pub fn set_subject_collection(mut self: Pin<&mut Self>, collection_type: i32) {
        let mut rust = self.as_mut().rust_mut();
        if !(1..=5).contains(&collection_type) || rust.subject_id <= 0 {
            return;
        }
        if !rust.logged_in {
            rust.error = QString::from("请先登录 Bangumi");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        if rust.collection_pending || rust.subject_collection_type == collection_type {
            return;
        }
        rust.collection_previous_type = rust.subject_collection_type;
        rust.collection_previous_rate = rust.subject_rate;
        rust.collection_previous_comment = rust.subject_comment.clone();
        rust.subject_collection_type = collection_type;
        rust.collection_pending = true;
        rust.error = QString::default();
        rust.status = QString::from("正在更新收藏…");
        let id = rust.subject_id;
        let generation = rust.subject_generation;
        rust.enqueue(Command::SetCollection {
            id,
            collection_type: Some(collection_type),
            rate: None,
            comment: None,
            generation,
        });
        drop(rust);
        self.as_mut().notify();
    }

    /// 首页「已看完」列表里的一键移至「看过」。
    pub fn move_subject_to_watched(mut self: Pin<&mut Self>, subject_id: i32) {
        let mut rust = self.as_mut().rust_mut();
        if subject_id <= 0 {
            return;
        }
        if !rust.logged_in {
            rust.collection_notice = QString::from("请先登录 Bangumi");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        if rust.moving_subject_id != 0 {
            return;
        }
        rust.moving_subject_id = subject_id;
        rust.move_generation = rust.move_generation.wrapping_add(1);
        let generation = rust.move_generation;
        rust.collection_notice = QString::from("正在移至看过…");
        rust.enqueue(Command::MoveToWatched {
            id: subject_id,
            generation,
        });
        drop(rust);
        self.as_mut().notify();
    }

    pub fn clear_collection_notice(mut self: Pin<&mut Self>) {
        let mut rust = self.as_mut().rust_mut();
        if rust.moving_subject_id != 0 {
            return;
        }
        rust.collection_notice = QString::default();
        drop(rust);
        self.as_mut().notify();
    }

    pub fn set_subject_rating(mut self: Pin<&mut Self>, rate: i32) {
        let mut rust = self.as_mut().rust_mut();
        if !(0..=10).contains(&rate) {
            return;
        }
        if !rust.logged_in {
            rust.error = QString::from("请先登录 Bangumi");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        if rust.subject_collection_type <= 0 {
            rust.error = QString::from("先加入收藏再评分");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        if rust.collection_pending || rust.subject_rate == rate {
            return;
        }
        rust.collection_previous_type = rust.subject_collection_type;
        rust.collection_previous_rate = rust.subject_rate;
        rust.collection_previous_comment = rust.subject_comment.clone();
        rust.subject_rate = rate;
        rust.collection_pending = true;
        rust.error = QString::default();
        rust.status = QString::from(if rate > 0 {
            "正在保存评分…"
        } else {
            "正在清除评分…"
        });
        let id = rust.subject_id;
        let generation = rust.subject_generation;
        rust.enqueue(Command::SetCollection {
            id,
            collection_type: None,
            rate: Some(rate),
            comment: None,
            generation,
        });
        drop(rust);
        self.as_mut().notify();
    }

    pub fn set_subject_comment(mut self: Pin<&mut Self>, comment: QString) {
        let comment = comment.to_string();
        let comment = comment.trim();
        let mut rust = self.as_mut().rust_mut();
        if !rust.logged_in {
            rust.error = QString::from("请先登录 Bangumi");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        if rust.subject_collection_type <= 0 {
            rust.error = QString::from("先加入收藏再写短评");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        if comment.chars().count() > 380 {
            rust.error = QString::from("短评最多 380 字");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        if rust.collection_pending || rust.subject_comment == QString::from(comment) {
            return;
        }
        rust.collection_previous_type = rust.subject_collection_type;
        rust.collection_previous_rate = rust.subject_rate;
        rust.collection_previous_comment = rust.subject_comment.clone();
        rust.subject_comment = QString::from(comment);
        rust.collection_pending = true;
        rust.error = QString::default();
        rust.status = QString::from(if comment.is_empty() {
            "正在清除短评…"
        } else {
            "正在保存短评…"
        });
        let id = rust.subject_id;
        let generation = rust.subject_generation;
        rust.enqueue(Command::SetCollection {
            id,
            collection_type: None,
            rate: None,
            comment: Some(comment.to_owned()),
            generation,
        });
        drop(rust);
        self.as_mut().notify();
    }

    pub fn login_with_token(mut self: Pin<&mut Self>, token: QString) {
        let token = token.to_string();
        let mut rust = self.as_mut().rust_mut();
        if token.trim().is_empty() {
            rust.error = QString::from("请填写 Access Token");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        rust.error = QString::default();
        rust.status = QString::from("正在验证 Access Token…");
        rust.oauth_url = QString::default();
        rust.enqueue(Command::LoginToken(token));
        drop(rust);
        self.as_mut().notify();
    }

    pub fn start_oauth(mut self: Pin<&mut Self>) {
        let mut rust = self.as_mut().rust_mut();
        if !rust.auth_available {
            rust.error = QString::from("未配置 OAuth 凭据；请设置环境变量或使用 Access Token 登录");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        rust.error = QString::default();
        rust.oauth_url = QString::default();
        rust.status = QString::from("正在打开浏览器…");
        rust.enqueue(Command::StartOAuth);
        drop(rust);
        self.as_mut().notify();
    }

    pub fn logout(mut self: Pin<&mut Self>) {
        let mut rust = self.as_mut().rust_mut();
        rust.status = QString::from("正在退出…");
        rust.enqueue(Command::Logout);
        drop(rust);
        self.as_mut().notify();
    }

    pub fn clear_error(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().error = QString::default();
        self.as_mut().notify();
    }

    pub fn tick(mut self: Pin<&mut Self>) {
        let mut show_nsfw_changed = false;
        {
            let mut rust = self.as_mut().rust_mut();
            let show_nsfw = crate::settings::show_nsfw();
            if rust.show_nsfw != show_nsfw {
                rust.show_nsfw = show_nsfw;
                rust.explore_loaded = false;
                rust.explore_busy = false;
                rust.explore_error = QString::default();
                rust.explore_pending_sections.clear();
                rust.explore_json = explore_snapshot_json(&rust.snapshot, show_nsfw);
                rust.explore_generation = rust.explore_generation.wrapping_add(1);
                show_nsfw_changed = true;
            }
            if !rust.restoring
                && rust
                    .session_retry_at
                    .is_some_and(|retry_at| Instant::now() >= retry_at)
            {
                rust.session_retry_at = None;
                rust.start_session_check();
            }
            if !rust.disable_auth
                && rust.logged_in
                && !rust.restoring
                && !rust.pending_syncing
                && rust.has_pending_for_current_user()
                && rust
                    .pending_sync_at
                    .is_none_or(|retry_at| Instant::now() >= retry_at)
            {
                rust.start_pending_sync();
            }
        }
        let events = {
            let mut queue = self
                .events
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *queue)
        };
        if events.is_empty() {
            if show_nsfw_changed {
                self.as_mut().notify();
            }
            return;
        }

        let mut rust = self.as_mut().rust_mut();
        for event in events {
            match event {
                Event::Session {
                    view,
                    error,
                    expired,
                    final_event,
                } => {
                    rust.restoring = false;
                    let keep_optimistic =
                        view.is_none() && !expired && rust.optimistic && error.is_some();
                    if let Some(view) = view {
                        rust.session_checked = true;
                        rust.session_retries = 0;
                        rust.session_retry_at = None;
                        rust.set_session(Some(view), error, false);
                    } else if keep_optimistic {
                        rust.session_expired = false;
                        if rust.session_retries < SESSION_RETRY_LIMIT {
                            rust.session_retries += 1;
                            let seconds = 1u64 << u32::from(rust.session_retries - 1);
                            rust.session_retry_at =
                                Some(Instant::now() + Duration::from_secs(seconds));
                            rust.status = QString::from(
                                format!("网络不可用，{seconds} 秒后自动重试…").as_str(),
                            );
                            rust.error = QString::default();
                        } else {
                            rust.session_checked = false;
                            rust.session_retry_at = None;
                            rust.status = QString::from("无法验证登录，显示上次内容");
                            if let Some(error) = error {
                                rust.error = QString::from(error.as_str());
                            }
                        }
                    } else {
                        rust.session_checked = true;
                        rust.session_retries = 0;
                        rust.session_retry_at = None;
                        rust.set_session(None, error, expired);
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::AuthWaiting => {
                    rust.status = QString::from("等待浏览器授权…");
                }
                Event::AuthError { message, url } => {
                    rust.error = QString::from(message.as_str());
                    rust.status = QString::from("授权失败");
                    rust.oauth_url = url
                        .map(|value| QString::from(value.as_str()))
                        .unwrap_or_default();
                    rust.finish_one();
                }
                Event::Search {
                    generation,
                    offset,
                    data,
                    total,
                    error,
                    final_event,
                } => {
                    if generation == rust.search_generation {
                        rust.search_busy = false;
                        if let Some(items) = data {
                            rust.merge_search_page(items, offset, total);
                        }
                        if let Some(error) = error {
                            rust.error = QString::from(error.as_str());
                            rust.status = QString::from("搜索失败");
                        } else {
                            rust.status = QString::from("搜索完成");
                        }
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::Browse {
                    generation,
                    offset,
                    data,
                    total,
                    error,
                    final_event,
                } => {
                    if generation == rust.browse_generation {
                        rust.browse_busy = false;
                        if let Some(items) = data {
                            rust.merge_browse_page(items, offset, total);
                        }
                        rust.browse_error = error
                            .map(|message| QString::from(message.as_str()))
                            .unwrap_or_default();
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::Explore {
                    generation,
                    recent,
                    season_top,
                    recent_finished,
                    error,
                    final_event,
                } => {
                    if generation == rust.explore_generation {
                        rust.explore_loaded = true;
                        rust.explore_json = json_object_qstring(&ExploreFeed {
                            recent,
                            season_top,
                            recent_finished,
                        });
                        rust.explore_error = error
                            .map(|message| QString::from(message.as_str()))
                            .unwrap_or_default();
                        if final_event {
                            rust.explore_busy = false;
                            rust.start_next_explore();
                        }
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::Calendar {
                    generation,
                    days,
                    error,
                    final_event,
                } => {
                    if generation == rust.calendar_generation {
                        if let Some(days) = days {
                            rust.calendar_json = json_qstring(&days);
                        }
                        if final_event {
                            rust.calendar_busy = false;
                            rust.calendar_loaded = true;
                            rust.calendar_error = error
                                .map(|message| QString::from(message.as_str()))
                                .unwrap_or_default();
                        }
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::Collections {
                    generation,
                    collection_type,
                    offset,
                    data,
                    total,
                    error,
                    final_event,
                } => {
                    if generation == rust.collections_generation {
                        rust.collections_in_flight = None;
                        if let Some(items) = data {
                            if collection_type != rust.collection_type {
                                rust.collection_items.clear();
                            }
                            rust.merge_collection_page(items, offset, total);
                        }
                        if let Some(error) = error {
                            rust.error = QString::from(error.as_str());
                            rust.status = QString::from(if rust.logged_in {
                                "读取收藏失败"
                            } else {
                                "登录已过期，请重新登录"
                            });
                        } else {
                            if offset == 0 {
                                rust.collections_loaded_at
                                    .insert(collection_type, Instant::now());
                            }
                            rust.status = QString::from("收藏已更新");
                        }
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::Subject {
                    generation,
                    id,
                    view,
                    cached,
                    error,
                    final_event,
                } => {
                    if generation == rust.subject_generation && id == rust.subject_id {
                        if let Some(view) = view {
                            rust.subject_view = Some(*view);
                            rust.subject_json =
                                json_qstring(rust.subject_view.as_ref().expect("subject view"));
                            rust.status = if cached {
                                if final_event {
                                    QString::from("显示缓存")
                                } else {
                                    QString::from("显示缓存，正在更新…")
                                }
                            } else {
                                QString::from("详情已更新")
                            };
                        }
                        if let Some(error) = error {
                            rust.error = QString::from(error.as_str());
                            rust.status = if rust.subject_view.is_some() {
                                QString::from("离线，显示缓存")
                            } else {
                                QString::from("读取详情失败")
                            };
                        }
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::SubjectExtras {
                    generation,
                    id,
                    characters,
                    characters_total,
                    relations,
                    recs,
                    final_event,
                } => {
                    if generation == rust.subject_extras_generation
                        && id == rust.subject_extras_subject_id
                        && id == rust.subject_id
                    {
                        if let Some(items) = characters {
                            rust.characters_json = json_qstring(&items);
                            rust.characters_total = characters_total.max(items.len() as i32);
                        }
                        if let Some(items) = relations {
                            rust.relations_json = json_qstring(&items);
                        }
                        if let Some(items) = recs {
                            rust.recs_json = json_qstring(&items);
                        }
                        if final_event {
                            rust.subject_extras_loading = false;
                        }
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::Episodes {
                    generation,
                    id,
                    offset,
                    data,
                    total,
                    cached,
                    error,
                    final_event,
                } => {
                    if generation == rust.episodes_generation && id == rust.subject_id {
                        if let Some(items) = data {
                            rust.merge_episode_page(items, offset, total);
                            rust.episodes_subject_id = id;
                            rust.status = if cached {
                                if final_event {
                                    QString::from("显示缓存")
                                } else {
                                    QString::from("显示缓存，正在更新…")
                                }
                            } else {
                                QString::from("剧集已更新")
                            };
                        }
                        if let Some(error) = error {
                            rust.error = QString::from(error.as_str());
                            rust.status = if rust.episode_items.is_empty() {
                                QString::from("读取剧集失败")
                            } else {
                                QString::from("离线，显示缓存")
                            };
                        }
                        if final_event {
                            rust.episodes_loading = false;
                        }
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::EpisodeThumbnails {
                    generation,
                    id,
                    thumbs,
                } => {
                    if generation == rust.episode_thumbs_generation
                        && id == rust.episode_thumbs_subject_id
                    {
                        rust.episode_thumbs_active = !thumbs.is_empty();
                        rust.episode_thumbs = thumbs.into_iter().collect();
                        rust.apply_episode_thumbnails();
                    }
                    rust.finish_one();
                }
                Event::EpisodeComments {
                    generation,
                    episode_id,
                    data,
                    cached,
                    error,
                    final_event,
                } => {
                    if generation == rust.episode_comments_generation
                        && episode_id == rust.episode_comments_episode_id
                    {
                        if let Some(items) = data {
                            rust.episode_comments_json = json_qstring(&items);
                        }
                        rust.episode_comments_error = error.map(QString::from).unwrap_or_default();
                        if final_event {
                            rust.episode_comments_loading = false;
                        }
                        let _ = cached;
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::OnDeck {
                    generation,
                    items,
                    backlog,
                    updated_at,
                    error,
                    final_event,
                } => {
                    if generation == rust.on_deck_generation {
                        rust.on_deck_loading = false;
                        if let Some(mut items) = items {
                            for item in &mut items {
                                let delta = rust.pending_progress_delta(item.subject_id);
                                if delta != 0 {
                                    item.ep_status = (item.ep_status + delta).max(0);
                                    item.unwatched = (item.unwatched - delta).max(0);
                                }
                            }
                            // 本地进度已经追平的不再占用待看位，但 `waiting`
                            // 条目要留着，首页靠它隐藏同一部番的本机旧进度。
                            items.retain(|item| item.unwatched > 0 || item.kind == "waiting");
                            rust.on_deck_json = json_qstring(&items);
                            rust.on_deck_updated_at = updated_at as f64;
                            rust.on_deck_error = QString::default();
                            let _ = rust
                                .snapshot
                                .save_on_deck(rust.on_deck_json.to_string().as_str());
                        }
                        if let Some(mut backlog) = backlog {
                            for item in &mut backlog {
                                let delta = rust.pending_progress_delta(item.subject_id);
                                if delta != 0 {
                                    item.ep_status = (item.ep_status + delta).max(0);
                                }
                            }
                            rust.backlog_json = json_qstring(&backlog);
                            let _ = rust
                                .snapshot
                                .save_backlog(rust.backlog_json.to_string().as_str());
                        }
                        if let Some(error) = error {
                            rust.on_deck_error = QString::from(error.as_str());
                        }
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::EpisodeStates {
                    generation,
                    id,
                    states,
                    collected,
                    watched_total,
                    collection_type,
                    rate,
                    comment,
                    final_event,
                } => {
                    if generation == rust.episode_states_generation && id == rust.subject_id {
                        let states_unavailable = states.is_none() && !collected;
                        if !rust.collection_pending && (states.is_some() || collected) {
                            rust.subject_collection_type = collection_type;
                            rust.subject_rate = rate;
                            rust.subject_comment = QString::from(comment);
                        }
                        if rust.episode_state_pending_id == 0 {
                            if let Some(states) = states {
                                rust.episode_states_hydrated = false;
                                rust.episode_states_collected = collected;
                                rust.episode_states_ready = collected;
                                rust.episode_states.clear();
                                for (episode_id, state) in states {
                                    if state != 0 {
                                        rust.episode_states.insert(episode_id, state);
                                    }
                                }
                                let mut total = rust.overlay_pending_states(id, watched_total);
                                total = rust.overlay_local_states(id, total);
                                rust.episode_watched_total = total;
                                rust.episode_states_json =
                                    json_object_qstring(&rust.episode_states);
                                rust.persist_episode_states();
                            } else if collected {
                                // 收藏信息拿到了但剧集状态没拿到：保留本地乐观状态，
                                // 不要用服务端尚未包含待同步改动的总数覆盖。
                                rust.episode_states_collected = true;
                                let mut total = rust.overlay_pending_states(id, watched_total);
                                total = rust.overlay_local_states(id, total);
                                rust.episode_watched_total = total;
                                rust.episode_states_json =
                                    json_object_qstring(&rust.episode_states);
                                rust.persist_episode_states();
                            }
                        }
                        if collected && rust.has_local_watches_for(id) {
                            rust.start_local_upload(id);
                        }
                        // 服务端连不上时，快照铺上的已看继续留着，只在状态栏说明来源。
                        if states_unavailable
                            && rust.episode_states_hydrated
                            && rust.error.is_empty()
                        {
                            rust.status = QString::from("Bangumi 未连接 · 已看为本机快照");
                        }
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::EpisodeWatched {
                    id,
                    episode_id,
                    watched,
                    generation,
                    error,
                    retryable,
                    final_event,
                } => {
                    let same_subject =
                        id == rust.subject_id && generation == rust.subject_generation;
                    let is_main = rust.episode_is_main(id, episode_id);
                    // 只有当前页正在提交的这一集才知道服务端基线，其他条目按未收藏处理。
                    let previous = if same_subject && rust.episode_state_pending_id == episode_id {
                        rust.episode_state_previous
                    } else {
                        0
                    };
                    let queued = if error.is_none() {
                        rust.resolve_pending_watch(id, episode_id);
                        false
                    } else {
                        retryable
                            && rust.queue_pending_watch(
                                id, episode_id, watched, is_main, previous, 0, false,
                            )
                    };
                    if same_subject {
                        rust.episode_state_pending_id = 0;
                        if let Some(message) = error {
                            if queued {
                                // 队列已经落盘，本地继续保持乐观状态，等联网后重放。
                                let delta = watch_progress_delta(watched, previous);
                                if delta != 0 && is_main {
                                    rust.update_collection_progress(id, delta);
                                    rust.episode_watched_total =
                                        (rust.episode_watched_total + delta).max(0);
                                }
                                rust.error = QString::default();
                                rust.status = QString::from("网络不可用，已记录，联网后自动同步");
                            } else {
                                if previous == 0 {
                                    rust.episode_states.remove(&episode_id);
                                } else {
                                    rust.episode_states.insert(episode_id, previous);
                                }
                                rust.episode_states_json =
                                    json_object_qstring(&rust.episode_states);
                                rust.error = QString::from(message.as_str());
                                rust.status = QString::from("标记失败");
                            }
                        } else {
                            rust.drop_local_watch(id, episode_id);
                            rust.status = QString::from(if watched {
                                "已标记为已看"
                            } else {
                                "已取消已看"
                            });
                            let delta = watch_progress_delta(watched, previous);
                            if delta != 0 && is_main {
                                rust.update_collection_progress(id, delta);
                                rust.episode_watched_total =
                                    (rust.episode_watched_total + delta).max(0);
                            }
                        }
                        rust.episode_state_previous = 0;
                        rust.persist_episode_states();
                    } else if queued {
                        // 非当前页的自动标记失败：列表和首页待看卡片也要反映本地意图。
                        let delta = watch_progress_delta(watched, previous);
                        if delta != 0 && is_main {
                            rust.update_collection_progress(id, delta);
                        }
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::ResolvedEpisodeWatch {
                    id,
                    episode_id,
                    episode_type,
                    collected,
                    collection_type,
                    local_only,
                    error,
                    retryable,
                    final_event,
                } => {
                    let same_subject = id == rust.subject_id;
                    let is_main = episode_type == 0;
                    if collected {
                        if same_subject && collection_type > 0 {
                            rust.subject_collection_type = collection_type;
                        }
                        rust.refresh_collections();
                    }
                    if local_only {
                        rust.store_local_watch(id, episode_id, is_main);
                        rust.mark_local_ui(id, episode_id, is_main);
                        if same_subject {
                            rust.status = QString::from("已在本机标记，收藏后同步");
                        }
                    } else if let Some(message) = error {
                        // 失败也先保住本机记录；收藏或联网后还能补传。
                        let previous = if retryable && same_subject && rust.episode_states_ready {
                            rust.episode_states.get(&episode_id).copied().unwrap_or(0)
                        } else {
                            0
                        };
                        rust.store_local_watch(id, episode_id, is_main);
                        rust.mark_local_ui(id, episode_id, is_main);
                        if retryable {
                            if rust.queue_pending_watch(
                                id,
                                episode_id,
                                true,
                                is_main,
                                previous,
                                episode_type,
                                true,
                            ) && same_subject
                            {
                                rust.error = QString::default();
                                rust.status = QString::from("网络不可用，已记录，联网后自动同步");
                            }
                        } else {
                            eprintln!("[mocchi] 自动标记失败，已留在本机：{message}");
                            if same_subject {
                                rust.status = QString::from("已在本机标记，联网后可手动同步");
                            }
                        }
                    } else if same_subject {
                        rust.status = QString::from(if collected {
                            "已加入看过并标记本集"
                        } else {
                            "已标记本集为已看"
                        });
                        rust.reload_episode_states();
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::LocalWatchesUploaded {
                    id,
                    episode_ids,
                    error,
                    retryable,
                    final_event,
                } => {
                    rust.local_upload_pending.remove(&id);
                    let same_subject = id == rust.subject_id;
                    if let Some(message) = error {
                        if retryable {
                            // 转进离线队列：本机记录不再保留，避免两份状态。
                            let items = rust
                                .local_watches_for_subject(id)
                                .into_iter()
                                .filter(|item| episode_ids.contains(&item.episode_id))
                                .map(|item| (item.episode_id, item.is_main))
                                .collect::<Vec<_>>();
                            for (episode_id, is_main) in items {
                                rust.queue_pending_watch(
                                    id, episode_id, true, is_main, 0, 0, false,
                                );
                                rust.drop_local_watch(id, episode_id);
                            }
                            rust.episode_states_json = json_object_qstring(&rust.episode_states);
                            if same_subject {
                                rust.status = QString::from("网络不可用，已看已转入待同步队列");
                                rust.reload_episode_states();
                            }
                        } else {
                            eprintln!("[mocchi] 上传本机已看失败：{message}");
                            rust.local_upload_blocked.insert(id);
                            if same_subject {
                                rust.error = QString::from(message.as_str());
                                rust.status = QString::from("上传本机已看失败");
                                rust.reload_episode_states();
                            }
                        }
                    } else {
                        for episode_id in &episode_ids {
                            rust.drop_local_watch(id, *episode_id);
                        }
                        rust.refresh_collections();
                        if same_subject {
                            rust.status = QString::from(
                                format!("已上传 {} 集本机已看", episode_ids.len()).as_str(),
                            );
                            rust.reload_episode_states();
                        }
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::EpisodeRangeMarked {
                    id,
                    episode_ids,
                    generation,
                    error,
                    retryable,
                    final_event,
                } => {
                    // 批量标记只有当前页会发起；入队时带上每集的服务端基线。
                    let batch_previous = if rust.episode_batch_previous.is_empty() {
                        episode_ids
                            .iter()
                            .map(|episode_id| (*episode_id, 0))
                            .collect::<Vec<_>>()
                    } else {
                        rust.episode_batch_previous.clone()
                    };
                    let queued = if error.is_none() {
                        rust.resolve_pending_watches(id, &episode_ids);
                        false
                    } else if retryable {
                        rust.queue_pending_watches(id, &batch_previous, true)
                    } else {
                        false
                    };
                    if id == rust.subject_id && generation == rust.subject_generation {
                        rust.episode_batch_pending = false;
                        if let Some(message) = error {
                            if queued {
                                // 保持乐观状态，只把已看总数补上。
                                let count: i32 = batch_previous
                                    .iter()
                                    .map(|(_, state)| watch_progress_delta(true, *state))
                                    .sum();
                                rust.episode_batch_previous.clear();
                                if count > 0 {
                                    rust.episode_watched_total =
                                        (rust.episode_watched_total + count).max(0);
                                    rust.update_collection_progress(id, count);
                                }
                                rust.error = QString::default();
                                rust.status = QString::from(
                                    format!("网络不可用，已记录 {} 集待同步", episode_ids.len())
                                        .as_str(),
                                );
                            } else {
                                for (episode_id, state) in
                                    std::mem::take(&mut rust.episode_batch_previous)
                                {
                                    if state == 0 {
                                        rust.episode_states.remove(&episode_id);
                                    } else {
                                        rust.episode_states.insert(episode_id, state);
                                    }
                                }
                                rust.episode_states_json =
                                    json_object_qstring(&rust.episode_states);
                                rust.error = QString::from(message.as_str());
                                rust.status = QString::from("批量标记失败");
                            }
                        } else {
                            for episode_id in &episode_ids {
                                rust.drop_local_watch(id, *episode_id);
                            }
                            let count: i32 = batch_previous
                                .iter()
                                .map(|(_, state)| watch_progress_delta(true, *state))
                                .sum();
                            rust.episode_batch_previous.clear();
                            if count > 0 {
                                rust.episode_watched_total =
                                    (rust.episode_watched_total + count).max(0);
                                rust.update_collection_progress(id, count);
                                rust.status =
                                    QString::from(format!("已标记 {} 集", count).as_str());
                            }
                        }
                        rust.persist_episode_states();
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::PendingWatchesSynced {
                    results,
                    error,
                    final_event,
                } => {
                    rust.finish_pending_sync(results, error);
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::CollectionUpdated {
                    id,
                    collection_type,
                    rate,
                    comment,
                    generation,
                    error,
                    final_event,
                } => {
                    if id == rust.subject_id && generation == rust.subject_generation {
                        rust.collection_pending = false;
                        if let Some(error) = error {
                            rust.subject_collection_type = rust.collection_previous_type;
                            rust.subject_rate = rust.collection_previous_rate;
                            rust.subject_comment = rust.collection_previous_comment.clone();
                            rust.error = QString::from(error.as_str());
                            rust.status = QString::from("更新收藏失败");
                        } else if let Some(collection_type) = collection_type {
                            rust.subject_collection_type = collection_type;
                            rust.status = QString::from("收藏状态已更新");
                            if rust.collection_previous_type == 0 && !rust.start_local_upload(id) {
                                rust.reload_episode_states();
                            }
                            rust.refresh_collections();
                        } else if let Some(rate) = rate {
                            rust.subject_rate = rate;
                            rust.status = QString::from(if rate > 0 {
                                "评分已保存"
                            } else {
                                "评分已清除"
                            });
                        } else if let Some(comment) = comment {
                            rust.subject_comment = QString::from(comment.as_str());
                            rust.status = QString::from(if comment.is_empty() {
                                "短评已清除"
                            } else {
                                "短评已保存"
                            });
                        }
                        rust.collection_previous_type = 0;
                        rust.collection_previous_rate = 0;
                        rust.collection_previous_comment = QString::default();
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::WatchedMoved {
                    id,
                    generation,
                    error,
                    final_event,
                } => {
                    if generation == rust.move_generation && id == rust.moving_subject_id {
                        rust.moving_subject_id = 0;
                        if let Some(message) = error {
                            rust.collection_notice =
                                QString::from(format!("移至看过失败：{message}").as_str());
                        } else {
                            let title = rust.remove_completed_subject(id);
                            rust.collection_notice = QString::from(
                                if title.trim().is_empty() {
                                    "已移至看过".to_owned()
                                } else {
                                    format!("《{title}》已移至看过")
                                }
                                .as_str(),
                            );
                            rust.refresh_collections();
                        }
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
            }
        }
        drop(rust);
        self.as_mut().notify();
    }

    pub fn shutdown(&self) {
        if let Some(sender) = self.worker.get() {
            let _ = sender.send(Command::Shutdown);
        }
    }
}
