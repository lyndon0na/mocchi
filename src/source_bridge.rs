//! 资源搜索 QML 桥接：网络在后台线程，GUI 线程只排空事件。

use std::collections::{HashMap, HashSet};
use std::pin::Pin;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use cxx_qt::CxxQtType;
use cxx_qt_lib::QString;
use mocchi_source::{
    build_provider, fetch_subscription,
    kazumi::{build_provider as build_kazumi_provider, KazumiRule},
    kazumi_import::{
        catalog_url, fetch_text as fetch_kazumi_text, normalize_repository_url, parse_catalog,
        parse_import, resolve_github_raw_url, rule_url, KazumiCatalogItem,
    },
    parse_subscription, AniBt, AnimeGarden, AnimekoSource, AnimekoSubscription, MikanById,
    Provider, Release, RssSite, SearchOutcome, SourceError, SourceProviders, SourceQuery,
    SourceStatus, SourceStatusKind, Sources,
};
use serde::Serialize;

use crate::bangumi::airtime;
use crate::kazumi_plugins::{
    kazumi_plugin_id, kazumi_subscription_id, load_kazumi_state, save_kazumi_state,
    KazumiPluginRecord, KazumiState, KazumiSubscriptionRecord,
};
use crate::source_plan::{self, PlanPreferences};
use crate::source_prefs::{PlaybackPriority, SourcePrefs};
use crate::source_subscriptions::{self, save_records, subscription_id, SubscriptionRecord};
use crate::stream_registry::{publish_registry, RegisteredSource};

const CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const CACHE_LIMIT: usize = 64;
const RESULT_LIMIT: usize = 60;
const TITLE_LIMIT: usize = 6;
const CANDIDATE_PREVIEW_LIMIT: usize = 6;
const KAZUMI_FETCH_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SearchScope {
    All,
    Bt,
    Stream,
}

impl SearchScope {
    fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "bt" => Self::Bt,
            "stream" => Self::Stream,
            _ => Self::All,
        }
    }
}

#[derive(Debug, Clone)]
struct CachedSearch {
    releases: Vec<Release>,
    note: Option<String>,
    statuses: Vec<SourceStatus>,
}

