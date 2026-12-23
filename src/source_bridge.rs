//! 资源搜索 QML 桥接：网络在后台线程，GUI 线程只排空事件。

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ani_source::{Release, SourceProviders, SourceQuery, Sources};
use cxx_qt::CxxQtType;
use cxx_qt_lib::QString;
use serde::Serialize;

use crate::bangumi::airtime;
use crate::source_plan;

const CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const CACHE_LIMIT: usize = 64;
const RESULT_LIMIT: usize = 60;
const TITLE_LIMIT: usize = 6;
const CANDIDATE_PREVIEW_LIMIT: usize = 6;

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
        let sender = spawn(Arc::clone(&events));
        let prefs = crate::source_prefs::SourcePrefsStore::new();
        let enabled = prefs.prefs().providers();
        Self {
            releases_json: QString::from("[]"),
            candidates_json: QString::from("[]"),
            error: QString::default(),
            note: QString::default(),
            status: QString::from("选择集数后搜索资源"),
            busy: false,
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

fn spawn(events: Arc<Mutex<Vec<Event>>>) -> Sender<Command> {
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("ani-qt-source".to_owned())
        .spawn(move || {
            let mut cache: HashMap<
                (i32, i32, i32, SourceProviders),
                (Instant, (Vec<Release>, Option<String>)),
            > = HashMap::new();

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
                        let key = (subject_id, episode, source_episode, enabled);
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
                                let selected = Sources::with_providers(enabled);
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
}
