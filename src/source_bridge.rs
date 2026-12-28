//! 资源搜索 QML 桥接：网络在后台线程，GUI 线程只排空事件。

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ani_source::{
    kazumi::{build_provider as build_kazumi_provider, KazumiRule},
    kazumi_import::{
        catalog_url, fetch_text as fetch_kazumi_text, normalize_repository_url, parse_catalog,
        parse_import, rule_url, KazumiCatalogItem,
    },
    AniBt, AnimeGarden, MikanById, Provider, Release, RssSite, SearchOutcome, SourceError,
    SourceProviders, SourceQuery, Sources,
};
use cxx_qt::CxxQtType;
use cxx_qt_lib::QString;
use serde::Serialize;

use crate::bangumi::airtime;
use crate::source_plan;
use crate::kazumi_plugins::{
    kazumi_plugin_id, load_kazumi_records, publish_registry, save_kazumi_records,
    KazumiPluginRecord, RegisteredSource,
};

const CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const CACHE_LIMIT: usize = 64;
const RESULT_LIMIT: usize = 60;
const TITLE_LIMIT: usize = 6;
const CANDIDATE_PREVIEW_LIMIT: usize = 6;
const KAZUMI_FETCH_TIMEOUT: Duration = Duration::from_secs(20);

type SearchCache =
    HashMap<(i32, i32, i32, SourceProviders, u64), (Instant, (Vec<Release>, Option<String>))>;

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
        #[qproperty(QString, status, READ, NOTIFY = changed)]
        #[qproperty(bool, busy, READ, NOTIFY = changed)]
        #[qproperty(QString, kazumi_plugins_json, cxx_name = "kazumiPluginsJson", READ, NOTIFY = changed)]
        #[qproperty(QString, kazumi_plugin_error, cxx_name = "kazumiPluginError", READ, NOTIFY = changed)]
        #[qproperty(bool, kazumi_plugin_busy, cxx_name = "kazumiPluginBusy", READ, NOTIFY = changed)]
        #[qproperty(i32, subject_id, cxx_name = "subjectId", READ, NOTIFY = changed)]
        #[qproperty(i32, episode, READ, NOTIFY = changed)]
        #[qproperty(i32, source_episode, cxx_name = "sourceEpisode", READ, NOTIFY = changed)]
        #[qproperty(bool, anibt_enabled, cxx_name = "anibtEnabled", READ, NOTIFY = changed)]
        #[qproperty(bool, animegarden_enabled, cxx_name = "animegardenEnabled", READ, NOTIFY = changed)]
        #[qproperty(bool, mikan_by_id_enabled, cxx_name = "mikanByIdEnabled", READ, NOTIFY = changed)]
        #[qproperty(bool, dmhy_enabled, cxx_name = "dmhyEnabled", READ, NOTIFY = changed)]
        #[qproperty(bool, mikan_enabled, cxx_name = "mikanEnabled", READ, NOTIFY = changed)]
        #[qproperty(bool, nyaa_enabled, cxx_name = "nyaaEnabled", READ, NOTIFY = changed)]
        type Source = super::SourceRust;

        #[qsignal]
        fn changed(self: Pin<&mut Self>);

        #[qinvokable]
        fn search(
            self: Pin<&mut Self>,
            subject_id: i32,
            episode: i32,
            source_episode: i32,
            titles_json: QString,
        );

        #[qinvokable]
        fn clear(self: Pin<&mut Self>);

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
    status: QString,
    busy: bool,
    kazumi_plugins_json: QString,
    kazumi_plugin_error: QString,
    kazumi_plugin_busy: bool,
    kazumi_plugin_pending: usize,
    subject_id: i32,
    episode: i32,
    source_episode: i32,
    events: Arc<Mutex<Vec<Event>>>,
    sender: Sender<Command>,
    generation: u64,
    prefs: crate::source_prefs::SourcePrefsStore,
    enabled: SourceProviders,
    anibt_enabled: bool,
    animegarden_enabled: bool,
    mikan_by_id_enabled: bool,
    dmhy_enabled: bool,
    mikan_enabled: bool,
    nyaa_enabled: bool,
}