type SearchCache =
    HashMap<(i32, i32, i32, i32, SourceProviders, u64, SearchScope), (Instant, CachedSearch)>;

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QString, releases_json, cxx_name = "releasesJson", READ, NOTIFY = changed)]
        #[qproperty(QString, candidates_json, cxx_name = "candidatesJson", READ, NOTIFY = changed)]
        #[qproperty(QString, error, READ, NOTIFY = changed)]
        #[qproperty(QString, note, READ, NOTIFY = changed)]
        #[qproperty(QString, source_statuses_json, cxx_name = "sourceStatusesJson", READ, NOTIFY = changed)]
        #[qproperty(QString, status, READ, NOTIFY = changed)]
        #[qproperty(bool, busy, READ, NOTIFY = changed)]
        #[qproperty(QString, kazumi_plugins_json, cxx_name = "kazumiPluginsJson", READ, NOTIFY = changed)]
        #[qproperty(QString, kazumi_subscriptions_json, cxx_name = "kazumiSubscriptionsJson", READ, NOTIFY = changed)]
        #[qproperty(QString, kazumi_plugin_error, cxx_name = "kazumiPluginError", READ, NOTIFY = changed)]
        #[qproperty(bool, kazumi_plugin_busy, cxx_name = "kazumiPluginBusy", READ, NOTIFY = changed)]
        #[qproperty(QString, subscriptions_json, cxx_name = "subscriptionsJson", READ, NOTIFY = changed)]
        #[qproperty(QString, subscription_error, cxx_name = "subscriptionError", READ, NOTIFY = changed)]
        #[qproperty(bool, subscription_busy, cxx_name = "subscriptionBusy", READ, NOTIFY = changed)]
        #[qproperty(i32, subject_id, cxx_name = "subjectId", READ, NOTIFY = changed)]
        #[qproperty(i32, episode, READ, NOTIFY = changed)]
        #[qproperty(i32, source_episode, cxx_name = "sourceEpisode", READ, NOTIFY = changed)]
        #[qproperty(bool, anibt_enabled, cxx_name = "anibtEnabled", READ, NOTIFY = changed)]
        #[qproperty(bool, animegarden_enabled, cxx_name = "animegardenEnabled", READ, NOTIFY = changed)]
        #[qproperty(bool, mikan_by_id_enabled, cxx_name = "mikanByIdEnabled", READ, NOTIFY = changed)]
        #[qproperty(bool, dmhy_enabled, cxx_name = "dmhyEnabled", READ, NOTIFY = changed)]
        #[qproperty(bool, mikan_enabled, cxx_name = "mikanEnabled", READ, NOTIFY = changed)]
        #[qproperty(bool, nyaa_enabled, cxx_name = "nyaaEnabled", READ, NOTIFY = changed)]
        #[qproperty(bool, builtin_sources_enabled, cxx_name = "builtinSourcesEnabled", READ, NOTIFY = changed)]
        #[qproperty(bool, kazumi_enabled, cxx_name = "kazumiEnabled", READ, NOTIFY = changed)]
        #[qproperty(bool, animeko_enabled, cxx_name = "animekoEnabled", READ, NOTIFY = changed)]
        #[qproperty(QString, playback_priority, cxx_name = "playbackPriority", READ, NOTIFY = changed)]
        type Source = super::SourceRust;

        #[qsignal]
        fn changed(self: Pin<&mut Self>);

        #[qinvokable]
        fn search(
            self: Pin<&mut Self>,
            subject_id: i32,
            episode: i32,
            source_episode: i32,
            episode_offset: i32,
            titles_json: QString,
        );

        #[qinvokable]
        #[cxx_name = "searchScoped"]
        fn search_scoped(
            self: Pin<&mut Self>,
            subject_id: i32,
            episode: i32,
            source_episode: i32,
            episode_offset: i32,
            titles_json: QString,
            scope: QString,
        );

        #[qinvokable]
        fn clear(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "setBuiltinSourcesEnabled"]
        fn set_builtin_sources_enabled(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setDmhyEnabled"]
        fn set_dmhy_enabled(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setAnibtEnabled"]
        fn set_anibt_enabled(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setAnimegardenEnabled"]
        fn set_animegarden_enabled(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setMikanByIdEnabled"]
        fn set_mikan_by_id_enabled(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setMikanEnabled"]
        fn set_mikan_enabled(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setNyaaEnabled"]
        fn set_nyaa_enabled(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setKazumiEnabled"]
        fn set_kazumi_enabled(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setAnimekoEnabled"]
        fn set_animeko_enabled(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setPlaybackPriority"]
        fn set_playback_priority(self: Pin<&mut Self>, value: QString);

        #[qinvokable]
        #[cxx_name = "addKazumiPlugin"]
        fn add_kazumi_plugin(self: Pin<&mut Self>, input: QString);

        #[qinvokable]
        #[cxx_name = "refreshKazumiPlugin"]
        fn refresh_kazumi_plugin(self: Pin<&mut Self>, id: QString);

        #[qinvokable]
        #[cxx_name = "refreshAllKazumiPlugins"]
        fn refresh_all_kazumi_plugins(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "removeKazumiPlugin"]
        fn remove_kazumi_plugin(self: Pin<&mut Self>, id: QString);

        #[qinvokable]
        #[cxx_name = "setKazumiPluginEnabled"]
        fn set_kazumi_plugin_enabled(self: Pin<&mut Self>, id: QString, enabled: bool);

        #[qinvokable]
        #[cxx_name = "refreshKazumiSubscription"]
        fn refresh_kazumi_subscription(self: Pin<&mut Self>, id: QString);

        #[qinvokable]
        #[cxx_name = "removeKazumiSubscription"]
        fn remove_kazumi_subscription(self: Pin<&mut Self>, id: QString);

        #[qinvokable]
        #[cxx_name = "setKazumiSubscriptionEnabled"]
        fn set_kazumi_subscription_enabled(self: Pin<&mut Self>, id: QString, enabled: bool);

        #[qinvokable]
        #[cxx_name = "addSubscription"]
        fn add_subscription(self: Pin<&mut Self>, url: QString);

        #[qinvokable]
        #[cxx_name = "refreshSubscription"]
        fn refresh_subscription(self: Pin<&mut Self>, id: QString);

        #[qinvokable]
        #[cxx_name = "refreshAllSubscriptions"]
        fn refresh_all_subscriptions(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "removeSubscription"]
        fn remove_subscription(self: Pin<&mut Self>, id: QString);

        #[qinvokable]
        #[cxx_name = "setSubscriptionSourceEnabled"]
        fn set_subscription_source_enabled(
            self: Pin<&mut Self>,
            source_ref: QString,
            enabled: bool,
        );

        #[qinvokable]
        fn tick(self: Pin<&mut Self>);

        #[qinvokable]
        fn shutdown(self: &Self);
    }
}

pub struct SourceRust {
    releases_json: QString,
    candidates_json: QString,
    error: QString,
    note: QString,
    source_statuses_json: QString,
    status: QString,
    busy: bool,
    kazumi_plugins_json: QString,
    kazumi_subscriptions_json: QString,
    kazumi_plugin_error: QString,
    kazumi_plugin_busy: bool,
    kazumi_plugin_pending: usize,
    subscriptions_json: QString,
    subscription_error: QString,
    subscription_busy: bool,
    subscription_pending: usize,
    subject_id: i32,
    episode: i32,
    source_episode: i32,
    events: Arc<Mutex<Vec<Event>>>,
    worker: Option<SourceWorker>,
    sender: Option<Sender<Command>>,
    generation: u64,
    prefs: crate::source_prefs::SourcePrefsStore,
    enabled: SourceProviders,
    builtin_sources_enabled: bool,
    anibt_enabled: bool,
    animegarden_enabled: bool,
    mikan_by_id_enabled: bool,
    dmhy_enabled: bool,
    mikan_enabled: bool,
    nyaa_enabled: bool,
    kazumi_enabled: bool,
    animeko_enabled: bool,
    playback_priority: QString,
}

enum Command {
    Search {
        subject_id: i32,
        episode: i32,
        source_episode: i32,
        episode_offset: i32,
        titles: Vec<String>,
        generation: u64,
        enabled: SourceProviders,
        scope: SearchScope,
    },
    AddKazumiPlugin {
        input: String,
    },
    RefreshKazumiPlugin {
        id: String,
    },
    RefreshAllKazumiPlugins,
    RemoveKazumiPlugin {
        id: String,
    },
    SetKazumiPluginEnabled {
        id: String,
        enabled: bool,
    },
    RefreshKazumiSubscription {
        id: String,
    },
    RemoveKazumiSubscription {
        id: String,
    },
    SetKazumiSubscriptionEnabled {
        id: String,
        enabled: bool,
    },
    AddSubscription {
        url: String,
    },
    RefreshSubscription {
        id: String,
    },
    RefreshAllSubscriptions,
    RemoveSubscription {
        id: String,
    },
    SetSubscriptionSourceEnabled {
        source_ref: String,
        enabled: bool,
    },
    SetKazumiEnabled {
        enabled: bool,
    },
    SetAnimekoEnabled {
        enabled: bool,
    },
    Shutdown,
}

enum Event {
    Search {
        generation: u64,
        releases: Option<Vec<Release>>,
        note: Option<String>,
        error: Option<String>,
        statuses: Vec<SourceStatus>,
    },
    Partial {
        generation: u64,
        releases: Vec<Release>,
        completed: usize,
        total: usize,
    },
    KazumiPlugins {
        snapshot_json: String,
        subscriptions_json: String,
        finished: bool,
        error: Option<String>,
    },
    Subscriptions {
        snapshot_json: String,
        finished: bool,
        error: Option<String>,
    },
}

enum SourceSwitch {
    AniBT,
    AnimeGarden,
    MikanById,
    Dmhy,
    Mikan,
    Nyaa,
}

impl Default for SourceRust {
    fn default() -> Self {
        let events = Arc::new(Mutex::new(Vec::new()));
        let prefs = crate::source_prefs::SourcePrefsStore::new();
        let mut worker =
            SourceWorker::from_state(load_kazumi_state(), source_subscriptions::load_records());
        worker.kazumi_enabled = prefs.prefs().kazumi;
        worker.animeko_enabled = prefs.prefs().animeko;
        worker.publish();
        let kazumi_plugins_json = worker.kazumi_plugins_json();
        let kazumi_subscriptions_json = worker.kazumi_subscriptions_json();
        let subscriptions_json = worker.subscription_snapshot_json();
        let enabled = prefs.prefs().configured_providers();
        let builtin_sources_enabled = prefs.prefs().builtin;
        let kazumi_enabled = prefs.prefs().kazumi;
        let animeko_enabled = prefs.prefs().animeko;
        let playback_priority = prefs.prefs().playback_priority;
        Self {
            releases_json: QString::from("[]"),
            candidates_json: QString::from("[]"),
            error: QString::default(),
            note: QString::default(),
            source_statuses_json: QString::from("[]"),
            status: QString::from("选择集数后搜索资源"),
            busy: false,
            kazumi_plugins_json: QString::from(kazumi_plugins_json.as_str()),
            kazumi_subscriptions_json: QString::from(kazumi_subscriptions_json.as_str()),
            kazumi_plugin_error: QString::default(),
            kazumi_plugin_busy: false,
            kazumi_plugin_pending: 0,
            subscriptions_json: QString::from(subscriptions_json.as_str()),
            subscription_error: QString::default(),
            subscription_busy: false,
            subscription_pending: 0,
            subject_id: 0,
            episode: 0,
            source_episode: 0,
            events,
            worker: Some(worker),
            sender: None,
            generation: 0,
            enabled,
            builtin_sources_enabled,
            anibt_enabled: enabled.anibt,
            animegarden_enabled: enabled.animegarden,
            mikan_by_id_enabled: enabled.mikan_by_id,
            dmhy_enabled: enabled.dmhy,
            mikan_enabled: enabled.mikan,
            nyaa_enabled: enabled.nyaa,
            kazumi_enabled,
            animeko_enabled,
            playback_priority: QString::from(playback_priority.as_str()),
            prefs,
        }
    }
}

impl SourceRust {
    /// 首次需要发送命令时才启动后台线程。
    fn sender(&mut self) -> &Sender<Command> {
        if self.sender.is_none() {
            let worker = self.worker.take().expect("资源搜索 worker 已启动");
            self.sender = Some(spawn(Arc::clone(&self.events), worker));
        }
        self.sender.as_ref().expect("资源搜索 worker 已启动")
    }

    fn prefs_snapshot(&self) -> SourcePrefs {
        SourcePrefs {
            builtin: self.builtin_sources_enabled,
            anibt: self.enabled.anibt,
            animegarden: self.enabled.animegarden,
            mikan_by_id: self.enabled.mikan_by_id,
            dmhy: self.enabled.dmhy,
            mikan: self.enabled.mikan,
            nyaa: self.enabled.nyaa,
            kazumi: self.kazumi_enabled,
            animeko: self.animeko_enabled,
            playback_priority: PlaybackPriority::parse(&self.playback_priority.to_string()),
        }
    }

    fn persist_prefs(&mut self) {
        if let Err(error) = self.prefs.save(self.prefs_snapshot()) {
            eprintln!("[mocchi] 写入搜源设置失败：{error}");
        }
    }

    fn plan_preferences(&self) -> PlanPreferences {
        PlanPreferences::for_subject(
            self.subject_id,
            PlaybackPriority::parse(&self.playback_priority.to_string()),
        )
    }
}

impl qobject::Source {
    fn notify(mut self: Pin<&mut Self>) {
        self.as_mut().changed();
    }

    pub fn search(
        mut self: Pin<&mut Self>,
        subject_id: i32,
        episode: i32,
        source_episode: i32,
        episode_offset: i32,
        titles_json: QString,
    ) {
        self.as_mut().start_search(
            subject_id,
            episode,
            source_episode,
            episode_offset,
            titles_json,
            SearchScope::All,
        );
    }

    pub fn search_scoped(
        mut self: Pin<&mut Self>,
        subject_id: i32,
        episode: i32,
        source_episode: i32,
        episode_offset: i32,
        titles_json: QString,
        scope: QString,
    ) {
        self.as_mut().start_search(
            subject_id,
            episode,
            source_episode,
            episode_offset,
            titles_json,
            SearchScope::parse(&scope.to_string()),
        );
    }

    fn start_search(
        mut self: Pin<&mut Self>,
        subject_id: i32,
        episode: i32,
        source_episode: i32,
        episode_offset: i32,
        titles_json: QString,
        scope: SearchScope,
    ) {
        let titles = serde_json::from_str::<Vec<String>>(&titles_json.to_string())
            .unwrap_or_default()
            .into_iter()
            .map(|title| title.trim().to_owned())
            .filter(|title| !title.is_empty())
            .collect::<Vec<_>>();

        {
            let mut rust = self.as_mut().rust_mut();
            rust.generation = rust.generation.wrapping_add(1);
            rust.subject_id = subject_id;
            rust.episode = episode;
            rust.source_episode = source_episode;
            rust.busy = true;
            rust.error = QString::default();
            rust.note = QString::default();
            rust.source_statuses_json = QString::from("[]");
            rust.releases_json = QString::from("[]");
            rust.candidates_json = QString::from("[]");
            let status = match scope {
                SearchScope::All => "正在搜索资源…",
                SearchScope::Bt => "正在搜索 BT 资源…",
                SearchScope::Stream => "正在搜索流媒体线路…",
            };
            rust.status = QString::from(status);
            let command = Command::Search {
                subject_id,
                episode,
                source_episode,
                episode_offset,
                titles,
                generation: rust.generation,
                enabled: rust.prefs.prefs().providers(),
                scope,
            };
            if rust.sender().send(command).is_err() {
                rust.busy = false;
                rust.status = QString::from("资源搜索服务已停止");
                rust.error = QString::from("资源搜索服务已停止");
            }
        }
        self.as_mut().notify();
    }

    pub fn clear(mut self: Pin<&mut Self>) {
        {
            let mut rust = self.as_mut().rust_mut();
            rust.generation = rust.generation.wrapping_add(1);
            rust.busy = false;
            rust.releases_json = QString::from("[]");
            rust.candidates_json = QString::from("[]");
            rust.error = QString::default();
            rust.note = QString::default();
            rust.source_statuses_json = QString::from("[]");
            rust.status = QString::from("选择集数后搜索资源");
        }
        self.as_mut().notify();
    }

    fn set_source_enabled(mut self: Pin<&mut Self>, which: SourceSwitch, enabled: bool) {
        {
            let mut rust = self.as_mut().rust_mut();
            let current = match which {
                SourceSwitch::AniBT => rust.enabled.anibt,
                SourceSwitch::AnimeGarden => rust.enabled.animegarden,
                SourceSwitch::MikanById => rust.enabled.mikan_by_id,
                SourceSwitch::Dmhy => rust.enabled.dmhy,
                SourceSwitch::Mikan => rust.enabled.mikan,
                SourceSwitch::Nyaa => rust.enabled.nyaa,
            };
            if current == enabled {
                return;
            }
            match which {
                SourceSwitch::AniBT => rust.enabled.anibt = enabled,
                SourceSwitch::AnimeGarden => rust.enabled.animegarden = enabled,
                SourceSwitch::MikanById => rust.enabled.mikan_by_id = enabled,
                SourceSwitch::Dmhy => rust.enabled.dmhy = enabled,
                SourceSwitch::Mikan => rust.enabled.mikan = enabled,
                SourceSwitch::Nyaa => rust.enabled.nyaa = enabled,
            }
            rust.anibt_enabled = rust.enabled.anibt;
            rust.animegarden_enabled = rust.enabled.animegarden;
            rust.mikan_by_id_enabled = rust.enabled.mikan_by_id;
            rust.dmhy_enabled = rust.enabled.dmhy;
            rust.mikan_enabled = rust.enabled.mikan;
            rust.nyaa_enabled = rust.enabled.nyaa;
            rust.persist_prefs();
        }
        self.as_mut().notify();
    }

    pub fn set_builtin_sources_enabled(mut self: Pin<&mut Self>, enabled: bool) {
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.builtin_sources_enabled == enabled {
                return;
            }
            rust.builtin_sources_enabled = enabled;
            rust.persist_prefs();
        }
        self.as_mut().notify();
    }

    pub fn set_anibt_enabled(self: Pin<&mut Self>, enabled: bool) {
        self.set_source_enabled(SourceSwitch::AniBT, enabled);
    }

    pub fn set_animegarden_enabled(self: Pin<&mut Self>, enabled: bool) {
        self.set_source_enabled(SourceSwitch::AnimeGarden, enabled);
    }

    pub fn set_mikan_by_id_enabled(self: Pin<&mut Self>, enabled: bool) {
        self.set_source_enabled(SourceSwitch::MikanById, enabled);
    }

    pub fn set_dmhy_enabled(self: Pin<&mut Self>, enabled: bool) {
        self.set_source_enabled(SourceSwitch::Dmhy, enabled);
    }

    pub fn set_mikan_enabled(self: Pin<&mut Self>, enabled: bool) {
        self.set_source_enabled(SourceSwitch::Mikan, enabled);
    }

    pub fn set_nyaa_enabled(self: Pin<&mut Self>, enabled: bool) {
        self.set_source_enabled(SourceSwitch::Nyaa, enabled);
    }

    fn set_extension_enabled(mut self: Pin<&mut Self>, kazumi: bool, enabled: bool) {
        {
            let mut rust = self.as_mut().rust_mut();
            let current = if kazumi {
                rust.kazumi_enabled
            } else {
                rust.animeko_enabled
            };
            if current == enabled {
                return;
            }
            if kazumi {
                rust.kazumi_enabled = enabled;
            } else {
                rust.animeko_enabled = enabled;
            }
            rust.persist_prefs();
            let command = if kazumi {
                Command::SetKazumiEnabled { enabled }
            } else {
                Command::SetAnimekoEnabled { enabled }
            };
            if rust.sender().send(command).is_err() {
                eprintln!("[mocchi] 资源搜索服务已停止");
            }
        }
        self.as_mut().notify();
    }

    pub fn set_kazumi_enabled(self: Pin<&mut Self>, enabled: bool) {
        self.set_extension_enabled(true, enabled);
    }

    pub fn set_animeko_enabled(self: Pin<&mut Self>, enabled: bool) {
        self.set_extension_enabled(false, enabled);
    }

    pub fn set_playback_priority(mut self: Pin<&mut Self>, value: QString) {
        let priority = PlaybackPriority::parse(&value.to_string());
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.playback_priority.to_string() == priority.as_str() {
                return;
            }
            rust.playback_priority = QString::from(priority.as_str());
            rust.persist_prefs();
        }
        self.as_mut().notify();
    }

    fn begin_kazumi_request(mut self: Pin<&mut Self>, command: Command) {
        {
            let mut rust = self.as_mut().rust_mut();
            rust.kazumi_plugin_pending = rust.kazumi_plugin_pending.saturating_add(1);
            rust.kazumi_plugin_busy = true;
            rust.kazumi_plugin_error = QString::default();
            if rust.sender().send(command).is_err() {
                rust.kazumi_plugin_pending = rust.kazumi_plugin_pending.saturating_sub(1);
                rust.kazumi_plugin_busy = rust.kazumi_plugin_pending > 0;
                rust.kazumi_plugin_error = QString::from("资源搜索服务已停止");
            }
        }
        self.as_mut().notify();
    }

    pub fn add_kazumi_plugin(mut self: Pin<&mut Self>, input: QString) {
        self.as_mut()
            .begin_kazumi_request(Command::AddKazumiPlugin {
                input: input.to_string(),
            });
    }

    pub fn refresh_kazumi_plugin(mut self: Pin<&mut Self>, id: QString) {
        self.as_mut()
            .begin_kazumi_request(Command::RefreshKazumiPlugin { id: id.to_string() });
    }

    pub fn refresh_all_kazumi_plugins(mut self: Pin<&mut Self>) {
        self.as_mut()
            .begin_kazumi_request(Command::RefreshAllKazumiPlugins);
    }

    pub fn remove_kazumi_plugin(mut self: Pin<&mut Self>, id: QString) {
        self.as_mut()
            .begin_kazumi_request(Command::RemoveKazumiPlugin { id: id.to_string() });
    }

    pub fn set_kazumi_plugin_enabled(mut self: Pin<&mut Self>, id: QString, enabled: bool) {
        self.as_mut()
            .begin_kazumi_request(Command::SetKazumiPluginEnabled {
                id: id.to_string(),
                enabled,
            });
    }

    pub fn refresh_kazumi_subscription(mut self: Pin<&mut Self>, id: QString) {
        self.as_mut()
            .begin_kazumi_request(Command::RefreshKazumiSubscription { id: id.to_string() });
    }

    pub fn remove_kazumi_subscription(mut self: Pin<&mut Self>, id: QString) {
        self.as_mut()
            .begin_kazumi_request(Command::RemoveKazumiSubscription { id: id.to_string() });
    }

    pub fn set_kazumi_subscription_enabled(mut self: Pin<&mut Self>, id: QString, enabled: bool) {
        self.as_mut()
            .begin_kazumi_request(Command::SetKazumiSubscriptionEnabled {
                id: id.to_string(),
                enabled,
            });
    }

    fn begin_subscription_request(mut self: Pin<&mut Self>, command: Command) {
        {
            let mut rust = self.as_mut().rust_mut();
            rust.subscription_pending = rust.subscription_pending.saturating_add(1);
            rust.subscription_busy = true;
            rust.subscription_error = QString::default();
            if rust.sender().send(command).is_err() {
                rust.subscription_pending = rust.subscription_pending.saturating_sub(1);
                rust.subscription_busy = rust.subscription_pending > 0;
                rust.subscription_error = QString::from("资源搜索服务已停止");
            }
        }
        self.as_mut().notify();
    }

    pub fn add_subscription(mut self: Pin<&mut Self>, url: QString) {
        self.as_mut()
            .begin_subscription_request(Command::AddSubscription {
                url: url.to_string(),
            });
    }

    pub fn refresh_subscription(mut self: Pin<&mut Self>, id: QString) {
        self.as_mut()
            .begin_subscription_request(Command::RefreshSubscription { id: id.to_string() });
    }

    pub fn refresh_all_subscriptions(mut self: Pin<&mut Self>) {
        self.as_mut()
            .begin_subscription_request(Command::RefreshAllSubscriptions);
    }

    pub fn remove_subscription(mut self: Pin<&mut Self>, id: QString) {
        self.as_mut()
            .begin_subscription_request(Command::RemoveSubscription { id: id.to_string() });
    }

    pub fn set_subscription_source_enabled(
        mut self: Pin<&mut Self>,
        source_ref: QString,
        enabled: bool,
    ) {
        self.as_mut()
            .begin_subscription_request(Command::SetSubscriptionSourceEnabled {
                source_ref: source_ref.to_string(),
                enabled,
            });
    }

    pub fn tick(mut self: Pin<&mut Self>) {
        let events = {
            let this = self.as_ref();
            let rust = this.rust();
            let mut guard = rust.events.lock().unwrap_or_else(|err| err.into_inner());
            std::mem::take(&mut *guard)
        };
        if events.is_empty() {
            return;
        }

        // 一轮搜索会按资源站陆续推送 Partial；同一 tick 内只保留最新一条。
        // 若最终 Search 已到达，则这一批里的 Partial 都不必再排序和序列化。
        let current_generation = self.as_ref().rust().generation;
        let final_arrived = events.iter().any(|event| {
            matches!(
                event,
                Event::Search { generation, .. } if *generation == current_generation
            )
        });
        let last_partial = events.iter().rposition(|event| {
            matches!(
                event,
                Event::Partial { generation, .. } if *generation == current_generation
            )
        });
        let mut filtered = Vec::with_capacity(events.len());
        for (index, event) in events.into_iter().enumerate() {
            let stale_partial = match &event {
                Event::Partial { generation, .. } if *generation == current_generation => {
                    final_arrived || Some(index) != last_partial
                }
                _ => false,
            };
            if !stale_partial {
                filtered.push(event);
            }
        }

        {
            let mut rust = self.as_mut().rust_mut();
            let mut preferences: Option<PlanPreferences> = None;
            for event in filtered {
                match event {
                    Event::Search {
                        generation,
                        releases,
                        note,
                        error,
                        statuses,
                    } => {
                        if generation != rust.generation {
                            continue;
                        }
                        rust.busy = false;
                        rust.error = QString::from(error.unwrap_or_default().as_str());
                        rust.note = QString::from(note.unwrap_or_default().as_str());
                        rust.source_statuses_json = source_statuses_json(&statuses);
                        match releases {
                            Some(releases) => {
                                rust.status =
                                    QString::from(format!("{} 个候选", releases.len()).as_str());
                                let preferences =
                                    preferences.get_or_insert_with(|| rust.plan_preferences());
                                rust.candidates_json =
                                    candidate_preview_json(&releases, preferences);
                                rust.releases_json = json_qstring(&releases);
                            }
                            None => {
                                rust.status = QString::from("资源搜索失败");
                                rust.releases_json = QString::from("[]");
                                rust.candidates_json = QString::from("[]");
                            }
                        }
                    }
                    Event::Partial {
                        generation,
                        releases,
                        completed,
                        total,
                    } => {
                        if generation != rust.generation {
                            continue;
                        }
                        rust.status = QString::from(
                            format!(
                                "已找到 {} 个候选 · 已查询 {completed}/{total} 个资源站",
                                releases.len()
                            )
                            .as_str(),
                        );
                        let preferences =
                            preferences.get_or_insert_with(|| rust.plan_preferences());
                        rust.candidates_json = candidate_preview_json(&releases, preferences);
                        rust.releases_json = json_qstring(&releases);
                    }
                    Event::KazumiPlugins {
                        snapshot_json,
                        subscriptions_json,
                        finished,
                        error,
                    } => {
                        rust.kazumi_plugins_json = QString::from(snapshot_json.as_str());
                        rust.kazumi_subscriptions_json = QString::from(subscriptions_json.as_str());
                        rust.kazumi_plugin_error =
                            QString::from(error.unwrap_or_default().as_str());
                        if finished {
                            rust.kazumi_plugin_pending =
                                rust.kazumi_plugin_pending.saturating_sub(1);
                        }
                        rust.kazumi_plugin_busy = rust.kazumi_plugin_pending > 0;
                    }
                    Event::Subscriptions {
                        snapshot_json,
                        finished,
                        error,
                    } => {
                        rust.subscriptions_json = QString::from(snapshot_json.as_str());
                        rust.subscription_error = QString::from(error.unwrap_or_default().as_str());
                        if finished {
                            rust.subscription_pending = rust.subscription_pending.saturating_sub(1);
                        }
                        rust.subscription_busy = rust.subscription_pending > 0;
                    }
                }
            }
        }
        self.as_mut().notify();
    }

    pub fn shutdown(&self) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(Command::Shutdown);
        }
    }
}

fn json_qstring<T: Serialize>(value: &T) -> QString {
    let text = serde_json::to_string(value).unwrap_or_else(|_| "[]".to_owned());
    QString::from(text.as_str())
}

fn source_statuses_json(statuses: &[SourceStatus]) -> QString {
    let items = statuses
        .iter()
        .map(|status| {
            let kind = match status.kind {
                SourceStatusKind::Found => "found",
                SourceStatusKind::Empty => "empty",
                SourceStatusKind::NeedsVerification => "needsVerification",
                SourceStatusKind::Timeout => "timeout",
                SourceStatusKind::Failed => "failed",
            };
            serde_json::json!({
                "name": status.name,
                "kind": kind,
                "detail": status.detail,
            })
        })
        .collect::<Vec<_>>();
    QString::from(
        serde_json::to_string(&items)
            .unwrap_or_else(|_| "[]".to_owned())
            .as_str(),
    )
}

fn candidate_preview_json(releases: &[Release], preferences: &PlanPreferences) -> QString {
    let candidates = source_plan::from_releases_with_preferences(
        releases,
        CANDIDATE_PREVIEW_LIMIT,
        CANDIDATE_PREVIEW_LIMIT,
        preferences,
    );
    let items = candidates
        .iter()
        .enumerate()
        .map(|(index, candidate)| {
            serde_json::json!({
                "index": index,
                "key": candidate.key,
                "label": candidate.label,
                "title": candidate.title,
                "groupKey": candidate.group_key,
                "groupLabel": candidate.group_label,
                "iconUrl": candidate.icon_url,
                "subjectUrl": candidate.subject_url,
                "channel": candidate.channel,
                "detail": candidate.detail,
                "preferred": candidate.preferred,
                "demoted": candidate.demoted,
                "active": false,
            })
        })
        .collect::<Vec<_>>();
    QString::from(
        serde_json::to_string(&items)
            .unwrap_or_else(|_| "[]".to_owned())
            .as_str(),
    )
}

struct ProviderHandle {
    inner: Box<dyn Provider>,
}

struct SharedProvider(Arc<ProviderHandle>);

impl Provider for SharedProvider {
    fn search(&self, query: &SourceQuery) -> Result<SearchOutcome, SourceError> {
        self.0.inner.search(query)
    }

    fn search_with_deadline(
        &self,
        query: &SourceQuery,
        deadline: Instant,
    ) -> Result<SearchOutcome, SourceError> {
        self.0.inner.search_with_deadline(query, deadline)
    }

    fn magnet(&self, release: &Release) -> Result<String, SourceError> {
        self.0.inner.magnet(release)
    }
}

struct ManagedKazumiPlugin {
    record: KazumiPluginRecord,
    supported: bool,
    reason: String,
    provider: Option<Arc<ProviderHandle>>,
}

fn manage_kazumi_plugin(record: KazumiPluginRecord) -> ManagedKazumiPlugin {
    let source_ref = format!("kz:{}", record.id);
    let parsed = serde_json::from_str::<serde_json::Value>(&record.rule_json)
        .map_err(|error| format!("规则 JSON 无效：{error}"))
        .and_then(|value| KazumiRule::from_value(&value).map_err(|error| error.message()));
    let (provider, supported, reason) = match parsed {
        Ok(rule) => match build_kazumi_provider(&source_ref, &rule) {
            Ok(provider) => (
                Some(Arc::new(ProviderHandle { inner: provider })),
                true,
                String::new(),
            ),
            Err(error) => (None, false, error.message()),
        },
        Err(error) => (None, false, error),
    };
    ManagedKazumiPlugin {
        record,
        supported,
        reason,
        provider,
    }
}

fn subscription_is_enabled(
    subscriptions: &[KazumiSubscriptionRecord],
    subscription_id: &str,
) -> bool {
    if subscription_id.trim().is_empty() {
        return true;
    }
    subscriptions
        .iter()
        .find(|subscription| subscription.id == subscription_id)
        .map(|subscription| subscription.enabled)
        .unwrap_or(true)
}

fn kazumi_plugins_snapshot_json(
    plugins: &[ManagedKazumiPlugin],
    subscriptions: &[KazumiSubscriptionRecord],
) -> String {
    let items = plugins
        .iter()
        .map(|plugin| {
            let subscription_enabled =
                subscription_is_enabled(subscriptions, &plugin.record.subscription_id);
            let subscription_name = subscriptions
                .iter()
                .find(|subscription| subscription.id == plugin.record.subscription_id)
                .map(|subscription| subscription.name.clone())
                .unwrap_or_default();
            serde_json::json!({
                "id": plugin.record.id,
                "name": plugin.record.name,
                "version": plugin.record.version,
                "api": plugin.record.api,
                "search_mode": plugin.record.search_mode,
                "chapter_mode": plugin.record.chapter_mode,
                "source_url": plugin.record.source_url,
                "subscription_id": plugin.record.subscription_id,
                "subscription_name": subscription_name,
                "subscription_enabled": subscription_enabled,
                "own_enabled": plugin.record.enabled,
                "enabled": plugin.record.enabled && subscription_enabled,
                "supported": plugin.supported,
                "reason": plugin.reason,
                "updated_at": plugin.record.updated_at,
                "error": plugin.record.error,
            })
        })
        .collect::<Vec<_>>();
    serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_owned())
}

fn kazumi_subscriptions_snapshot_json(
    plugins: &[ManagedKazumiPlugin],
    subscriptions: &[KazumiSubscriptionRecord],
) -> String {
    let items = subscriptions
        .iter()
        .map(|subscription| {
            let mut rule_count = 0usize;
            let mut enabled_rule_count = 0usize;
            for plugin in plugins {
                if plugin.record.subscription_id != subscription.id {
                    continue;
                }
                rule_count += 1;
                if plugin.record.enabled && plugin.supported {
                    enabled_rule_count += 1;
                }
            }
            serde_json::json!({
                "id": subscription.id,
                "url": subscription.url,
                "name": subscription.name,
                "enabled": subscription.enabled,
                "rule_count": rule_count,
                "enabled_rule_count": enabled_rule_count,
                "updated_at": subscription.updated_at,
                "error": subscription.error,
            })
        })
        .collect::<Vec<_>>();
    serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_owned())
}

fn json_field_string(value: &serde_json::Value, key: &str) -> String {
    match value.get(key) {
        Some(serde_json::Value::String(text)) => text.trim().to_owned(),
        Some(serde_json::Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

fn kazumi_mode(value: &serde_json::Value, key: &str) -> String {
    if json_field_string(value, key).eq_ignore_ascii_case("api") {
        "api".to_owned()
    } else {
        "xpath".to_owned()
    }
}

fn kazumi_subscription_name(repository: &str) -> String {
    let Ok(url) = url::Url::parse(repository) else {
        return repository.to_owned();
    };
    let host = url.host_str().unwrap_or_default();
    let path = url.path().trim_matches('/');
    if path.is_empty() {
        host.to_owned()
    } else {
        format!("{host}/{path}")
    }
}

fn build_kazumi_record(
    value: &serde_json::Value,
    source_url: Option<String>,
    subscription_id: String,
    existing: Option<&KazumiPluginRecord>,
) -> Result<KazumiPluginRecord, String> {
    if !value.is_object() {
        return Err("规则必须是 JSON 对象".to_owned());
    }
    KazumiRule::from_value(value).map_err(|error| error.message())?;
    let name = json_field_string(value, "name");
    if name.is_empty() {
        return Err("规则名称不能为空".to_owned());
    }
    let id = kazumi_plugin_id(&name);
    let existing = existing.filter(|record| record.id == id);
    let api = {
        let api = json_field_string(value, "api");
        if api.is_empty() {
            "1".to_owned()
        } else {
            api
        }
    };
    let rule_json =
        serde_json::to_string(value).map_err(|error| format!("规则序列化失败：{error}"))?;
    Ok(KazumiPluginRecord {
        id,
        source_url: source_url
            .or_else(|| existing.map(|record| record.source_url.clone()))
            .unwrap_or_default(),
        subscription_id,
        name,
        version: json_field_string(value, "version"),
        api,
        search_mode: kazumi_mode(value, "searchMode"),
        chapter_mode: kazumi_mode(value, "chapterMode"),
        rule_json,
        enabled: existing.map(|record| record.enabled).unwrap_or(true),
        updated_at: crate::store::now_secs(),
        error: String::new(),
    })
}

fn normalize_kazumi_url(raw: &str) -> Result<String, String> {
    let url = raw.trim();
    if url.is_empty() {
        return Err("请输入 Kazumi 规则地址".to_owned());
    }
    let parsed = url::Url::parse(url).map_err(|error| format!("规则地址格式不正确：{error}"))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("规则地址需要以 http:// 或 https:// 开头".to_owned());
    }
    if parsed.host_str().is_none() {
        return Err("规则地址缺少主机名".to_owned());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("规则地址不能包含用户名或密码".to_owned());
    }
    Ok(url.to_owned())
}

fn kazumi_repository_from_url(url: &url::Url) -> Result<String, String> {
    let path = url.path();
    let last_segment = path.rsplit('/').next().unwrap_or_default();
    let base_path = if last_segment.is_empty() {
        path.to_owned()
    } else if last_segment.eq_ignore_ascii_case("index.json") || last_segment.contains('.') {
        path[..path.len() - last_segment.len()].to_owned()
    } else {
        format!("{path}/")
    };
    let mut base = url.clone();
    base.set_query(None);
    base.set_fragment(None);
    base.set_path(&base_path);
    normalize_repository_url(base.as_str())
}

fn is_kazumi_repository_url(url: &url::Url) -> bool {
    let path = url.path();
    let last_segment = path.rsplit('/').next().unwrap_or_default();
    path.ends_with('/')
        || last_segment.eq_ignore_ascii_case("index.json")
        || !last_segment.contains('.')
}

fn looks_like_kazumi_catalog(items: &[serde_json::Value]) -> bool {
    let mut catalog_like = 0usize;
    let mut rule_like = 0usize;
    for item in items {
        let Some(object) = item.as_object() else {
            continue;
        };
        let has_rule_fields = [
            "baseURL",
            "searchURL",
            "searchMode",
            "searchList",
            "searchName",
            "searchResult",
            "searchApiConfig",
            "chapterMode",
            "chapterApiConfig",
            "chapterRoads",
            "chapterResult",
            "chapterName",
        ]
        .iter()
        .any(|key| object.contains_key(*key));
        let catalog_fields = ["lastUpdate", "useNativePlayer", "antiCrawlerEnabled"]
            .iter()
            .any(|key| object.contains_key(*key));
        let has_identity = object
            .get("name")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|name| !name.trim().is_empty())
            && object.get("version").is_some();
        if has_rule_fields {
            rule_like += 1;
        } else if catalog_fields || has_identity {
            catalog_like += 1;
        }
    }
    catalog_like > 0 && rule_like == 0
}

struct ManagedSource {
    source_id: String,
    source_ref: String,
    name: String,
    description: String,
    icon_url: String,
    factory_id: String,
    version: i64,
    tier: i64,
    enabled: bool,
    supported: bool,
    reason: String,
    arguments: serde_json::Value,
    provider: Option<Arc<ProviderHandle>>,
}

struct ManagedSubscription {
    record: SubscriptionRecord,
    snapshot: Option<AnimekoSubscription>,
    sources: Vec<ManagedSource>,
}

impl ManagedSubscription {
    fn display_name(&self) -> String {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.name.clone())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| self.record.url.clone())
    }
}

