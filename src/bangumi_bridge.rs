//! Bangumi QML 桥接。网络与 keyring 都在后台线程，GUI 线程只排空事件。

use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::{mpsc::Sender, Arc, Mutex};
use std::time::{Duration, Instant};

use cxx_qt::CxxQtType;
use cxx_qt_lib::QString;
use serde::Serialize;

use crate::bangumi::auth::SessionView;
use crate::bangumi::model::{CollectionCard, EpisodeItem, SubjectCard, SubjectView};
use crate::bangumi::snapshot::{EpisodeStatesSnapshot, SessionSnapshot, SnapshotStore};
use crate::bangumi::worker::{self, Command, Event};

const SESSION_RETRY_LIMIT: u8 = 3;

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
        #[qproperty(QString, explore_json, cxx_name = "exploreJson", READ, NOTIFY = changed)]
        #[qproperty(bool, explore_busy, cxx_name = "exploreBusy", READ, NOTIFY = changed)]
        #[qproperty(bool, explore_loaded, cxx_name = "exploreLoaded", READ, NOTIFY = changed)]
        #[qproperty(QString, explore_error, cxx_name = "exploreError", READ, NOTIFY = changed)]
        #[qproperty(QString, collections_json, cxx_name = "collectionsJson", READ, NOTIFY = changed)]
        #[qproperty(i32, collections_total, cxx_name = "collectionsTotal", READ, NOTIFY = changed)]
        #[qproperty(i32, collections_offset, cxx_name = "collectionsOffset", READ, NOTIFY = changed)]
        #[qproperty(bool, collections_has_more, cxx_name = "collectionsHasMore", READ, NOTIFY = changed)]
        #[qproperty(i32, collection_type, cxx_name = "collectionType", READ, NOTIFY = changed)]
        #[qproperty(QString, subject_json, cxx_name = "subjectJson", READ, NOTIFY = changed)]
        #[qproperty(i32, subject_id, cxx_name = "subjectId", READ, NOTIFY = changed)]
        #[qproperty(QString, episodes_json, cxx_name = "episodesJson", READ, NOTIFY = changed)]
        #[qproperty(i32, episodes_total, cxx_name = "episodesTotal", READ, NOTIFY = changed)]
        #[qproperty(i32, episodes_offset, cxx_name = "episodesOffset", READ, NOTIFY = changed)]
        #[qproperty(bool, episodes_has_more, cxx_name = "episodesHasMore", READ, NOTIFY = changed)]
        #[qproperty(bool, episodes_loading, cxx_name = "episodesLoading", READ, NOTIFY = changed)]
        #[qproperty(QString, episode_comments_json, cxx_name = "episodeCommentsJson", READ, NOTIFY = changed)]
        #[qproperty(i32, episode_comments_episode_id, cxx_name = "episodeCommentsEpisodeId", READ, NOTIFY = changed)]
        #[qproperty(bool, episode_comments_loading, cxx_name = "episodeCommentsLoading", READ, NOTIFY = changed)]
        #[qproperty(QString, episode_comments_error, cxx_name = "episodeCommentsError", READ, NOTIFY = changed)]
        #[qproperty(QString, on_deck_json, cxx_name = "onDeckJson", READ, NOTIFY = changed)]
        #[qproperty(bool, on_deck_loading, cxx_name = "onDeckLoading", READ, NOTIFY = changed)]
        #[qproperty(f64, on_deck_updated_at, cxx_name = "onDeckUpdatedAt", READ, NOTIFY = changed)]
        #[qproperty(QString, on_deck_error, cxx_name = "onDeckError", READ, NOTIFY = changed)]
        #[qproperty(QString, episode_states_json, cxx_name = "episodeStatesJson", READ, NOTIFY = changed)]
        #[qproperty(bool, episode_states_ready, cxx_name = "episodeStatesReady", READ, NOTIFY = changed)]
        #[qproperty(bool, episode_states_collected, cxx_name = "episodeStatesCollected", READ, NOTIFY = changed)]
        #[qproperty(i32, episode_watched_total, cxx_name = "episodeWatchedTotal", READ, NOTIFY = changed)]
        #[qproperty(i32, episode_state_pending_id, cxx_name = "episodeStatePendingId", READ, NOTIFY = changed)]
        #[qproperty(bool, episode_batch_pending, cxx_name = "episodeBatchPending", READ, NOTIFY = changed)]
        #[qproperty(i32, subject_collection_type, cxx_name = "subjectCollectionType", READ, NOTIFY = changed)]
        #[qproperty(i32, subject_rate, cxx_name = "subjectRate", READ, NOTIFY = changed)]
        #[qproperty(QString, subject_comment, cxx_name = "subjectComment", READ, NOTIFY = changed)]
        #[qproperty(bool, collection_pending, cxx_name = "collectionPending", READ, NOTIFY = changed)]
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
        fn explore(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "loadCollections"]
        fn load_collections(self: Pin<&mut Self>, collection_type: i32, offset: i32);

        #[qinvokable]
        #[cxx_name = "rememberCollectionType"]
        fn remember_collection_type(self: Pin<&mut Self>, collection_type: i32);

        #[qinvokable]
        #[cxx_name = "loadSubject"]
        fn load_subject(self: Pin<&mut Self>, id: i32);

        #[qinvokable]
        #[cxx_name = "loadEpisodes"]
        fn load_episodes(self: Pin<&mut Self>, id: i32, offset: i32);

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
        #[cxx_name = "markEpisodesThrough"]
        fn mark_episodes_through(self: Pin<&mut Self>, episode_id: i32);

        #[qinvokable]
        #[cxx_name = "setSubjectCollection"]
        fn set_subject_collection(self: Pin<&mut Self>, collection_type: i32);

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
    explore_json: QString,
    explore_busy: bool,
    explore_loaded: bool,
    explore_error: QString,
    collections_json: QString,
    collections_total: i32,
    collections_offset: i32,
    collections_has_more: bool,
    collection_type: i32,
    subject_json: QString,
    subject_id: i32,
    episodes_json: QString,
    episodes_total: i32,
    episodes_offset: i32,
    episodes_has_more: bool,
    episodes_loading: bool,
    episodes_subject_id: i32,
    episode_comments_json: QString,
    episode_comments_episode_id: i32,
    episode_comments_loading: bool,
    episode_comments_error: QString,
    on_deck_json: QString,
    on_deck_loading: bool,
    on_deck_updated_at: f64,
    on_deck_error: QString,
    episode_states_json: QString,
    episode_states_ready: bool,
    episode_states_collected: bool,
    episode_watched_total: i32,
    episode_state_pending_id: i32,
    episode_state_previous: i32,
    episode_batch_pending: bool,
    episode_batch_previous: Vec<(i32, i32)>,
    subject_collection_type: i32,
    subject_rate: i32,
    subject_comment: QString,
    collection_pending: bool,
    collection_previous_type: i32,
    collection_previous_rate: i32,
    collection_previous_comment: QString,
    events: Arc<Mutex<Vec<Event>>>,
    sender: Sender<Command>,
    search_generation: u64,
    explore_generation: u64,
    collections_generation: u64,
    subject_generation: u64,
    episodes_generation: u64,
    episode_comments_generation: u64,
    on_deck_generation: u64,
    episode_states_generation: u64,
    search_items: Vec<SubjectCard>,
    collection_items: Vec<CollectionCard>,
    subject_view: Option<SubjectView>,
    episode_items: Vec<EpisodeItem>,
    episode_states: BTreeMap<i32, i32>,
    snapshot: SnapshotStore,
}