enum Command {
    Search {
        subject_id: i32,
        episode: i32,
        source_episode: i32,
        titles: Vec<String>,
        generation: u64,
        enabled: SourceProviders,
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
    Shutdown,
}

enum Event {
    Search {
        generation: u64,
        releases: Option<Vec<Release>>,
        note: Option<String>,
        error: Option<String>,
    },
    Partial {
        generation: u64,
        releases: Vec<Release>,
        completed: usize,
        total: usize,
    },
    KazumiPlugins {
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
        let worker = KazumiWorker::from_state(load_kazumi_records());
        worker.publish();
        let kazumi_plugins_json = worker.kazumi_snapshot_json();
        let sender = spawn(Arc::clone(&events), worker);
        let prefs = crate::source_prefs::SourcePrefsStore::new();
        let enabled = prefs.prefs().providers();
        Self {
            releases_json: QString::from("[]"),
            candidates_json: QString::from("[]"),
            error: QString::default(),
            note: QString::default(),
            status: QString::from("选择集数后搜索资源"),
            busy: false,
            kazumi_plugins_json: QString::from(kazumi_plugins_json.as_str()),
            kazumi_plugin_error: QString::default(),
            kazumi_plugin_busy: false,
            kazumi_plugin_pending: 0,
            subject_id: 0,
            episode: 0,
            source_episode: 0,
            events,
            sender,
            generation: 0,
            enabled,
            anibt_enabled: enabled.anibt,
            animegarden_enabled: enabled.animegarden,
            mikan_by_id_enabled: enabled.mikan_by_id,
            dmhy_enabled: enabled.dmhy,
            mikan_enabled: enabled.mikan,
            nyaa_enabled: enabled.nyaa,
            prefs,
        }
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
        titles_json: QString,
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
            rust.releases_json = QString::from("[]");
            rust.candidates_json = QString::from("[]");
            rust.status = QString::from("正在搜索资源…");
            let command = Command::Search {
                subject_id,
                episode,
                source_episode,
                titles,
                generation: rust.generation,
                enabled: rust.enabled,
            };
            if rust.sender.send(command).is_err() {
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
            let prefs = crate::source_prefs::SourcePrefs {
                anibt: rust.enabled.anibt,
                animegarden: rust.enabled.animegarden,
                mikan_by_id: rust.enabled.mikan_by_id,
                dmhy: rust.enabled.dmhy,
                mikan: rust.enabled.mikan,
                nyaa: rust.enabled.nyaa,
            };
            if let Err(error) = rust.prefs.save(prefs) {
                eprintln!("[ani-qt] 写入搜源设置失败：{error}");
            }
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

    fn begin_kazumi_request(mut self: Pin<&mut Self>, command: Command) {
        {
            let mut rust = self.as_mut().rust_mut();
            rust.kazumi_plugin_pending = rust.kazumi_plugin_pending.saturating_add(1);
            rust.kazumi_plugin_busy = true;
            rust.kazumi_plugin_error = QString::default();
            if rust.sender.send(command).is_err() {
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

    pub fn set_kazumi_plugin_enabled(
        mut self: Pin<&mut Self>,
        id: QString,
        enabled: bool,
    ) {
        self.as_mut()
            .begin_kazumi_request(Command::SetKazumiPluginEnabled {
                id: id.to_string(),
                enabled,
            });
    }

    pub fn tick(mut self: Pin<&mut Self>) {
        let events = {
            let queue = {
                let rust = self.as_mut().rust_mut();
                Arc::clone(&rust.events)
            };
            let mut guard = queue.lock().unwrap_or_else(|err| err.into_inner());
            std::mem::take(&mut *guard)
        };
        if events.is_empty() {
            return;
        }

        {
            let mut rust = self.as_mut().rust_mut();
            for event in events {
                match event {
                    Event::Search {
                        generation,
                        releases,
                        note,
                        error,
                    } => {
                        if generation != rust.generation {
                            continue;
                        }
                        rust.busy = false;
                        rust.error = QString::from(error.unwrap_or_default().as_str());
                        rust.note = QString::from(note.unwrap_or_default().as_str());
                        match releases {
                            Some(releases) => {
                                rust.status =
                                    QString::from(format!("{} 个候选", releases.len()).as_str());
                                rust.candidates_json = candidate_preview_json(&releases);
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
                        rust.candidates_json = candidate_preview_json(&releases);
                        rust.releases_json = json_qstring(&releases);
                    }
                    Event::KazumiPlugins {
                        snapshot_json,
                        finished,
                        error,
                    } => {
                        rust.kazumi_plugins_json = QString::from(snapshot_json.as_str());
                        rust.kazumi_plugin_error =
                            QString::from(error.unwrap_or_default().as_str());
                        if finished {
                            rust.kazumi_plugin_pending =
                                rust.kazumi_plugin_pending.saturating_sub(1);
                        }
                        rust.kazumi_plugin_busy = rust.kazumi_plugin_pending > 0;
                    }
                }
            }
        }
        self.as_mut().notify();
    }

    pub fn shutdown(&self) {
        let _ = self.sender.send(Command::Shutdown);
    }
}

fn json_qstring<T: Serialize>(value: &T) -> QString {
    let text = serde_json::to_string(value).unwrap_or_else(|_| "[]".to_owned());
    QString::from(text.as_str())
}

fn candidate_preview_json(releases: &[Release]) -> QString {
    let candidates = source_plan::from_releases(releases, CANDIDATE_PREVIEW_LIMIT);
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
                "channel": candidate.channel,
                "detail": candidate.detail,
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
        .and_then(|value| {
            KazumiRule::from_value(&value).map_err(|error| error.message())
        });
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

fn kazumi_plugins_snapshot_json(plugins: &[ManagedKazumiPlugin]) -> String {
    let items = plugins
        .iter()
        .map(|plugin| {
            serde_json::json!({
                "id": plugin.record.id,
                "name": plugin.record.name,
                "version": plugin.record.version,
                "api": plugin.record.api,
                "search_mode": plugin.record.search_mode,
                "chapter_mode": plugin.record.chapter_mode,
                "source_url": plugin.record.source_url,
                "enabled": plugin.record.enabled,
                "supported": plugin.supported,
                "reason": plugin.reason,
                "updated_at": plugin.record.updated_at,
                "error": plugin.record.error,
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

fn build_kazumi_record(
    value: &serde_json::Value,
    source_url: Option<String>,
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

struct KazumiWorker {
    kazumi_plugins: Vec<ManagedKazumiPlugin>,
    revision: u64,
}

impl KazumiWorker {
    fn from_state(kazumi_records: Vec<KazumiPluginRecord>) -> Self {
        Self {
            kazumi_plugins: kazumi_records
                .into_iter()
                .map(manage_kazumi_plugin)
                .collect(),
            revision: 0,
        }
    }

    fn kazumi_snapshot_json(&self) -> String {
        kazumi_plugins_snapshot_json(&self.kazumi_plugins)
    }

    fn publish(&self) {
        publish_registry(self.registered_sources());
    }

    fn registered_sources(&self) -> Vec<RegisteredSource> {
        let mut sources = Vec::new();
        for plugin in &self.kazumi_plugins {
            let Ok(arguments) = serde_json::from_str::<serde_json::Value>(&plugin.record.rule_json)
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
        sources
    }

    fn persist_kazumi(&self) -> Result<(), String> {
        let records = self
            .kazumi_plugins
            .iter()
            .map(|plugin| plugin.record.clone())
            .collect::<Vec<_>>();
        save_kazumi_records(&records)
    }

    fn collect_providers(&self, enabled: SourceProviders) -> Vec<(String, Box<dyn Provider>)> {
        let mut providers = builtin_providers(enabled);
        for plugin in &self.kazumi_plugins {
            if !plugin.record.enabled || !plugin.supported {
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
        providers
    }

    fn find_kazumi_plugin_index(&self, id: &str) -> Option<usize> {
        self.kazumi_plugins
            .iter()
            .position(|plugin| plugin.record.id == id)
    }

    fn replace_kazumi_record_at(
        &mut self,
        index: Option<usize>,
        record: KazumiPluginRecord,
    ) {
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
                    .position(|(position, plugin)| {
                        position != index && plugin.record.id == new_id
                    });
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
            Err(format!("已导入 {applied} 条，部分失败：{}", failures.join("；")))
        }
    }

    fn import_kazumi_values(
        &mut self,
        values: Vec<serde_json::Value>,
        failures: Vec<String>,
        source_url: Option<&str>,
    ) -> Result<(), String> {
        let mut failures = failures;
        let applied = self.apply_kazumi_values(values, source_url, &mut failures);
        self.finish_kazumi_import(applied, failures)
    }

    fn import_kazumi_catalog_items(
        &mut self,
        repository: &str,
        items: &[KazumiCatalogItem],
    ) -> Result<(), String> {
        let mut failures = Vec::new();
        let mut applied_total = 0usize;
        for item in items {
            let rule_address = match rule_url(repository, &item.name) {
                Ok(url) => url,
                Err(error) => {
                    failures.push(format!("{}：{error}", item.name));
                    continue;
                }
            };
            let text = match fetch_kazumi_text(&rule_address, KAZUMI_FETCH_TIMEOUT) {
                Ok(text) => text,
                Err(error) => {
                    failures.push(format!("{}：{error}", item.name));
                    continue;
                }
            };
            let imported = parse_import(&text);
            let mut item_failures = imported.failures;
            let applied =
                self.apply_kazumi_values(imported.rules, Some(&rule_address), &mut item_failures);
            applied_total += applied;
            failures.extend(item_failures);
        }
        self.finish_kazumi_import(applied_total, failures)
    }

    fn import_kazumi_repository(&mut self, raw: &str) -> Result<(), String> {
        let repository = normalize_repository_url(raw)?;
        let address = catalog_url(&repository)?;
        let text = fetch_kazumi_text(&address, KAZUMI_FETCH_TIMEOUT)?;
        let items = parse_catalog(&text)?;
        if items.is_empty() {
            return Err("规则仓库目录为空".to_owned());
        }
        self.import_kazumi_catalog_items(&repository, &items)
    }

    fn add_kazumi_url(&mut self, raw: &str, url: &url::Url) -> Result<(), String> {
        let normalized = normalize_kazumi_url(raw)?;
        if is_kazumi_repository_url(url) {
            return self.import_kazumi_repository(&normalized);
        }
        let text = fetch_kazumi_text(&normalized, KAZUMI_FETCH_TIMEOUT)?;
        if let Ok(serde_json::Value::Array(items)) =
            serde_json::from_str::<serde_json::Value>(&text)
        {
            if looks_like_kazumi_catalog(&items) {
                let repository = kazumi_repository_from_url(url)?;
                let catalog = parse_catalog(&text)?;
                return self.import_kazumi_catalog_items(&repository, &catalog);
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
        let ids = self
            .kazumi_plugins
            .iter()
            .filter(|plugin| !plugin.record.source_url.trim().is_empty())
            .map(|plugin| plugin.record.id.clone())
            .collect::<Vec<_>>();
        let mut errors = Vec::new();
        for id in ids {
            if let Err(error) = self.refresh_kazumi_plugin(&id) {
                errors.push(error);
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("；"))
        }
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

fn spawn(events: Arc<Mutex<Vec<Event>>>, mut worker: KazumiWorker) -> Sender<Command> {
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("ani-qt-source".to_owned())
        .spawn(move || {
            let mut cache: SearchCache = HashMap::new();

            while let Ok(command) = receiver.recv() {
                match command {
                    Command::Search {
                        subject_id,
                        episode,
                        source_episode,
                        titles,
                        generation,
                        enabled,
                    } => {
                        let key = (
                            subject_id,
                            episode,
                            source_episode,
                            enabled,
                            worker.revision,
                        );
                        let cached = cache.get(&key).and_then(|(at, value)| {
                            (at.elapsed() < CACHE_TTL).then(|| value.clone())
                        });
                        let result = match cached {
                            Some(value) => Ok(value),
                            None => {
                                let mut titles = titles;
                                titles.extend(airtime::cached_titles(subject_id));
                                let query = SourceQuery {
                                    bgm_id: subject_id,
                                    episode: (episode > 0).then_some(episode as u32),
                                    alternate_episode: (source_episode > 0
                                        && source_episode != episode)
                                        .then_some(source_episode as u32),
                                    titles: normalize_titles(titles),
                                };
                                let selected =
                                    Sources::from_providers(worker.collect_providers(enabled));
                                let outcome = selected
                                    .search_with_progress(&query, &|releases, completed, total| {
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
                                    })
                                    .map(|outcome| {
                                        let mut releases = outcome.releases;
                                        releases.truncate(RESULT_LIMIT);
                                        (releases, outcome.note)
                                    });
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
                                    cache.insert(key, (Instant::now(), value.clone()));
                                }
                                outcome
                            }
                        };

                        let event = match result {
                            Ok((releases, note)) => Event::Search {
                                generation,
                                releases: Some(releases),
                                note,
                                error: None,
                            },
                            Err(error) => Event::Search {
                                generation,
                                releases: None,
                                note: None,
                                error: Some(error.message()),
                            },
                        };
                        push(&events, event);
                    }
                    Command::AddKazumiPlugin { input } => {
                        let result = worker.add_kazumi_input(&input);
                        push(
                            &events,
                            Event::KazumiPlugins {
                                snapshot_json: worker.kazumi_snapshot_json(),
                                finished: true,
                                error: result.err(),
                            },
                        );
                    }
                    Command::RefreshKazumiPlugin { id } => {
                        let result = worker.refresh_kazumi_plugin(&id);
                        push(
                            &events,
                            Event::KazumiPlugins {
                                snapshot_json: worker.kazumi_snapshot_json(),
                                finished: true,
                                error: result.err(),
                            },
                        );
                    }
                    Command::RefreshAllKazumiPlugins => {
                        let result = worker.refresh_all_kazumi_plugins();
                        push(
                            &events,
                            Event::KazumiPlugins {
                                snapshot_json: worker.kazumi_snapshot_json(),
                                finished: true,
                                error: result.err(),
                            },
                        );
                    }
                    Command::RemoveKazumiPlugin { id } => {
                        let result = worker.remove_kazumi_plugin(&id);
                        push(
                            &events,
                            Event::KazumiPlugins {
                                snapshot_json: worker.kazumi_snapshot_json(),
                                finished: true,
                                error: result.err(),
                            },
                        );
                    }
                    Command::SetKazumiPluginEnabled { id, enabled } => {
                        let result = worker.set_kazumi_plugin_enabled(&id, enabled);
                        push(
                            &events,
                            Event::KazumiPlugins {
                                snapshot_json: worker.kazumi_snapshot_json(),
                                finished: true,
                                error: result.err(),
                            },
                        );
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
    use crate::kazumi_plugins;

    struct KazumiStoreEnv {
        _guard: std::sync::MutexGuard<'static, ()>,
        _dir: tempfile::TempDir,
        previous: Option<std::ffi::OsString>,
    }

    impl Drop for KazumiStoreEnv {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(value) => std::env::set_var("ANI_SOURCE_KAZUMI_PLUGINS_FILE", value),
                None => std::env::remove_var("ANI_SOURCE_KAZUMI_PLUGINS_FILE"),
            }
        }
    }

    fn kazumi_test_env() -> KazumiStoreEnv {
        static LOCK: Mutex<()> = Mutex::new(());
        let guard = LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let dir = tempfile::tempdir().expect("tempdir");
        let previous = std::env::var_os("ANI_SOURCE_KAZUMI_PLUGINS_FILE");
        std::env::set_var(
            "ANI_SOURCE_KAZUMI_PLUGINS_FILE",
            dir.path().join("source-kazumi-plugins.json"),
        );
        KazumiStoreEnv {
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
        let _registry = kazumi_plugins::registry_test_guard();
        let _env = kazumi_test_env();
        let mut worker = KazumiWorker::from_state(Vec::new());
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

        let snapshot = worker.kazumi_snapshot_json();
        let parsed: serde_json::Value =
            serde_json::from_str(&snapshot).expect("snapshot should be JSON");
        assert_eq!(parsed[0]["id"], id.as_str());
        assert_eq!(parsed[0]["supported"], true);
        assert_eq!(parsed[0]["enabled"], true);
        assert!(parsed[0].get("rule_json").is_none());
        assert!(!snapshot.contains("SyntheticSecretAgent"));
        assert!(!snapshot.contains("example.test"));

        let stored = load_kazumi_records();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].id, id);
        assert_eq!(stored[0].name, "Synthetic Plugin");
    }

    #[test]
    fn kazumi_toggle_refresh_error_and_remove_update_state() {
        let _registry = kazumi_plugins::registry_test_guard();
        let _env = kazumi_test_env();
        let mut worker = KazumiWorker::from_state(Vec::new());
        worker
            .add_kazumi_input(&synthetic_kazumi_rule("Toggle Plugin").to_string())
            .expect("import rule");
        let id = worker.kazumi_plugins[0].record.id.clone();

        worker
            .set_kazumi_plugin_enabled(&id, false)
            .expect("disable plugin");
        let providers = worker.collect_providers(no_builtin_sources());
        assert!(!providers.iter().any(|(name, _)| name == "Toggle Plugin"));
        assert!(!load_kazumi_records()[0].enabled);

        worker
            .set_kazumi_plugin_enabled(&id, true)
            .expect("enable plugin");
        let providers = worker.collect_providers(no_builtin_sources());
        assert!(providers.iter().any(|(name, _)| name == "Toggle Plugin"));

        worker.kazumi_plugins[0].record.source_url = "not a url".to_owned();
        let error = worker
            .refresh_kazumi_plugin(&id)
            .expect_err("invalid source url should fail");
        assert!(error.contains("规则地址"));
        let snapshot: serde_json::Value =
            serde_json::from_str(&worker.kazumi_snapshot_json()).expect("snapshot");
        assert!(!snapshot[0]["error"]
            .as_str()
            .unwrap_or_default()
            .is_empty());
        assert!(!load_kazumi_records()[0].error.is_empty());

        worker.remove_kazumi_plugin(&id).expect("remove plugin");
        assert!(worker.kazumi_plugins.is_empty());
        assert!(load_kazumi_records().is_empty());
    }

    #[test]
    fn kazumi_rejects_empty_and_unsupported_rules() {
        let _registry = kazumi_plugins::registry_test_guard();
        let _env = kazumi_test_env();
        let mut worker = KazumiWorker::from_state(Vec::new());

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
        let record = build_kazumi_record(&unsupported, None, None).expect("record");
        let managed = manage_kazumi_plugin(record);
        assert!(!managed.supported);
        assert!(managed.reason.contains("chapterApiConfig"));
        assert!(worker
            .collect_providers(no_builtin_sources())
            .iter()
            .all(|(name, _)| name != "Missing Chapter Rule"));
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
    }
}