fn manage_record(mut record: SubscriptionRecord) -> ManagedSubscription {
    let parsed = record
        .snapshot_json
        .as_deref()
        .and_then(|json| match parse_subscription(json) {
            Ok(subscription) => Some(subscription),
            Err(error) => {
                if record.error.trim().is_empty() {
                    record.error = error.message();
                }
                None
            }
        });
    let mut sources = Vec::new();
    if let Some(subscription) = &parsed {
        for source in &subscription.media_sources {
            sources.push(manage_source(&record, source));
        }
    }
    ManagedSubscription {
        record,
        snapshot: parsed,
        sources,
    }
}

fn manage_source(record: &SubscriptionRecord, source: &AnimekoSource) -> ManagedSource {
    let source_ref = format!("sub:{}:{}", record.id, source.id);
    let enabled = record.enabled.get(&source.id).copied().unwrap_or(true);
    let (provider, supported, reason) = match build_provider(&source_ref, source) {
        Ok(provider) => (
            Some(Arc::new(ProviderHandle { inner: provider })),
            true,
            String::new(),
        ),
        Err(error) => (None, false, error.message()),
    };
    ManagedSource {
        source_id: source.id.clone(),
        source_ref,
        name: source.name().to_owned(),
        description: source.description().to_owned(),
        icon_url: source.icon_url().to_owned(),
        factory_id: source.factory_id.clone(),
        version: source.version,
        tier: source.tier(),
        enabled,
        supported,
        reason,
        arguments: source.arguments.clone(),
        provider,
    }
}