impl Default for BangumiRust {
    fn default() -> Self {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sender = worker::spawn(Arc::clone(&events));
        let search_history = crate::search_history::SearchHistory::new();
        let search_history_json = QString::from(search_history.json().as_str());
        let auth_available = std::env::var("ANI_BANGUMI_CLIENT_ID")
            .ok()
            .is_some_and(|value| !value.trim().is_empty())
            && std::env::var("ANI_BANGUMI_CLIENT_SECRET")
                .ok()
                .is_some_and(|value| !value.trim().is_empty());
        let disable_auth = std::env::var_os("ANI_BANGUMI_DISABLE_AUTH").is_some();
        let snapshot_store = SnapshotStore::new();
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
        let (on_deck_json, on_deck_updated_at) = cached_on_deck
            .map(|snapshot| (snapshot.items_json, snapshot.updated_at as f64))
            .unwrap_or_else(|| ("[]".to_owned(), 0.0));
        let SessionSnapshot {
            username,
            nickname,
            avatar,
            ..
        } = snapshot.unwrap_or_default();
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
            explore_json: QString::from(r#"{"todayLabel":"","today":[],"recent":[]}"#),
            explore_busy: false,
            explore_loaded: false,
            explore_error: QString::default(),
            collections_json: QString::from(collections_json.as_str()),
            collections_total,
            collections_offset: 0,
            collections_has_more: false,
            collection_type: selected_type,
            subject_json: QString::from("null"),
            subject_id: 0,
            episodes_json: QString::from("[]"),
            episodes_total: 0,
            episodes_offset: 0,
            episodes_has_more: false,
            episodes_loading: false,
            episodes_subject_id: 0,
            episode_comments_json: QString::from("[]"),
            episode_comments_episode_id: 0,
            episode_comments_loading: false,
            episode_comments_error: QString::default(),
            on_deck_json: QString::from(on_deck_json.as_str()),
            on_deck_loading: false,
            on_deck_updated_at,
            on_deck_error: QString::default(),
            episode_states_json: QString::from("{}"),
            episode_states_ready: false,
            episode_states_collected: false,
            episode_watched_total: 0,
            episode_state_pending_id: 0,
            episode_state_previous: 0,
            episode_batch_pending: false,
            episode_batch_previous: Vec::new(),
            subject_collection_type: 0,
            subject_rate: 0,
            subject_comment: QString::default(),
            collection_pending: false,
            collection_previous_type: 0,
            collection_previous_rate: 0,
            collection_previous_comment: QString::default(),
            events,
            sender,
            search_generation: 0,
            explore_generation: 0,
            collections_generation: 0,
            subject_generation: 0,
            episodes_generation: 0,
            episode_comments_generation: 0,
            on_deck_generation: 0,
            episode_states_generation: 0,
            search_items: Vec::new(),
            collection_items: Vec::new(),
            subject_view: None,
            episode_items: Vec::new(),
            episode_states: BTreeMap::new(),
            snapshot: snapshot_store,
        }
    }
}