fn subscriptions_snapshot_json(subscriptions: &[ManagedSubscription]) -> String {
    let items = subscriptions
        .iter()
        .map(|subscription| {
            let snapshot = subscription.snapshot.as_ref();
            serde_json::json!({
                "id": subscription.record.id,
                "url": subscription.record.url,
                "name": subscription.display_name(),
                "description": snapshot.and_then(|value| value.description.clone()).unwrap_or_default(),
                "website_url": snapshot.and_then(|value| value.website_url.clone()).unwrap_or_default(),
                "icon_url": snapshot.and_then(|value| value.icon_url.clone()).unwrap_or_default(),
                "updated_at": subscription.record.updated_at,
                "error": subscription.record.error,
                "sources": subscription.sources.iter().map(|source| {
                    serde_json::json!({
                        "id": source.source_id,
                        "source_ref": source.source_ref,
                        "name": source.name,
                        "description": source.description,
                        "icon_url": source.icon_url,
                        "factory_id": source.factory_id,
                        "version": source.version,
                        "tier": source.tier,
                        "enabled": source.enabled,
                        "supported": source.supported,
                        "reason": source.reason,
                    })
                }).collect::<Vec<_>>(),
            })
        })
        .collect::<Vec<_>>();
    serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_owned())
}

fn normalize_subscription_url(raw: &str) -> Result<String, String> {
    let url = raw.trim();
    if url.is_empty() {
        return Err("请输入订阅地址".to_owned());
    }
    let parsed = url::Url::parse(url).map_err(|error| format!("订阅地址格式不正确：{error}"))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("订阅地址需要以 http:// 或 https:// 开头".to_owned());
    }
    if parsed.host_str().is_none() {
        return Err("订阅地址缺少主机名".to_owned());
    }
    Ok(url.to_owned())
}

struct SourceWorker {
    kazumi_plugins: Vec<ManagedKazumiPlugin>,
    kazumi_subscriptions: Vec<KazumiSubscriptionRecord>,
    subscriptions: Vec<ManagedSubscription>,
    kazumi_enabled: bool,
    animeko_enabled: bool,
    revision: u64,
}

impl SourceWorker {
    fn from_state(state: KazumiState, subscription_records: Vec<SubscriptionRecord>) -> Self {
        Self {
            kazumi_plugins: state
                .plugins
                .into_iter()
                .map(manage_kazumi_plugin)
                .collect(),
            kazumi_subscriptions: state.subscriptions,
            subscriptions: subscription_records
                .into_iter()
                .map(manage_record)
                .collect(),
            kazumi_enabled: true,
            animeko_enabled: true,
            revision: 0,
        }
    }

    fn kazumi_plugins_json(&self) -> String {
        kazumi_plugins_snapshot_json(&self.kazumi_plugins, &self.kazumi_subscriptions)
    }

    fn kazumi_subscriptions_json(&self) -> String {
        kazumi_subscriptions_snapshot_json(&self.kazumi_plugins, &self.kazumi_subscriptions)
    }

    fn subscription_snapshot_json(&self) -> String {
        subscriptions_snapshot_json(&self.subscriptions)
    }

    fn publish(&self) {
        publish_registry(self.registered_sources());
    }

    fn registered_sources(&self) -> Vec<RegisteredSource> {
        let mut sources = Vec::new();
        if self.kazumi_enabled {
            for plugin in &self.kazumi_plugins {
                let Ok(arguments) =
                    serde_json::from_str::<serde_json::Value>(&plugin.record.rule_json)
                else {
                    continue;
                };
                if !arguments.is_object() {
                    continue;
                }
                sources.push(RegisteredSource {
                    source_ref: format!("kz:{}", plugin.record.id),
                    factory_id: "kazumi".to_owned(),
                    arguments,
                });
            }
        }
        if self.animeko_enabled {
            for subscription in &self.subscriptions {
                for source in &subscription.sources {
                    sources.push(RegisteredSource {
                        source_ref: source.source_ref.clone(),
                        factory_id: source.factory_id.clone(),
                        arguments: source.arguments.clone(),
                    });
                }
            }
        }
        sources
    }

    fn persist_kazumi(&self) -> Result<(), String> {
        save_kazumi_state(&KazumiState {
            plugins: self
                .kazumi_plugins
                .iter()
                .map(|plugin| plugin.record.clone())
                .collect(),
            subscriptions: self.kazumi_subscriptions.clone(),
        })
    }

    fn subscription_enabled(&self, subscription_id: &str) -> bool {
        subscription_is_enabled(&self.kazumi_subscriptions, subscription_id)
    }

    fn persist_subscriptions(&self) -> Result<(), String> {
        let records = self
            .subscriptions
            .iter()
            .map(|subscription| subscription.record.clone())
            .collect::<Vec<_>>();
        save_records(&records)
    }

    fn collect_providers(
        &self,
        enabled: SourceProviders,
        scope: SearchScope,
    ) -> Vec<(String, Box<dyn Provider>)> {
        let mut providers = if matches!(scope, SearchScope::All | SearchScope::Bt) {
            builtin_providers(enabled)
        } else {
            Vec::new()
        };
        if matches!(scope, SearchScope::All | SearchScope::Stream) && self.kazumi_enabled {
            for plugin in &self.kazumi_plugins {
                if !plugin.record.enabled
                    || !self.subscription_enabled(&plugin.record.subscription_id)
                    || !plugin.supported
                {
                    continue;
                }
                let Some(provider) = &plugin.provider else {
                    continue;
                };
                providers.push((
                    plugin.record.name.clone(),
                    Box::new(SharedProvider(Arc::clone(provider))) as Box<dyn Provider>,
                ));
            }
        }
        if self.animeko_enabled {
            for subscription in &self.subscriptions {
                let subscription_name = subscription.display_name();
                for source in &subscription.sources {
                    if !source.enabled || !source.supported {
                        continue;
                    }
                    let is_bt = source.factory_id == "rss";
                    let included = match scope {
                        SearchScope::All => true,
                        SearchScope::Bt => is_bt,
                        SearchScope::Stream => !is_bt,
                    };
                    if !included {
                        continue;
                    }
                    let Some(provider) = &source.provider else {
                        continue;
                    };
                    providers.push((
                        format!("{subscription_name} · {}", source.name),
                        Box::new(SharedProvider(Arc::clone(provider))) as Box<dyn Provider>,
                    ));
                }
            }
        }
        providers
    }

    fn refresh_subscription_url(&mut self, raw_url: &str) -> Result<(), String> {
        let url = normalize_subscription_url(raw_url)?;
        let fetched = fetch_subscription(&url).map_err(|error| error.message());
        self.apply_subscription_fetch(&url, fetched)
    }

    fn apply_subscription_fetch(
        &mut self,
        url: &str,
        fetched: Result<AnimekoSubscription, String>,
    ) -> Result<(), String> {
        let id = subscription_id(url);
        let existing = self.subscriptions.iter().position(|subscription| {
            subscription.record.id == id || subscription.record.url == url
        });
        let fetched = match fetched {
            Ok(fetched) => fetched,
            Err(message) => {
                if let Some(index) = existing {
                    self.subscriptions[index].record.error = message.clone();
                    let _ = self.persist_subscriptions();
                }
                return Err(message);
            }
        };
        let snapshot_json =
            serde_json::to_string(&fetched).map_err(|error| format!("订阅序列化失败：{error}"))?;
        let mut record = existing
            .map(|index| self.subscriptions[index].record.clone())
            .unwrap_or_else(|| SubscriptionRecord {
                id: id.clone(),
                url: url.to_owned(),
                ..SubscriptionRecord::default()
            });
        record.id = id;
        record.url = url.to_owned();
        record.snapshot_json = Some(snapshot_json);
        record.updated_at = crate::store::now_secs();
        record.error = String::new();
        let managed = manage_record(record);
        if let Some(index) = existing {
            self.subscriptions[index] = managed;
        } else {
            self.subscriptions.push(managed);
        }
        self.revision = self.revision.wrapping_add(1);
        self.publish();
        self.persist_subscriptions()
    }

    fn refresh_all_subscriptions(&mut self) -> Result<(), String> {
        let urls = self
            .subscriptions
            .iter()
            .map(|subscription| subscription.record.url.clone())
            .collect::<Vec<_>>();
        if urls.len() <= 1 {
            let mut errors = Vec::new();
            for url in urls {
                if let Err(error) = self.refresh_subscription_url(&url) {
                    errors.push(error);
                }
            }
            return if errors.is_empty() {
                Ok(())
            } else {
                Err(errors.join("；"))
            };
        }
        // 订阅之间互不依赖，并行抓取后再按原顺序应用，避免串行等待多个 15 秒超时。
        let results = thread::scope(|scope| {
            let handles = urls
                .iter()
                .map(|raw_url| {
                    let raw_url = raw_url.clone();
                    scope.spawn(move || {
                        let url = match normalize_subscription_url(&raw_url) {
                            Ok(url) => url,
                            Err(error) => return Err((String::new(), error)),
                        };
                        let fetched = fetch_subscription(&url).map_err(|error| error.message());
                        match fetched {
                            Ok(fetched) => Ok((url, fetched)),
                            Err(message) => Err((url, message)),
                        }
                    })
                })
                .collect::<Vec<_>>();
            handles
                .into_iter()
                .map(|handle| {
                    handle
                        .join()
                        .unwrap_or_else(|_| Err((String::new(), "订阅刷新线程异常".to_owned())))
                })
                .collect::<Vec<_>>()
        });
        let mut errors = Vec::new();
        for result in results {
            match result {
                Ok((url, fetched)) => {
                    if let Err(error) = self.apply_subscription_fetch(&url, Ok(fetched)) {
                        errors.push(error);
                    }
                }
                Err((url, message)) if !url.is_empty() => {
                    if let Err(error) = self.apply_subscription_fetch(&url, Err(message)) {
                        errors.push(error);
                    }
                }
                Err((_, message)) => errors.push(message),
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("；"))
        }
    }

    fn remove_subscription(&mut self, id: &str) -> Result<(), String> {
        let before = self.subscriptions.len();
        self.subscriptions
            .retain(|subscription| subscription.record.id != id);
        if self.subscriptions.len() == before {
            return Err("这条订阅已经不存在".to_owned());
        }
        self.revision = self.revision.wrapping_add(1);
        self.publish();
        self.persist_subscriptions()
    }

    fn set_subscription_source_enabled(
        &mut self,
        source_ref: &str,
        enabled: bool,
    ) -> Result<(), String> {
        let subscription_index = self
            .subscriptions
            .iter()
            .position(|subscription| {
                subscription
                    .sources
                    .iter()
                    .any(|source| source.source_ref == source_ref)
            })
            .ok_or_else(|| "这个订阅源已经不存在".to_owned())?;
        let subscription = &mut self.subscriptions[subscription_index];
        let source_index = subscription
            .sources
            .iter()
            .position(|source| source.source_ref == source_ref)
            .ok_or_else(|| "这个订阅源已经不存在".to_owned())?;
        if subscription.sources[source_index].enabled == enabled {
            return Ok(());
        }
        subscription.sources[source_index].enabled = enabled;
        let source_id = subscription.sources[source_index].source_id.clone();
        subscription.record.enabled.insert(source_id, enabled);
        self.revision = self.revision.wrapping_add(1);
        self.publish();
        self.persist_subscriptions()
    }

    fn find_kazumi_plugin_index(&self, id: &str) -> Option<usize> {
        self.kazumi_plugins
            .iter()
            .position(|plugin| plugin.record.id == id)
    }

    fn replace_kazumi_record_at(&mut self, index: Option<usize>, record: KazumiPluginRecord) {
        let managed = manage_kazumi_plugin(record);
        let new_id = managed.record.id.clone();
        match index {
            Some(index) if self.kazumi_plugins[index].record.id == new_id => {
                self.kazumi_plugins[index] = managed;
            }
            Some(index) => {
                let existing_new = self
                    .kazumi_plugins
                    .iter()
                    .enumerate()
                    .position(|(position, plugin)| position != index && plugin.record.id == new_id);
                match existing_new {
                    Some(other) => {
                        self.kazumi_plugins[other] = managed;
                        self.kazumi_plugins.remove(index);
                    }
                    None => self.kazumi_plugins[index] = managed,
                }
            }
            None => {
                if let Some(other) = self
                    .kazumi_plugins
                    .iter()
                    .position(|plugin| plugin.record.id == new_id)
                {
                    self.kazumi_plugins[other] = managed;
                } else {
                    self.kazumi_plugins.push(managed);
                }
            }
        }
        self.revision = self.revision.wrapping_add(1);
    }

    fn apply_kazumi_values(
        &mut self,
        values: Vec<serde_json::Value>,
        source_url: Option<&str>,
        subscription_id: &str,
        failures: &mut Vec<String>,
    ) -> usize {
        let mut applied = 0usize;
        for value in values {
            let name = json_field_string(&value, "name");
            let existing = if name.is_empty() {
                None
            } else {
                let id = kazumi_plugin_id(&name);
                self.kazumi_plugins
                    .iter()
                    .find(|plugin| plugin.record.id == id)
                    .map(|plugin| plugin.record.clone())
            };
            match build_kazumi_record(
                &value,
                source_url.map(str::to_owned),
                subscription_id.to_owned(),
                existing.as_ref(),
            ) {
                Ok(record) => {
                    let index = self.find_kazumi_plugin_index(&record.id);
                    self.replace_kazumi_record_at(index, record);
                    applied += 1;
                }
                Err(error) => {
                    let label = if name.is_empty() {
                        "规则".to_owned()
                    } else {
                        name
                    };
                    failures.push(format!("{label}：{error}"));
                }
            }
        }
        applied
    }

    fn finish_kazumi_import(
        &mut self,
        applied: usize,
        failures: Vec<String>,
    ) -> Result<(), String> {
        if applied > 0 {
            self.publish();
            if let Err(error) = self.persist_kazumi() {
                let mut messages = failures;
                messages.push(format!("保存失败：{error}"));
                return Err(format!("已导入 {applied} 条，但{}", messages.join("；")));
            }
        }
        if failures.is_empty() && applied > 0 {
            return Ok(());
        }
        if failures.is_empty() {
            return Err("未解析出有效的 Kazumi 规则".to_owned());
        }
        if applied == 0 {
            Err(failures.join("；"))
        } else {
            Err(format!(
                "已导入 {applied} 条，部分失败：{}",
                failures.join("；")
            ))
        }
    }

    fn import_kazumi_values(
        &mut self,
        values: Vec<serde_json::Value>,
        failures: Vec<String>,
        source_url: Option<&str>,
    ) -> Result<(), String> {
        let mut failures = failures;
        let applied = self.apply_kazumi_values(values, source_url, "", &mut failures);
        self.finish_kazumi_import(applied, failures)
    }

    fn mark_subscription_error(&mut self, repository: &str, error: String) -> String {
        let subscription_id = kazumi_subscription_id(repository);
        let changed = if let Some(subscription) = self
            .kazumi_subscriptions
            .iter_mut()
            .find(|subscription| subscription.id == subscription_id)
        {
            subscription.error = error.clone();
            true
        } else {
            false
        };
        if changed {
            let _ = self.persist_kazumi();
        }
        error
    }

    fn mark_subscription_plugin_error(
        &mut self,
        subscription_id: &str,
        plugin_id: &str,
        error: &str,
    ) {
        if let Some(plugin) = self.kazumi_plugins.iter_mut().find(|plugin| {
            plugin.record.subscription_id == subscription_id && plugin.record.id == plugin_id
        }) {
            plugin.record.error = error.to_owned();
        }
    }

    fn record_subscription_failure(
        &mut self,
        subscription_id: &str,
        plugin_id: &str,
        message: String,
        failures: &mut Vec<String>,
        retained_ids: &mut HashSet<String>,
    ) {
        failures.push(message.clone());
        if self.kazumi_plugins.iter().any(|plugin| {
            plugin.record.subscription_id == subscription_id && plugin.record.id == plugin_id
        }) {
            retained_ids.insert(plugin_id.to_owned());
        }
        self.mark_subscription_plugin_error(subscription_id, plugin_id, &message);
    }

    fn sync_kazumi_subscription_items(
        &mut self,
        repository: &str,
        items: &[KazumiCatalogItem],
    ) -> Result<(), String> {
        let subscription_id = kazumi_subscription_id(repository);
        let subscription_name = kazumi_subscription_name(repository);
        if let Some(subscription) = self
            .kazumi_subscriptions
            .iter_mut()
            .find(|subscription| subscription.id == subscription_id)
        {
            subscription.url = repository.to_owned();
            subscription.name = subscription_name;
        } else {
            self.kazumi_subscriptions.push(KazumiSubscriptionRecord {
                id: subscription_id.clone(),
                url: repository.to_owned(),
                name: subscription_name,
                enabled: true,
                updated_at: 0,
                error: String::new(),
            });
        }

        let mut retained_ids = HashSet::new();
        let mut failures = Vec::new();
        let mut applied_total = 0usize;
        for item in items {
            let item_id = kazumi_plugin_id(&item.name);
            let rule_address = match rule_url(repository, &item.name) {
                Ok(url) => url,
                Err(error) => {
                    self.record_subscription_failure(
                        &subscription_id,
                        &item_id,
                        format!("{}：{error}", item.name),
                        &mut failures,
                        &mut retained_ids,
                    );
                    continue;
                }
            };
            let text = match fetch_kazumi_text(&rule_address, KAZUMI_FETCH_TIMEOUT) {
                Ok(text) => text,
                Err(error) => {
                    self.record_subscription_failure(
                        &subscription_id,
                        &item_id,
                        format!("{}：{error}", item.name),
                        &mut failures,
                        &mut retained_ids,
                    );
                    continue;
                }
            };
            let imported = parse_import(&text);
            let mut item_failures = imported.failures;
            let matched = imported
                .rules
                .iter()
                .find(|value| {
                    let name = json_field_string(value, "name");
                    !name.is_empty() && kazumi_plugin_id(&name) == item_id
                })
                .cloned()
                .or_else(|| (imported.rules.len() == 1).then(|| imported.rules[0].clone()));
            let Some(value) = matched else {
                let message = if item_failures.is_empty() {
                    format!("{}：规则地址中没有找到当前规则", item.name)
                } else {
                    format!("{}：{}", item.name, item_failures.join("；"))
                };
                self.record_subscription_failure(
                    &subscription_id,
                    &item_id,
                    message,
                    &mut failures,
                    &mut retained_ids,
                );
                continue;
            };
            let actual_name = json_field_string(&value, "name");
            let actual_id = kazumi_plugin_id(&actual_name);
            let existing = self
                .kazumi_plugins
                .iter()
                .find(|plugin| plugin.record.id == actual_id)
                .map(|plugin| plugin.record.clone());
            match build_kazumi_record(
                &value,
                Some(rule_address),
                subscription_id.clone(),
                existing.as_ref(),
            ) {
                Ok(record) => {
                    retained_ids.insert(record.id.clone());
                    let index = self.find_kazumi_plugin_index(&record.id);
                    self.replace_kazumi_record_at(index, record);
                    applied_total += 1;
                }
                Err(error) => {
                    self.record_subscription_failure(
                        &subscription_id,
                        &item_id,
                        format!("{}：{error}", item.name),
                        &mut failures,
                        &mut retained_ids,
                    );
                }
            }
            if !item_failures.is_empty() {
                failures.extend(
                    item_failures
                        .drain(..)
                        .map(|error| format!("{}：{error}", item.name)),
                );
            }
        }

        let previous_len = self.kazumi_plugins.len();
        self.kazumi_plugins.retain(|plugin| {
            plugin.record.subscription_id != subscription_id
                || retained_ids.contains(&plugin.record.id)
        });
        if self.kazumi_plugins.len() != previous_len {
            self.revision = self.revision.wrapping_add(1);
        }

        let subscription_error = if failures.is_empty() {
            String::new()
        } else {
            failures.join("；")
        };
        if let Some(subscription) = self
            .kazumi_subscriptions
            .iter_mut()
            .find(|subscription| subscription.id == subscription_id)
        {
            subscription.updated_at = crate::store::now_secs();
            subscription.error = subscription_error;
        }

        self.publish();
        if let Err(error) = self.persist_kazumi() {
            let mut messages = failures;
            messages.push(format!("保存失败：{error}"));
            return Err(messages.join("；"));
        }
        if failures.is_empty() {
            return Ok(());
        }
        if applied_total > 0 {
            Err(format!(
                "已更新 {} 条，部分失败：{}",
                applied_total,
                failures.join("；")
            ))
        } else {
            Err(failures.join("；"))
        }
    }

    fn import_kazumi_repository(&mut self, raw: &str) -> Result<(), String> {
        let repository = normalize_repository_url(raw)?;
        let address = catalog_url(&repository)?;
        let text = match fetch_kazumi_text(&address, KAZUMI_FETCH_TIMEOUT) {
            Ok(text) => text,
            Err(error) => {
                let error = self.mark_subscription_error(&repository, error);
                return Err(error);
            }
        };
        let items = match parse_catalog(&text) {
            Ok(items) => items,
            Err(error) => {
                let error = self.mark_subscription_error(&repository, error);
                return Err(error);
            }
        };
        if items.is_empty() {
            let error = self.mark_subscription_error(&repository, "规则仓库目录为空".to_owned());
            return Err(error);
        }
        self.sync_kazumi_subscription_items(&repository, &items)
    }