impl BangumiRust {
    fn enqueue(&mut self, command: Command) {
        self.busy_count = self.busy_count.saturating_add(1);
        self.busy = true;
        if self.sender.send(command).is_err() {
            self.busy_count = self.busy_count.saturating_sub(1);
            self.busy = self.busy_count > 0;
            self.error = QString::from("Bangumi 后台服务已停止");
        }
    }

    fn finish_one(&mut self) {
        self.busy_count = self.busy_count.saturating_sub(1);
        self.busy = self.busy_count > 0;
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
        self.clear_episode_states();
        if self.subject_id <= 0 {
            return;
        }
        self.hydrate_episode_states();
        self.episode_states_generation = self.episode_states_generation.wrapping_add(1);
        let generation = self.episode_states_generation;
        self.enqueue(Command::EpisodeStates {
            id: self.subject_id,
            generation,
        });
    }

    /// 先用短时快照铺上已看状态，避免瓦片先全亮再跳变。
    fn hydrate_episode_states(&mut self) {
        let username = self.username.to_string();
        if username.trim().is_empty() {
            return;
        }
        let Some(cached) = self
            .snapshot
            .load_episode_states(&username, self.subject_id)
        else {
            return;
        };
        self.episode_states = cached
            .states
            .into_iter()
            .filter(|(_, state)| *state != 0)
            .collect();
        self.episode_watched_total = cached.watched_total;
        self.episode_states_collected = cached.collected;
        self.episode_states_ready = cached.collected;
        self.episode_states_json = json_object_qstring(&self.episode_states);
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

    fn refresh_collections(&mut self) {
        if !self.logged_in {
            return;
        }
        self.collections_generation = self.collections_generation.wrapping_add(1);
        let generation = self.collections_generation;
        self.collections_offset = 0;
        self.collections_has_more = false;
        self.enqueue(Command::Collections {
            collection_type: self.collection_type,
            offset: 0,
            generation,
        });
    }

    fn update_collection_progress(&mut self, subject_id: i32, delta: i32) {
        if let Some(item) = self
            .collection_items
            .iter_mut()
            .find(|item| item.subject.id == subject_id)
        {
            item.ep_status = (item.ep_status + delta).max(0);
            self.collections_json = json_qstring(&self.collection_items);
        }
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
                self.snapshot.clear_collections();
                if !previous_user.is_empty() {
                    self.snapshot.clear_episode_states(&previous_user);
                }
                self.on_deck_json = QString::from("[]");
                self.on_deck_updated_at = 0.0;
            }
            self.logged_in = true;
            self.username = QString::from(view.username.as_str());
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
            self.reload_episode_states();
        } else {
            self.snapshot.clear();
            if !previous_user.is_empty() {
                self.snapshot.clear_episode_states(&previous_user);
            }
            self.optimistic = false;
            self.logged_in = false;
            self.username = QString::default();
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
            self.on_deck_loading = false;
            self.on_deck_updated_at = 0.0;
            self.on_deck_error = QString::default();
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExplorePayload {
    today_label: String,
    today: Vec<SubjectCard>,
    recent: Vec<SubjectCard>,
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

    /// 探索页首屏只加载一次；失败或想换一批时由界面再调一次。
    pub fn explore(mut self: Pin<&mut Self>) {
        let mut rust = self.as_mut().rust_mut();
        if rust.explore_busy {
            drop(rust);
            return;
        }
        rust.explore_generation = rust.explore_generation.wrapping_add(1);
        let generation = rust.explore_generation;
        rust.explore_busy = true;
        rust.explore_error = QString::default();
        rust.enqueue(Command::Explore { generation });
        drop(rust);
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
        rust.collections_generation = rust.collections_generation.wrapping_add(1);
        let generation = rust.collections_generation;
        let offset = offset.max(0);
        let previous_type = rust.collection_type;
        if collection_type != previous_type {
            rust.collection_items.clear();
            rust.collections_json = QString::from("[]");
            rust.collections_total = 0;
            rust.collections_offset = 0;
            rust.collections_has_more = false;
            if let Some(cached) = rust.snapshot.load_collections(collection_type) {
                rust.collections_json = QString::from(cached.collections_json.as_str());
                rust.collections_total = cached.collections_total;
            }
        }
        rust.collection_type = collection_type;
        if collection_type != previous_type {
            rust.snapshot.select_type(collection_type);
        }
        if offset == 0 {
            rust.collections_offset = 0;
            rust.collections_has_more = false;
        }
        rust.error = QString::default();
        rust.status = QString::from("正在读取收藏…");
        rust.enqueue(Command::Collections {
            collection_type,
            offset,
            generation,
        });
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
            eprintln!("[ani-qt] 跳过标记已看：未登录 Bangumi");
            return;
        }
        let same_subject = rust.subject_id == subject_id;
        if same_subject {
            if !rust.episode_states_ready || rust.episode_state_pending_id != 0 {
                eprintln!("[ani-qt] 跳过标记已看：本集状态还没加载完或正在提交");
                return;
            }
            let previous = rust.episode_states.get(&episode_id).copied().unwrap_or(0);
            if previous == 2 {
                eprintln!("[ani-qt] 跳过标记已看：episode={episode_id} 本来就是已看");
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
        {
            let mut rust = self.as_mut().rust_mut();
            if !rust.restoring
                && rust
                    .session_retry_at
                    .is_some_and(|retry_at| Instant::now() >= retry_at)
            {
                rust.session_retry_at = None;
                rust.start_session_check();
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
                            if offset == 0 {
                                rust.search_items.clear();
                            }
                            for item in items {
                                if !rust
                                    .search_items
                                    .iter()
                                    .any(|existing| existing.id == item.id)
                                {
                                    rust.search_items.push(item);
                                }
                            }
                            rust.search_json = json_qstring(&rust.search_items);
                            rust.search_total = total;
                            rust.search_offset = offset + rust.search_items.len() as i32;
                            rust.search_has_more = rust.search_offset < rust.search_total;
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
                Event::Explore {
                    generation,
                    today_label,
                    today,
                    recent,
                    error,
                    final_event,
                } => {
                    if generation == rust.explore_generation {
                        rust.explore_busy = false;
                        rust.explore_loaded = true;
                        rust.explore_json = json_object_qstring(&ExplorePayload {
                            today_label,
                            today,
                            recent,
                        });
                        rust.explore_error = error
                            .map(|message| QString::from(message.as_str()))
                            .unwrap_or_default();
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
                        if let Some(items) = data {
                            if offset == 0 || collection_type != rust.collection_type {
                                rust.collection_items.clear();
                            }
                            for item in items {
                                if !rust
                                    .collection_items
                                    .iter()
                                    .any(|existing| existing.subject.id == item.subject.id)
                                {
                                    rust.collection_items.push(item);
                                }
                            }
                            rust.collections_json = json_qstring(&rust.collection_items);
                            rust.collections_total = total;
                            rust.collections_offset = offset + rust.collection_items.len() as i32;
                            rust.collections_has_more =
                                rust.collections_offset < rust.collections_total;
                        }
                        if let Some(error) = error {
                            rust.error = QString::from(error.as_str());
                            rust.status = QString::from(if rust.logged_in {
                                "读取收藏失败"
                            } else {
                                "登录已过期，请重新登录"
                            });
                        } else {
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
                            rust.subject_view = Some(view);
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
                            if offset == 0 {
                                rust.episode_items.clear();
                            }
                            for item in items {
                                if !rust
                                    .episode_items
                                    .iter()
                                    .any(|existing| existing.id == item.id)
                                {
                                    rust.episode_items.push(item);
                                }
                            }
                            rust.episodes_json = json_qstring(&rust.episode_items);
                            rust.episodes_subject_id = id;
                            rust.episodes_total = total;
                            rust.episodes_offset = offset + rust.episode_items.len() as i32;
                            rust.episodes_has_more = rust.episodes_offset < rust.episodes_total;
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
                    updated_at,
                    error,
                    final_event,
                } => {
                    if generation == rust.on_deck_generation {
                        rust.on_deck_loading = false;
                        if let Some(items) = items {
                            rust.on_deck_json = json_qstring(&items);
                            rust.on_deck_updated_at = updated_at as f64;
                            rust.on_deck_error = QString::default();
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
                        rust.episode_states_collected = collected;
                        rust.episode_watched_total = watched_total;
                        if !rust.collection_pending {
                            rust.subject_collection_type = collection_type;
                            rust.subject_rate = rate;
                            rust.subject_comment = QString::from(comment);
                        }
                        if rust.episode_state_pending_id == 0 {
                            let from_network = states.is_some();
                            rust.episode_states.clear();
                            if let Some(states) = states {
                                for (episode_id, state) in states {
                                    if state != 0 {
                                        rust.episode_states.insert(episode_id, state);
                                    }
                                }
                                rust.episode_states_ready = collected;
                            } else {
                                rust.episode_states_ready = false;
                            }
                            rust.episode_states_json = json_object_qstring(&rust.episode_states);
                            if from_network {
                                rust.persist_episode_states();
                            }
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
                    final_event,
                } => {
                    if id == rust.subject_id && generation == rust.subject_generation {
                        rust.episode_state_pending_id = 0;
                        if let Some(error) = error {
                            let previous = rust.episode_state_previous;
                            if rust.episode_state_previous == 0 {
                                rust.episode_states.remove(&episode_id);
                            } else {
                                rust.episode_states.insert(episode_id, previous);
                            }
                            rust.episode_states_json = json_object_qstring(&rust.episode_states);
                            rust.error = QString::from(error.as_str());
                            rust.status = QString::from("标记失败");
                        } else {
                            rust.status = QString::from(if watched {
                                "已标记为已看"
                            } else {
                                "已取消已看"
                            });
                            let is_main = rust
                                .episode_items
                                .iter()
                                .any(|item| item.id == episode_id && item.ep_type == 0);
                            let delta = if watched && rust.episode_state_previous != 2 {
                                1
                            } else if !watched && rust.episode_state_previous == 2 {
                                -1
                            } else {
                                0
                            };
                            if delta != 0 && is_main {
                                rust.update_collection_progress(id, delta);
                                rust.episode_watched_total =
                                    (rust.episode_watched_total + delta).max(0);
                            }
                        }
                        rust.episode_state_previous = 0;
                        rust.persist_episode_states();
                    }
                    if final_event {
                        rust.finish_one();
                    }
                }
                Event::EpisodeRangeMarked {
                    id,
                    generation,
                    error,
                    final_event,
                    ..
                } => {
                    if id == rust.subject_id && generation == rust.subject_generation {
                        rust.episode_batch_pending = false;
                        if let Some(error) = error {
                            for (episode_id, state) in
                                std::mem::take(&mut rust.episode_batch_previous)
                            {
                                if state == 0 {
                                    rust.episode_states.remove(&episode_id);
                                } else {
                                    rust.episode_states.insert(episode_id, state);
                                }
                            }
                            rust.episode_states_json = json_object_qstring(&rust.episode_states);
                            rust.error = QString::from(error.as_str());
                            rust.status = QString::from("批量标记失败");
                        } else {
                            let count = rust
                                .episode_batch_previous
                                .iter()
                                .filter(|(_, state)| *state != 2)
                                .count() as i32;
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
                            if rust.collection_previous_type == 0 {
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
            }
        }
        drop(rust);
        self.as_mut().notify();
    }

    pub fn shutdown(&self) {
        let _ = self.sender.send(Command::Shutdown);
    }
}