    fn add_kazumi_url(&mut self, raw: &str, url: &url::Url) -> Result<(), String> {
        normalize_kazumi_url(raw)?;
        let resolved = resolve_github_raw_url(url)?;
        let normalized = resolved.to_string();
        if is_kazumi_repository_url(&resolved) {
            return self.import_kazumi_repository(&normalized);
        }
        let text = fetch_kazumi_text(&normalized, KAZUMI_FETCH_TIMEOUT)?;
        if let Ok(serde_json::Value::Array(items)) =
            serde_json::from_str::<serde_json::Value>(&text)
        {
            if looks_like_kazumi_catalog(&items) {
                let repository = kazumi_repository_from_url(&resolved)?;
                let catalog = parse_catalog(&text)?;
                return self.sync_kazumi_subscription_items(&repository, &catalog);
            }
        }
        let imported = parse_import(&text);
        self.import_kazumi_values(imported.rules, imported.failures, Some(&normalized))
    }

    fn add_kazumi_input(&mut self, input: &str) -> Result<(), String> {
        let input = input.trim();
        if input.is_empty() {
            return Err("请输入 Kazumi 规则 JSON、分享链接或规则地址".to_owned());
        }
        if let Ok(url) = url::Url::parse(input) {
            if matches!(url.scheme(), "http" | "https") {
                return self.add_kazumi_url(input, &url);
            }
        }
        let imported = parse_import(input);
        self.import_kazumi_values(imported.rules, imported.failures, None)
    }

    fn refresh_kazumi_plugin(&mut self, id: &str) -> Result<(), String> {
        let Some(index) = self.find_kazumi_plugin_index(id) else {
            return Err("这个 Kazumi 插件已经不存在".to_owned());
        };
        let current = self.kazumi_plugins[index].record.clone();
        if current.source_url.trim().is_empty() {
            return Err("这个插件没有规则地址，请删除后重新导入".to_owned());
        }
        let result: Result<(), String> = (|| {
            let text = fetch_kazumi_text(&current.source_url, KAZUMI_FETCH_TIMEOUT)?;
            let imported = parse_import(&text);
            if imported.rules.is_empty() {
                let message = if imported.failures.is_empty() {
                    "规则地址中没有可用的 Kazumi 规则".to_owned()
                } else {
                    imported.failures.join("；")
                };
                return Err(message);
            }
            let matched = imported
                .rules
                .iter()
                .find(|value| {
                    let name = json_field_string(value, "name");
                    !name.is_empty() && kazumi_plugin_id(&name) == current.id
                })
                .cloned();
            let value = match matched {
                Some(value) => value,
                None if imported.rules.len() == 1 => imported.rules[0].clone(),
                None => {
                    return Err(
                        "规则地址中没有找到当前插件；如规则已改名或拆分，请删除后重新导入"
                            .to_owned(),
                    );
                }
            };
            let mut record = build_kazumi_record(
                &value,
                Some(current.source_url.clone()),
                current.subscription_id.clone(),
                Some(&current),
            )?;
            if record.id != current.id {
                record.enabled = current.enabled;
            }
            self.replace_kazumi_record_at(Some(index), record);
            Ok(())
        })();
        match result {
            Ok(()) => {
                self.publish();
                self.persist_kazumi()
            }
            Err(error) => {
                if let Some(index) = self.find_kazumi_plugin_index(id) {
                    self.kazumi_plugins[index].record.error = error.clone();
                    let _ = self.persist_kazumi();
                }
                Err(error)
            }
        }
    }

    fn refresh_all_kazumi_plugins(&mut self) -> Result<(), String> {
        let subscription_ids = self
            .kazumi_subscriptions
            .iter()
            .map(|subscription| subscription.id.clone())
            .collect::<Vec<_>>();
        let plugin_ids = self
            .kazumi_plugins
            .iter()
            .filter(|plugin| {
                plugin.record.subscription_id.is_empty()
                    && !plugin.record.source_url.trim().is_empty()
            })
            .map(|plugin| plugin.record.id.clone())
            .collect::<Vec<_>>();
        let mut errors = Vec::new();
        for id in plugin_ids {
            if let Err(error) = self.refresh_kazumi_plugin(&id) {
                errors.push(error);
            }
        }
        for id in subscription_ids {
            if let Err(error) = self.refresh_kazumi_subscription(&id) {
                errors.push(error);
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("；"))
        }
    }

    fn refresh_kazumi_subscription(&mut self, id: &str) -> Result<(), String> {
        let Some(current) = self
            .kazumi_subscriptions
            .iter()
            .find(|subscription| subscription.id == id)
            .cloned()
        else {
            return Err("这个 Kazumi 订阅已经不存在".to_owned());
        };
        let result = self.import_kazumi_repository(&current.url);
        if let Err(error) = &result {
            let changed = if let Some(subscription) = self
                .kazumi_subscriptions
                .iter_mut()
                .find(|subscription| subscription.id == id)
            {
                if subscription.error.as_str() != error.as_str() {
                    subscription.error = error.clone();
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if changed {
                let _ = self.persist_kazumi();
            }
        }
        result
    }

    fn remove_kazumi_subscription(&mut self, id: &str) -> Result<(), String> {
        let Some(index) = self
            .kazumi_subscriptions
            .iter()
            .position(|subscription| subscription.id == id)
        else {
            return Err("这个 Kazumi 订阅已经不存在".to_owned());
        };
        let subscription = self.kazumi_subscriptions.remove(index);
        self.kazumi_plugins
            .retain(|plugin| plugin.record.subscription_id != subscription.id);
        self.revision = self.revision.wrapping_add(1);
        self.publish();
        self.persist_kazumi()
    }

    fn set_kazumi_subscription_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        let Some(subscription) = self
            .kazumi_subscriptions
            .iter_mut()
            .find(|subscription| subscription.id == id)
        else {
            return Err("这个 Kazumi 订阅已经不存在".to_owned());
        };
        if subscription.enabled == enabled {
            return Ok(());
        }
        subscription.enabled = enabled;
        self.revision = self.revision.wrapping_add(1);
        self.publish();
        self.persist_kazumi()
    }

    fn remove_kazumi_plugin(&mut self, id: &str) -> Result<(), String> {
        let Some(index) = self.find_kazumi_plugin_index(id) else {
            return Err("这个 Kazumi 插件已经不存在".to_owned());
        };
        self.kazumi_plugins.remove(index);
        self.revision = self.revision.wrapping_add(1);
        self.publish();
        self.persist_kazumi()
    }

    fn set_kazumi_plugin_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        let Some(plugin) = self
            .kazumi_plugins
            .iter_mut()
            .find(|plugin| plugin.record.id == id)
        else {
            return Err("这个 Kazumi 插件已经不存在".to_owned());
        };
        if plugin.record.enabled == enabled {
            return Ok(());
        }
        plugin.record.enabled = enabled;
        self.revision = self.revision.wrapping_add(1);
        self.publish();
        self.persist_kazumi()
    }
}

fn builtin_providers(enabled: SourceProviders) -> Vec<(String, Box<dyn Provider>)> {
    let mut providers: Vec<(String, Box<dyn Provider>)> = Vec::new();
    if enabled.anibt {
        providers.push(("AniBT".to_owned(), Box::new(AniBt::from_env())));
    }
    if enabled.animegarden {
        providers.push(("AnimeGarden".to_owned(), Box::new(AnimeGarden::from_env())));
    }
    if enabled.mikan_by_id {
        providers.push(("MikanById".to_owned(), Box::new(MikanById::from_env())));
    }
    if enabled.dmhy {
        providers.push(("动漫花园".to_owned(), Box::new(RssSite::dmhy())));
    }
    if enabled.mikan {
        providers.push(("Mikan".to_owned(), Box::new(RssSite::mikan())));
    }
    if enabled.nyaa {
        providers.push(("Nyaa".to_owned(), Box::new(RssSite::nyaa())));
    }
    providers
}

fn spawn(events: Arc<Mutex<Vec<Event>>>, mut worker: SourceWorker) -> Sender<Command> {
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("mocchi-source".to_owned())
        .spawn(move || {
            let mut cache: SearchCache = HashMap::new();

            while let Ok(command) = receiver.recv() {
                match command {
                    Command::Search {
                        subject_id,
                        episode,
                        source_episode,
                        episode_offset,
                        titles,
                        generation,
                        enabled,
                        scope,
                    } => {
                        let key = (
                            subject_id,
                            episode,
                            source_episode,
                            episode_offset,
                            enabled,
                            worker.revision,
                            scope,
                        );
                        let cached = cache.get(&key).and_then(|(at, value)| {
                            (at.elapsed() < CACHE_TTL).then(|| value.clone())
                        });
                        let (result, statuses) = match cached {
                            Some(value) => (
                                Ok::<_, SourceError>((value.releases, value.note)),
                                value.statuses,
                            ),
                            None => {
                                let mut titles = titles;
                                titles.extend(airtime::cached_titles(subject_id));
                                let query = SourceQuery {
                                    bgm_id: subject_id,
                                    episode: (episode > 0).then_some(episode as u32),
                                    alternate_episode: (source_episode > 0
                                        && source_episode != episode)
                                        .then_some(source_episode as u32),
                                    episode_offset: episode_offset.max(0) as u32,
                                    titles: normalize_titles(titles),
                                };
                                let providers = worker.collect_providers(enabled, scope);
                                let (outcome, statuses) = if providers.is_empty() {
                                    let note = match scope {
                                        SearchScope::All => "没有启用任何资源站，请在设置中开启",
                                        SearchScope::Bt => "没有启用 BT 资源站，请在设置中开启",
                                        SearchScope::Stream => {
                                            "没有启用流媒体源，请先在扩展源中导入或启用"
                                        }
                                    };
                                    (
                                        Ok::<_, SourceError>((Vec::new(), Some(note.to_owned()))),
                                        Vec::new(),
                                    )
                                } else {
                                    let progress =
                                        |releases: Vec<Release>, completed: usize, total: usize| {
                                            let mut releases = releases;
                                            releases.truncate(RESULT_LIMIT);
                                            push(
                                                &events,
                                                Event::Partial {
                                                    generation,
                                                    releases,
                                                    completed,
                                                    total,
                                                },
                                            );
                                        };
                                    let (outcome, statuses) = Sources::from_providers(providers)
                                        .search_with_progress_and_status(&query, &progress);
                                    let outcome = outcome.map(|outcome| {
                                        let mut releases = outcome.releases;
                                        releases.truncate(RESULT_LIMIT);
                                        (releases, outcome.note)
                                    });
                                    (outcome, statuses)
                                };
                                if let Ok(value) = &outcome {
                                    if cache.len() >= CACHE_LIMIT {
                                        if let Some(oldest) = cache
                                            .iter()
                                            .min_by_key(|(_, (at, _))| *at)
                                            .map(|(key, _)| *key)
                                        {
                                            cache.remove(&oldest);
                                        }
                                    }
                                    cache.insert(
                                        key,
                                        (
                                            Instant::now(),
                                            CachedSearch {
                                                releases: value.0.clone(),
                                                note: value.1.clone(),
                                                statuses: statuses.clone(),
                                            },
                                        ),
                                    );
                                }
                                (outcome, statuses)
                            }
                        };

                        let event = match result {
                            Ok((releases, note)) => Event::Search {
                                generation,
                                releases: Some(releases),
                                note,
                                error: None,
                                statuses,
                            },
                            Err(error) => Event::Search {
                                generation,
                                releases: None,
                                note: None,
                                error: Some(error.message()),
                                statuses,
                            },
                        };
                        push(&events, event);
                    }
                    Command::AddKazumiPlugin { input } => {
                        let result = worker.add_kazumi_input(&input);
                        push(&events, kazumi_event(&worker, result));
                    }
                    Command::RefreshKazumiPlugin { id } => {
                        let result = worker.refresh_kazumi_plugin(&id);
                        push(&events, kazumi_event(&worker, result));
                    }
                    Command::RefreshAllKazumiPlugins => {
                        let result = worker.refresh_all_kazumi_plugins();
                        push(&events, kazumi_event(&worker, result));
                    }
                    Command::RemoveKazumiPlugin { id } => {
                        let result = worker.remove_kazumi_plugin(&id);
                        push(&events, kazumi_event(&worker, result));
                    }
                    Command::SetKazumiPluginEnabled { id, enabled } => {
                        let result = worker.set_kazumi_plugin_enabled(&id, enabled);
                        push(&events, kazumi_event(&worker, result));
                    }
                    Command::RefreshKazumiSubscription { id } => {
                        let result = worker.refresh_kazumi_subscription(&id);
                        push(&events, kazumi_event(&worker, result));
                    }
                    Command::RemoveKazumiSubscription { id } => {
                        let result = worker.remove_kazumi_subscription(&id);
                        push(&events, kazumi_event(&worker, result));
                    }
                    Command::SetKazumiSubscriptionEnabled { id, enabled } => {
                        let result = worker.set_kazumi_subscription_enabled(&id, enabled);
                        push(&events, kazumi_event(&worker, result));
                    }
                    Command::AddSubscription { url } => {
                        let result = worker.refresh_subscription_url(&url);
                        push(
                            &events,
                            Event::Subscriptions {
                                snapshot_json: worker.subscription_snapshot_json(),
                                finished: true,
                                error: result.err(),
                            },
                        );
                    }
                    Command::RefreshSubscription { id } => {
                        let result = match worker
                            .subscriptions
                            .iter()
                            .find(|subscription| subscription.record.id == id)
                            .map(|subscription| subscription.record.url.clone())
                        {
                            Some(url) => worker.refresh_subscription_url(&url),
                            None => Err("这条订阅已经不存在".to_owned()),
                        };
                        push(
                            &events,
                            Event::Subscriptions {
                                snapshot_json: worker.subscription_snapshot_json(),
                                finished: true,
                                error: result.err(),
                            },
                        );
                    }
                    Command::RefreshAllSubscriptions => {
                        let result = worker.refresh_all_subscriptions();
                        push(
                            &events,
                            Event::Subscriptions {
                                snapshot_json: worker.subscription_snapshot_json(),
                                finished: true,
                                error: result.err(),
                            },
                        );
                    }
                    Command::RemoveSubscription { id } => {
                        let result = worker.remove_subscription(&id);
                        push(
                            &events,
                            Event::Subscriptions {
                                snapshot_json: worker.subscription_snapshot_json(),
                                finished: true,
                                error: result.err(),
                            },
                        );
                    }
                    Command::SetSubscriptionSourceEnabled {
                        source_ref,
                        enabled,
                    } => {
                        let result = worker.set_subscription_source_enabled(&source_ref, enabled);
                        push(
                            &events,
                            Event::Subscriptions {
                                snapshot_json: worker.subscription_snapshot_json(),
                                finished: true,
                                error: result.err(),
                            },
                        );
                    }
                    Command::SetKazumiEnabled { enabled } => {
                        worker.kazumi_enabled = enabled;
                        worker.revision = worker.revision.wrapping_add(1);
                        worker.publish();
                    }
                    Command::SetAnimekoEnabled { enabled } => {
                        worker.animeko_enabled = enabled;
                        worker.revision = worker.revision.wrapping_add(1);
                        worker.publish();
                    }
                    Command::Shutdown => break,
                }
            }
        })
        .ok();
    sender
}

fn push(events: &Arc<Mutex<Vec<Event>>>, event: Event) {
    if let Ok(mut queue) = events.lock() {
        queue.push(event);
    }
}

fn kazumi_event(worker: &SourceWorker, result: Result<(), String>) -> Event {
    Event::KazumiPlugins {
        snapshot_json: worker.kazumi_plugins_json(),
        subscriptions_json: worker.kazumi_subscriptions_json(),
        finished: true,
        error: result.err(),
    }
}

fn normalize_titles(titles: Vec<String>) -> Vec<String> {
    let mut normalized = Vec::new();
    for title in titles {
        let title = title.trim();
        if title.is_empty()
            || normalized
                .iter()
                .any(|existing: &String| existing.as_str() == title)
        {
            continue;
        }
        normalized.push(title.to_owned());
        if normalized.len() >= TITLE_LIMIT {
            break;
        }
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream_registry;
    use httpmock::prelude::*;

    struct KazumiStoreEnv {
        _guard: std::sync::MutexGuard<'static, ()>,
        _dir: tempfile::TempDir,
        previous: Option<std::ffi::OsString>,
    }

    impl Drop for KazumiStoreEnv {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(value) => std::env::set_var("MOCHI_SOURCE_KAZUMI_PLUGINS_FILE", value),
                None => std::env::remove_var("MOCHI_SOURCE_KAZUMI_PLUGINS_FILE"),
            }
        }
    }

    fn kazumi_test_env() -> KazumiStoreEnv {
        static LOCK: Mutex<()> = Mutex::new(());
        let guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let dir = tempfile::tempdir().expect("tempdir");
        let previous = std::env::var_os("MOCHI_SOURCE_KAZUMI_PLUGINS_FILE");
        std::env::set_var(
            "MOCHI_SOURCE_KAZUMI_PLUGINS_FILE",
            dir.path().join("source-kazumi-plugins.json"),
        );
        KazumiStoreEnv {
            _guard: guard,
            _dir: dir,
            previous,
        }
    }

    struct SubscriptionStoreEnv {
        _guard: std::sync::MutexGuard<'static, ()>,
        _dir: tempfile::TempDir,
        previous: Option<std::ffi::OsString>,
    }

    impl Drop for SubscriptionStoreEnv {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(value) => std::env::set_var("MOCHI_SOURCE_SUBSCRIPTIONS_FILE", value),
                None => std::env::remove_var("MOCHI_SOURCE_SUBSCRIPTIONS_FILE"),
            }
        }
    }

    fn subscription_test_env() -> SubscriptionStoreEnv {
        static LOCK: Mutex<()> = Mutex::new(());
        let guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let dir = tempfile::tempdir().expect("tempdir");
        let previous = std::env::var_os("MOCHI_SOURCE_SUBSCRIPTIONS_FILE");
        std::env::set_var(
            "MOCHI_SOURCE_SUBSCRIPTIONS_FILE",
            dir.path().join("source-subscriptions.json"),
        );
        SubscriptionStoreEnv {
            _guard: guard,
            _dir: dir,
            previous,
        }
    }

    fn synthetic_kazumi_rule(name: &str) -> serde_json::Value {
        serde_json::json!({
            "api": "10",
            "type": "anime",
            "name": name,
            "version": "1.0",
            "baseURL": "https://example.test/",
            "userAgent": "SyntheticSecretAgent/1.0",
            "searchMode": "xpath",
            "chapterMode": "xpath",
            "searchURL": "https://example.test/search?q=@keyword",
            "searchList": "//div[@class='item']",
            "searchName": "//a",
            "searchResult": "//a/@href",
            "chapterRoads": "//ul",
            "chapterResult": "//li/a"
        })
    }

    fn no_builtin_sources() -> SourceProviders {
        SourceProviders {
            anibt: false,
            animegarden: false,
            mikan_by_id: false,
            dmhy: false,
            mikan: false,
            nyaa: false,
        }
    }

    #[test]
    fn kazumi_import_registers_source_without_leaking_rule_json() {
        let _registry = stream_registry::registry_test_guard();
        let _env = kazumi_test_env();
        let mut worker = SourceWorker::from_state(KazumiState::default(), Vec::new());
        worker
            .add_kazumi_input(&synthetic_kazumi_rule("Synthetic Plugin").to_string())
            .expect("import rule");

        assert_eq!(worker.kazumi_plugins.len(), 1);
        assert!(worker.kazumi_plugins[0].supported);
        assert!(worker.kazumi_plugins[0].reason.is_empty());
        let id = worker.kazumi_plugins[0].record.id.clone();
        assert_eq!(id, kazumi_plugin_id("Synthetic Plugin"));

        let registered = worker
            .registered_sources()
            .into_iter()
            .find(|source| source.source_ref == format!("kz:{id}"))
            .expect("kazumi source registration");
        assert_eq!(registered.factory_id, "kazumi");
        assert_eq!(registered.arguments["name"], "Synthetic Plugin");

        let snapshot = worker.kazumi_plugins_json();
        let parsed: serde_json::Value =
            serde_json::from_str(&snapshot).expect("snapshot should be JSON");
        assert_eq!(parsed[0]["id"], id.as_str());
        assert_eq!(parsed[0]["supported"], true);
        assert_eq!(parsed[0]["enabled"], true);
        assert!(parsed[0].get("rule_json").is_none());
        assert!(!snapshot.contains("SyntheticSecretAgent"));
        assert!(!snapshot.contains("example.test"));

        let stored = load_kazumi_state().plugins;
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].id, id);
        assert_eq!(stored[0].name, "Synthetic Plugin");
    }

    #[test]
    fn kazumi_toggle_refresh_error_and_remove_update_state() {
        let _registry = stream_registry::registry_test_guard();
        let _env = kazumi_test_env();
        let mut worker = SourceWorker::from_state(KazumiState::default(), Vec::new());
        worker
            .add_kazumi_input(&synthetic_kazumi_rule("Toggle Plugin").to_string())
            .expect("import rule");
        let id = worker.kazumi_plugins[0].record.id.clone();

        worker
            .set_kazumi_plugin_enabled(&id, false)
            .expect("disable plugin");
        let providers = worker.collect_providers(no_builtin_sources(), SearchScope::All);
        assert!(!providers.iter().any(|(name, _)| name == "Toggle Plugin"));
        assert!(!load_kazumi_state().plugins[0].enabled);

        worker
            .set_kazumi_plugin_enabled(&id, true)
            .expect("enable plugin");
        let providers = worker.collect_providers(no_builtin_sources(), SearchScope::All);
        assert!(providers.iter().any(|(name, _)| name == "Toggle Plugin"));

        worker.kazumi_enabled = false;
        assert!(worker
            .collect_providers(no_builtin_sources(), SearchScope::All)
            .is_empty());
        assert!(worker.registered_sources().is_empty());
        worker.kazumi_enabled = true;
        assert!(!worker
            .collect_providers(no_builtin_sources(), SearchScope::All)
            .is_empty());
        assert!(!worker.registered_sources().is_empty());

        worker.kazumi_plugins[0].record.source_url = "not a url".to_owned();
        let error = worker
            .refresh_kazumi_plugin(&id)
            .expect_err("invalid source url should fail");
        assert!(error.contains("规则地址"));
        let snapshot: serde_json::Value =
            serde_json::from_str(&worker.kazumi_plugins_json()).expect("snapshot");
        assert!(!snapshot[0]["error"].as_str().unwrap_or_default().is_empty());
        assert!(!load_kazumi_state().plugins[0].error.is_empty());

        worker.remove_kazumi_plugin(&id).expect("remove plugin");
        assert!(worker.kazumi_plugins.is_empty());
        assert!(load_kazumi_state().plugins.is_empty());
    }

    #[test]
    fn kazumi_rejects_empty_and_unsupported_rules() {
        let _registry = stream_registry::registry_test_guard();
        let _env = kazumi_test_env();
        let mut worker = SourceWorker::from_state(KazumiState::default(), Vec::new());

        assert!(worker.add_kazumi_input("   ").is_err());

        let mut high_api = synthetic_kazumi_rule("Future Rule");
        high_api["api"] = serde_json::json!("11");
        let error = worker
            .add_kazumi_input(&high_api.to_string())
            .expect_err("api level above 10 should fail");
        assert!(error.contains("11"));
        assert!(worker.kazumi_plugins.is_empty());

        let mut unsupported = synthetic_kazumi_rule("Missing Chapter Rule");
        unsupported["chapterMode"] = serde_json::json!("api");
        let record = build_kazumi_record(&unsupported, None, String::new(), None).expect("record");
        let managed = manage_kazumi_plugin(record);
        assert!(!managed.supported);
        assert!(managed.reason.contains("chapterApiConfig"));
        assert!(worker
            .collect_providers(no_builtin_sources(), SearchScope::All)
            .iter()
            .all(|(name, _)| name != "Missing Chapter Rule"));
    }

    #[test]
    fn search_scope_splits_builtin_and_streaming_providers() {
        let _registry = stream_registry::registry_test_guard();
        let _env = kazumi_test_env();
        let mut worker = SourceWorker::from_state(KazumiState::default(), Vec::new());
        worker
            .add_kazumi_input(&synthetic_kazumi_rule("Scope Plugin").to_string())
            .expect("import rule");

        let bt = worker.collect_providers(SourceProviders::default(), SearchScope::Bt);
        assert!(bt.iter().any(|(name, _)| name == "AniBT"));
        assert!(bt.iter().all(|(name, _)| name != "Scope Plugin"));

        let stream = worker.collect_providers(SourceProviders::default(), SearchScope::Stream);
        assert!(stream.iter().any(|(name, _)| name == "Scope Plugin"));
        assert!(stream
            .iter()
            .all(|(name, _)| !matches!(name.as_str(), "AniBT" | "AnimeGarden" | "MikanById")));
    }

    #[test]
    fn kazumi_subscription_manages_master_and_rule_switches() {
        let _registry = stream_registry::registry_test_guard();
        let _env = kazumi_test_env();
        let server = MockServer::start();
        let catalog = serde_json::json!([
            {
                "name": "RuleOne",
                "version": "1.0",
                "lastUpdate": 1
            },
            {
                "name": "RuleTwo",
                "version": "1.0",
                "lastUpdate": 1
            }
        ])
        .to_string();
        server.mock(|when, then| {
            when.method(GET).path("/repo/index.json");
            then.status(200).body(catalog);
        });
        for name in ["RuleOne", "RuleTwo"] {
            let body = synthetic_kazumi_rule(name).to_string();
            let path = format!("/repo/{name}.json");
            server.mock(|when, then| {
                when.method(GET).path(path.as_str());
                then.status(200).body(body.as_str());
            });
        }

        let repository = format!("{}/repo/", server.base_url());
        let mut worker = SourceWorker::from_state(KazumiState::default(), Vec::new());
        worker
            .add_kazumi_input(&repository)
            .expect("import subscription");

        assert_eq!(worker.kazumi_subscriptions.len(), 1);
        let subscription_id = worker.kazumi_subscriptions[0].id.clone();
        assert_eq!(worker.kazumi_plugins.len(), 2);
        assert!(worker
            .kazumi_plugins
            .iter()
            .all(|plugin| plugin.record.subscription_id == subscription_id));

        let first_id = kazumi_plugin_id("RuleOne");
        worker
            .set_kazumi_plugin_enabled(&first_id, false)
            .expect("disable one rule");
        worker
            .set_kazumi_subscription_enabled(&subscription_id, false)
            .expect("disable subscription");
        assert!(worker
            .collect_providers(no_builtin_sources(), SearchScope::All)
            .iter()
            .all(|(name, _)| name != "RuleOne" && name != "RuleTwo"));

        let snapshot: serde_json::Value =
            serde_json::from_str(&worker.kazumi_plugins_json()).expect("plugin snapshot");
        for plugin in snapshot.as_array().expect("plugin array") {
            assert_eq!(plugin["subscription_enabled"], false);
            assert_eq!(plugin["enabled"], false);
        }

        worker
            .refresh_kazumi_subscription(&subscription_id)
            .expect("refresh subscription");
        worker
            .set_kazumi_subscription_enabled(&subscription_id, true)
            .expect("enable subscription");
        let providers = worker.collect_providers(no_builtin_sources(), SearchScope::All);
        assert!(!providers.iter().any(|(name, _)| name == "RuleOne"));
        assert!(providers.iter().any(|(name, _)| name == "RuleTwo"));

        let stored = load_kazumi_state();
        assert_eq!(stored.subscriptions.len(), 1);
        assert!(stored.subscriptions[0].enabled);
        assert_eq!(stored.plugins.len(), 2);

        worker
            .remove_kazumi_subscription(&subscription_id)
            .expect("remove subscription");
        assert!(worker.kazumi_subscriptions.is_empty());
        assert!(worker.kazumi_plugins.is_empty());
        let stored = load_kazumi_state();
        assert!(stored.subscriptions.is_empty());
        assert!(stored.plugins.is_empty());
    }

    #[test]
    fn normalizes_titles_without_duplicates_and_caps_attempts() {
        let titles = vec![
            " 葬送的芙莉莲 ".to_owned(),
            "".to_owned(),
            "葬送的芙莉莲".to_owned(),
            "葬送のフリーレン".to_owned(),
            "Frieren".to_owned(),
            "Sousou no Frieren".to_owned(),
            "Frieren: Beyond Journey's End".to_owned(),
            "另一个别名".to_owned(),
        ];
        assert_eq!(
            normalize_titles(titles),
            vec![
                "葬送的芙莉莲",
                "葬送のフリーレン",
                "Frieren",
                "Sousou no Frieren",
                "Frieren: Beyond Journey's End",
                "另一个别名",
            ]
        );
    }

    #[test]
    fn recognizes_kazumi_repository_and_rule_urls() {
        let parse = |url: &str| url::Url::parse(url).expect("url");
        assert!(is_kazumi_repository_url(&parse(
            "https://rules.example.test/repo"
        )));
        assert!(is_kazumi_repository_url(&parse(
            "https://rules.example.test/repo/"
        )));
        assert!(is_kazumi_repository_url(&parse(
            "https://rules.example.test/repo/index.json"
        )));
        assert!(!is_kazumi_repository_url(&parse(
            "https://rules.example.test/repo/rule.json"
        )));

        let github_root = resolve_github_raw_url(&parse("https://github.com/Predidit/KazumiRules"))
            .expect("resolve github root");
        assert!(is_kazumi_repository_url(&github_root));

        let github_tree = resolve_github_raw_url(&parse(
            "https://github.com/Predidit/KazumiRules/tree/main/rules",
        ))
        .expect("resolve github tree");
        assert!(is_kazumi_repository_url(&github_tree));

        let github_index = resolve_github_raw_url(&parse(
            "https://github.com/Predidit/KazumiRules/blob/main/index.json",
        ))
        .expect("resolve github index");
        assert!(is_kazumi_repository_url(&github_index));
        assert_eq!(
            normalize_repository_url(github_index.as_str()).unwrap(),
            "https://raw.githubusercontent.com/Predidit/KazumiRules/main/"
        );

        let github_rule = resolve_github_raw_url(&parse(
            "https://github.com/Predidit/KazumiRules/blob/main/rules/AGE.json",
        ))
        .expect("resolve github rule");
        assert!(!is_kazumi_repository_url(&github_rule));
    }

    #[test]
    fn subscription_snapshot_marks_supported_sources_without_leaking_arguments() {
        let snapshot = serde_json::json!({
            "schemaVersion": 2,
            "name": "Synthetic subscription",
            "mediaSources": [
                {
                    "id": "rss-1",
                    "factoryId": "rss",
                    "version": 1,
                    "arguments": {
                        "name": "Synthetic RSS",
                        "searchConfig": {
                            "searchUrl": "https://example.com/rss?q={keyword}"
                        }
                    }
                },
                {
                    "id": "future-1",
                    "factoryId": "future-factory",
                    "version": 1,
                    "arguments": { "name": "Future source" }
                }
            ]
        })
        .to_string();
        let record = SubscriptionRecord {
            id: "abc123".to_owned(),
            url: "https://example.com/subscription.json".to_owned(),
            snapshot_json: Some(snapshot),
            ..SubscriptionRecord::default()
        };
        let managed = manage_record(record);
        let value: serde_json::Value =
            serde_json::from_str(&subscriptions_snapshot_json(&[managed])).expect("snapshot json");
        assert_eq!(value[0]["name"], "Synthetic subscription");
        assert_eq!(value[0]["sources"][0]["source_ref"], "sub:abc123:rss-1");
        assert_eq!(value[0]["sources"][0]["supported"], true);
        assert_eq!(value[0]["sources"][1]["supported"], false);
        assert!(value[0]["sources"][1]["reason"]
            .as_str()
            .unwrap_or_default()
            .contains("不支持"));
        assert!(value[0].get("arguments").is_none());
    }

    #[test]
    fn subscription_urls_must_be_http_or_https() {
        assert!(normalize_subscription_url("https://example.com/sub.json").is_ok());
        assert!(normalize_subscription_url("http://127.0.0.1:8080/sub.json").is_ok());
        assert!(normalize_subscription_url("file:///tmp/sub.json").is_err());
        assert!(normalize_subscription_url("").is_err());
    }

    #[test]
    fn subscription_crud_updates_registry_and_store() {
        let _registry = stream_registry::registry_test_guard();
        let _env = subscription_test_env();
        let server = MockServer::start();
        let body = serde_json::json!({
            "schemaVersion": 2,
            "name": "Synthetic subscription",
            "mediaSources": [{
                "id": "rss-1",
                "factoryId": "rss",
                "version": 1,
                "arguments": {
                    "name": "Synthetic RSS",
                    "searchConfig": {
                        "searchUrl": "https://example.com/rss?q={keyword}"
                    }
                }
            }]
        })
        .to_string();
        server.mock(|when, then| {
            when.method(GET).path("/sub.json");
            then.status(200)
                .header("content-type", "application/json")
                .body(body.as_str());
        });

        let url = format!("{}/sub.json", server.base_url());
        let mut worker = SourceWorker::from_state(KazumiState::default(), Vec::new());
        worker
            .refresh_subscription_url(&url)
            .expect("add subscription");
        assert_eq!(worker.subscriptions.len(), 1);
        let subscription_id = worker.subscriptions[0].record.id.clone();
        let source_ref = format!("sub:{subscription_id}:rss-1");
        assert!(worker
            .registered_sources()
            .iter()
            .any(|source| source.source_ref == source_ref));
        assert!(worker
            .collect_providers(no_builtin_sources(), SearchScope::Bt)
            .iter()
            .any(|(name, _)| name.contains("Synthetic RSS")));
        assert!(worker
            .collect_providers(no_builtin_sources(), SearchScope::Stream)
            .iter()
            .all(|(name, _)| !name.contains("Synthetic RSS")));

        let snapshot: serde_json::Value =
            serde_json::from_str(&worker.subscription_snapshot_json()).expect("snapshot");
        assert_eq!(snapshot[0]["sources"][0]["source_ref"], source_ref.as_str());
        assert!(snapshot[0].get("arguments").is_none());

        worker
            .set_subscription_source_enabled(&source_ref, false)
            .expect("disable source");
        assert!(!worker.subscriptions[0].sources[0].enabled);
        let stored = source_subscriptions::load_records();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].enabled.get("rss-1"), Some(&false));

        worker
            .set_subscription_source_enabled(&source_ref, true)
            .expect("re-enable source");
        worker.animeko_enabled = false;
        assert!(worker.registered_sources().is_empty());
        assert!(worker
            .collect_providers(no_builtin_sources(), SearchScope::All)
            .is_empty());
        worker.animeko_enabled = true;
        assert!(!worker.registered_sources().is_empty());
        assert!(!worker
            .collect_providers(no_builtin_sources(), SearchScope::All)
            .is_empty());

        worker
            .remove_subscription(&subscription_id)
            .expect("remove subscription");
        assert!(worker.subscriptions.is_empty());
        assert!(source_subscriptions::load_records().is_empty());
    }

    #[test]
    fn refresh_all_subscriptions_fetches_in_parallel_and_applies_all() {
        let _registry = stream_registry::registry_test_guard();
        let _env = subscription_test_env();
        let server = MockServer::start();
        for (path, name) in [("/one.json", "One"), ("/two.json", "Two")] {
            let body = serde_json::json!({
                "schemaVersion": 2,
                "name": name,
                "mediaSources": [{
                    "id": format!("rss-{name}"),
                    "factoryId": "rss",
                    "version": 1,
                    "arguments": {
                        "name": format!("{name} RSS"),
                        "searchConfig": {
                            "searchUrl": format!("https://example.com/{name}?q={{keyword}}")
                        }
                    }
                }]
            })
            .to_string();
            server.mock(|when, then| {
                when.method(GET).path(path);
                then.status(200)
                    .header("content-type", "application/json")
                    .body(body.as_str());
            });
        }

        let mut worker = SourceWorker::from_state(KazumiState::default(), Vec::new());
        for path in ["/one.json", "/two.json"] {
            worker
                .refresh_subscription_url(&format!("{}{}", server.base_url(), path))
                .expect("add subscription");
        }
        assert_eq!(worker.subscriptions.len(), 2);

        worker
            .refresh_all_subscriptions()
            .expect("refresh all subscriptions");
        assert_eq!(worker.subscriptions.len(), 2);
        let snapshot: serde_json::Value =
            serde_json::from_str(&worker.subscription_snapshot_json()).expect("snapshot");
        let names = snapshot
            .as_array()
            .expect("snapshot array")
            .iter()
            .filter_map(|item| item["name"].as_str())
            .collect::<Vec<_>>();
        assert!(names.contains(&"One"));
        assert!(names.contains(&"Two"));
    }

    #[test]
    fn source_statuses_json_maps_every_status_kind() {
        let statuses = vec![
            SourceStatus {
                name: "A".to_owned(),
                kind: SourceStatusKind::Found,
                detail: String::new(),
            },
            SourceStatus {
                name: "B".to_owned(),
                kind: SourceStatusKind::Empty,
                detail: "没有找到".to_owned(),
            },
            SourceStatus {
                name: "C".to_owned(),
                kind: SourceStatusKind::NeedsVerification,
                detail: "该来源需要浏览器验证".to_owned(),
            },
            SourceStatus {
                name: "D".to_owned(),
                kind: SourceStatusKind::Timeout,
                detail: "搜索超时".to_owned(),
            },
            SourceStatus {
                name: "E".to_owned(),
                kind: SourceStatusKind::Failed,
                detail: "请求失败".to_owned(),
            },
        ];
        let text = source_statuses_json(&statuses).to_string();
        let parsed: serde_json::Value = serde_json::from_str(&text).expect("status json");
        let kinds = parsed
            .as_array()
            .expect("array")
            .iter()
            .map(|item| item["kind"].as_str().unwrap_or_default())
            .collect::<Vec<_>>();
        assert_eq!(
            kinds,
            vec!["found", "empty", "needsVerification", "timeout", "failed"]
        );
        assert_eq!(parsed[2]["name"], "C");
        assert_eq!(parsed[2]["detail"], "该来源需要浏览器验证");
    }

    #[test]
    fn candidate_preview_exposes_source_subject_url() {
        let release = mocchi_source::stream_release(
            "测试源",
            "Show",
            Some(1),
            "线路A",
            mocchi_source::StreamRelease {
                source_ref: "sub:test:a".to_owned(),
                factory_id: "web-selector".to_owned(),
                channel: "线路A".to_owned(),
                subject_url: "https://source.example/subject/1".to_owned(),
                ..mocchi_source::StreamRelease::default()
            },
        );
        let text = candidate_preview_json(&[release], &PlanPreferences::default()).to_string();
        let parsed: serde_json::Value = serde_json::from_str(&text).expect("preview json");
        assert_eq!(parsed[0]["subjectUrl"], "https://source.example/subject/1");
    }
}
