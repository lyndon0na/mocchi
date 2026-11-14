//! QML 播放器桥接：只暴露最小控制面，播放线程通过事件队列回投。

use std::pin::Pin;
use std::sync::{Arc, Mutex};

use cxx_qt::CxxQtType;
use cxx_qt_lib::QString;

use ani_bt::{Config as BtConfig, Event as BtEvent, Session as BtSession};

use crate::history::{HistoryStore, PlaybackMeta, SourceKind, END_MARGIN_SECONDS};
use crate::player::embed;
use crate::player::subtitles::{SubtitleAssets, SubtitleSlot};
use crate::player::{EndReason, PlaybackExtras, StartEvent};
use crate::session::download::Cancel;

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
        #[qproperty(QString, title, READ, NOTIFY = changed)]
        #[qproperty(bool, playing, READ, NOTIFY = changed)]
        #[qproperty(bool, paused, READ, NOTIFY = changed)]
        #[qproperty(f64, position, READ, NOTIFY = changed)]
        #[qproperty(f64, duration, READ, NOTIFY = changed)]
        #[qproperty(bool, buffering, READ, NOTIFY = changed)]
        #[qproperty(bool, has_video, cxx_name = "hasVideo", READ, NOTIFY = changed)]
        #[qproperty(QString, error, READ, NOTIFY = changed)]
        #[qproperty(i32, volume, READ, NOTIFY = changed)]
        #[qproperty(bool, muted, READ, NOTIFY = changed)]
        #[qproperty(f64, speed, READ, NOTIFY = changed)]
        #[qproperty(bool, ended, READ, NOTIFY = changed)]
        #[qproperty(bool, bt_active, cxx_name = "btActive", READ, NOTIFY = changed)]
        #[qproperty(f64, bt_progress, cxx_name = "btProgress", READ, NOTIFY = changed)]
        #[qproperty(QString, bt_status, cxx_name = "btStatus", READ, NOTIFY = changed)]
        #[qproperty(i32, context_subject_id, cxx_name = "contextSubjectId", READ, NOTIFY = changed)]
        #[qproperty(f64, context_episode, cxx_name = "contextEpisode", READ, NOTIFY = changed)]
        #[qproperty(QString, continue_json, cxx_name = "continueJson", READ, NOTIFY = changed)]
        type Player = super::PlayerRust;

        #[qsignal]
        fn changed(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "openFile"]
        fn open_file(self: Pin<&mut Self>, path: QString, subtitle_path: QString);

        #[qinvokable]
        #[cxx_name = "openFileWithContext"]
        fn open_file_with_context(
            self: Pin<&mut Self>,
            path: QString,
            subtitle_path: QString,
            title: QString,
            subject_id: i32,
            episode: f64,
            episode_type: i32,
            subject_title: QString,
            episode_label: QString,
            cover: QString,
        );

        #[qinvokable]
        #[cxx_name = "openInitial"]
        fn open_initial(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "openMagnet"]
        fn open_magnet(self: Pin<&mut Self>, magnet: QString);

        #[qinvokable]
        #[cxx_name = "openMagnetWithContext"]
        fn open_magnet_with_context(
            self: Pin<&mut Self>,
            magnet: QString,
            title: QString,
            subject_id: i32,
            episode: f64,
            episode_type: i32,
            subject_title: QString,
            episode_label: QString,
            cover: QString,
        );

        #[qinvokable]
        #[cxx_name = "openTorrent"]
        fn open_torrent(
            self: Pin<&mut Self>,
            url: QString,
            title: QString,
            subject_id: i32,
            episode: f64,
            episode_type: i32,
            subject_title: QString,
            episode_label: QString,
            cover: QString,
        );

        #[qinvokable]
        #[cxx_name = "resumeHistory"]
        fn resume_history(self: Pin<&mut Self>, key: QString);

        #[qinvokable]
        #[cxx_name = "removeHistory"]
        fn remove_history(self: Pin<&mut Self>, key: QString);

        #[qinvokable]
        #[cxx_name = "togglePause"]
        fn toggle_pause(self: &Self);

        #[qinvokable]
        #[cxx_name = "seek"]
        fn seek(self: &Self, seconds: f64);

        #[qinvokable]
        #[cxx_name = "setVolume"]
        fn set_volume(self: Pin<&mut Self>, volume: i32);

        #[qinvokable]
        #[cxx_name = "toggleMute"]
        fn toggle_mute(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "setSpeed"]
        fn set_speed(self: Pin<&mut Self>, speed: f64);

        #[qinvokable]
        #[cxx_name = "stop"]
        fn stop(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "replay"]
        fn replay(self: &Self);

        #[qinvokable]
        #[cxx_name = "tick"]
        fn tick(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "shutdown"]
        fn shutdown(self: Pin<&mut Self>);
    }
}

pub struct PlayerRust {
    status: QString,
    title: QString,
    playing: bool,
    paused: bool,
    position: f64,
    duration: f64,
    buffering: bool,
    has_video: bool,
    error: QString,
    volume: i32,
    muted: bool,
    speed: f64,
    ended: bool,
    bt_active: bool,
    bt_progress: f64,
    bt_status: QString,
    bt: Option<BtSession>,
    bt_events: Arc<Mutex<Vec<BtEvent>>>,
    bt_tags: Vec<String>,
    bt_subtitle_slot: Option<SubtitleSlot>,
    bt_speed: u64,
    bt_note: String,
    context_subject_id: i32,
    context_episode: f64,
    continue_json: QString,
    history: HistoryStore,
    current: Option<PlaybackContext>,
    events: Arc<Mutex<Vec<(u64, StartEvent)>>>,
    embed_generation: u64,
    initial_path: String,
}

impl Default for PlayerRust {
    fn default() -> Self {
        let history = HistoryStore::new();
        let continue_json = history_json(&history);
        Self {
            status: QString::from("打开一个本地视频开始"),
            title: QString::default(),
            playing: false,
            paused: false,
            position: 0.0,
            duration: 0.0,
            buffering: false,
            has_video: false,
            error: QString::default(),
            volume: 80,
            muted: false,
            speed: 1.0,
            ended: false,
            bt_active: false,
            bt_progress: 0.0,
            bt_status: QString::default(),
            bt: None,
            bt_events: Arc::new(Mutex::new(Vec::new())),
            bt_tags: ani_bt::default_subtitle_tags(),
            bt_subtitle_slot: None,
            bt_speed: 0,
            bt_note: String::new(),
            context_subject_id: 0,
            context_episode: 0.0,
            continue_json,
            history,
            current: None,
            events: Arc::new(Mutex::new(Vec::new())),
            embed_generation: 0,
            initial_path: std::env::args().nth(1).unwrap_or_default(),
        }
    }
}

#[derive(Debug, Clone)]
struct PlaybackContext {
    meta: PlaybackMeta,
}

impl PlaybackContext {
    #[allow(clippy::too_many_arguments)]
    fn new(
        source: String,
        title: String,
        subject_id: i32,
        episode: f64,
        episode_type: i32,
        subject_title: String,
        episode_label: String,
        cover: String,
        subtitle: String,
    ) -> Self {
        let meta = PlaybackMeta {
            subject_id,
            episode: if episode.is_finite() {
                episode.max(0.0)
            } else {
                0.0
            },
            episode_type,
            title,
            subject_title,
            episode_label,
            cover,
            source,
            source_kind: None,
            subtitle,
        };
        Self { meta }
    }

    fn from_history(item: &crate::history::HistoryItem) -> Self {
        Self {
            meta: PlaybackMeta {
                subject_id: item.subject_id,
                episode: item.episode,
                episode_type: item.episode_type,
                title: item.title.clone(),
                subject_title: item.subject_title.clone(),
                episode_label: item.episode_label.clone(),
                cover: item.cover.clone(),
                source: item.source.clone(),
                source_kind: Some(item.source_kind),
                subtitle: item.subtitle.clone(),
            },
        }
    }

    fn key(&self) -> String {
        self.meta.key()
    }
}

fn normal_title(title: QString) -> String {
    let title = title.to_string();
    if title.trim().is_empty() {
        "BT 磁力".to_owned()
    } else {
        title
    }
}

fn file_title(path: &str) -> String {
    let clean = path.split(['?', '#']).next().unwrap_or(path);
    clean
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(clean)
        .to_owned()
}

fn push_event(events: &Arc<Mutex<Vec<(u64, StartEvent)>>>, generation: u64, event: StartEvent) {
    if let Ok(mut queue) = events.lock() {
        queue.push((generation, event));
    }
}

fn push_bt_event(events: &Arc<Mutex<Vec<BtEvent>>>, event: BtEvent) {
    if let Ok(mut queue) = events.lock() {
        queue.push(event);
    }
}

fn speed_text(bytes_per_second: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    let value = bytes_per_second as f64;
    if value >= MIB {
        format!("{:.1} MiB/s", value / MIB)
    } else if value >= KIB {
        format!("{:.0} KiB/s", value / KIB)
    } else {
        format!("{} B/s", bytes_per_second)
    }
}

fn bt_status_text(progress: f64, bytes_per_second: u64, note: &str) -> String {
    let mut text = format!("BT 缓存 {:.0}%", progress * 100.0);
    if bytes_per_second > 0 {
        text.push_str(" · ");
        text.push_str(&speed_text(bytes_per_second));
    }
    if !note.is_empty() {
        text.push_str(" · ");
        text.push_str(note);
    }
    text
}

fn history_json(history: &HistoryStore) -> QString {
    QString::from(history.active_json().as_str())
}

impl PlayerRust {
    fn record_progress(&mut self, position: u64, duration: u64, completed: bool) -> bool {
        let Some(meta) = self.current.as_ref().map(|context| context.meta.clone()) else {
            return false;
        };
        if !self.history.record(&meta, position, duration, completed) {
            return false;
        }
        self.continue_json = history_json(&self.history);
        true
    }

    fn flush_progress(&mut self, completed: bool) -> bool {
        if !self.has_video {
            return false;
        }
        let duration = self.duration.max(0.0).floor() as u64;
        if duration == 0 {
            return false;
        }
        let last_second = duration.saturating_sub(1);
        let position = (self.position.max(0.0).floor() as u64).min(last_second);
        let near_end = position.saturating_add(END_MARGIN_SECONDS) >= duration;
        self.record_progress(position, duration, completed || near_end)
    }
}

impl qobject::Player {
    fn notify(mut self: Pin<&mut Self>) {
        self.as_mut().changed();
    }

    fn stop_bt(mut self: Pin<&mut Self>) {
        let mut rust = self.as_mut().rust_mut();
        if let Some(session) = rust.bt.take() {
            session.stop();
        }
        rust.bt_active = false;
        rust.bt_progress = 0.0;
        rust.bt_status = QString::default();
        rust.bt_subtitle_slot = None;
        rust.bt_speed = 0;
        rust.bt_note.clear();
        let events = std::mem::replace(&mut rust.bt_events, Arc::new(Mutex::new(Vec::new())));
        let locked = events.lock();
        if let Ok(mut queue) = locked {
            queue.clear();
        }
    }

    pub fn open_file(mut self: Pin<&mut Self>, path: QString, subtitle_path: QString) {
        self.as_mut()
            .open_local(path.to_string(), subtitle_path.to_string(), None);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_file_with_context(
        mut self: Pin<&mut Self>,
        path: QString,
        subtitle_path: QString,
        title: QString,
        subject_id: i32,
        episode: f64,
        episode_type: i32,
        subject_title: QString,
        episode_label: QString,
        cover: QString,
    ) {
        let path = path.to_string();
        let subtitle = subtitle_path.to_string();
        let context = PlaybackContext::new(
            path.clone(),
            title.to_string(),
            subject_id,
            episode,
            episode_type,
            subject_title.to_string(),
            episode_label.to_string(),
            cover.to_string(),
            subtitle.clone(),
        );
        self.as_mut().open_local(path, subtitle, Some(context));
    }

    fn open_local(
        mut self: Pin<&mut Self>,
        path: String,
        subtitle_path: String,
        context: Option<PlaybackContext>,
    ) {
        if path.trim().is_empty() {
            self.as_mut().rust_mut().error = QString::from("没有选择文件");
            self.as_mut().notify();
            return;
        }

        let mut context = context.unwrap_or_else(|| {
            PlaybackContext::new(
                path.clone(),
                file_title(&path),
                0,
                0.0,
                0,
                String::new(),
                String::new(),
                String::new(),
                subtitle_path.clone(),
            )
        });
        if context.meta.title.trim().is_empty() {
            context.meta.title = file_title(&path);
        }
        let title = context.meta.title.clone();
        let history_key = context.key();

        {
            let mut rust = self.as_mut().rust_mut();
            rust.flush_progress(false);
            rust.current = None;
        }
        embed::stop();
        self.as_mut().stop_bt();

        let resume = self.as_mut().rust_mut().history.resume_for(&history_key);
        let generation = {
            let mut rust = self.as_mut().rust_mut();
            rust.embed_generation = rust.embed_generation.wrapping_add(1);
            rust.current = Some(context);
            rust.embed_generation
        };
        let events = Arc::clone(&self.events);
        let subtitles = if subtitle_path.trim().is_empty() {
            None
        } else {
            Some(SubtitleAssets::from_paths(vec![subtitle_path.into()]))
        };
        let settings = embed::SessionSettings::new(
            self.volume,
            self.muted,
            self.speed,
            embed::SubtitleStyle::default(),
            String::new(),
            String::new(),
            Vec::new(),
        );

        {
            let mut rust = self.as_mut().rust_mut();
            rust.status = QString::from("正在打开…");
            rust.title = QString::from(title.as_str());
            rust.playing = false;
            rust.paused = false;
            rust.position = 0.0;
            rust.duration = 0.0;
            rust.buffering = true;
            rust.has_video = true;
            rust.ended = false;
            rust.error = QString::default();
        }
        self.as_mut().notify();

        let result = embed::start(
            &path,
            &title,
            Arc::new(Cancel::default()),
            PlaybackExtras {
                subtitles,
                resume,
                ..PlaybackExtras::default()
            },
            settings,
            move |event| push_event(&events, generation, event),
        );
        if let Err(reason) = result {
            let mut rust = self.as_mut().rust_mut();
            rust.has_video = false;
            rust.buffering = false;
            rust.error = QString::from(reason.as_str());
            rust.status = QString::from("播放器启动失败");
            rust.current = None;
            drop(rust);
            self.as_mut().notify();
        }
    }

    pub fn open_initial(mut self: Pin<&mut Self>) {
        let path = self.initial_path.clone();
        if path.is_empty() {
            return;
        }
        if path.starts_with("magnet:")
            || path.starts_with("http://")
            || path.starts_with("https://")
        {
            self.as_mut().open_magnet(QString::from(path.as_str()));
            return;
        }
        let subtitle = std::env::args().nth(2).unwrap_or_default();
        self.as_mut().open_file(
            QString::from(path.as_str()),
            QString::from(subtitle.as_str()),
        );
    }

    pub fn open_magnet(mut self: Pin<&mut Self>, magnet: QString) {
        let source = magnet.to_string();
        let context = PlaybackContext::new(
            source.clone(),
            "BT 磁力".to_owned(),
            0,
            0.0,
            0,
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        );
        self.as_mut().open_bt_with_context(source, context);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_magnet_with_context(
        mut self: Pin<&mut Self>,
        magnet: QString,
        title: QString,
        subject_id: i32,
        episode: f64,
        episode_type: i32,
        subject_title: QString,
        episode_label: QString,
        cover: QString,
    ) {
        let source = magnet.to_string();
        let context = PlaybackContext::new(
            source.clone(),
            normal_title(title),
            subject_id,
            episode,
            episode_type,
            subject_title.to_string(),
            episode_label.to_string(),
            cover.to_string(),
            String::new(),
        );
        self.as_mut().open_bt_with_context(source, context);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_torrent(
        mut self: Pin<&mut Self>,
        url: QString,
        title: QString,
        subject_id: i32,
        episode: f64,
        episode_type: i32,
        subject_title: QString,
        episode_label: QString,
        cover: QString,
    ) {
        let source = url.to_string();
        let context = PlaybackContext::new(
            source.clone(),
            normal_title(title),
            subject_id,
            episode,
            episode_type,
            subject_title.to_string(),
            episode_label.to_string(),
            cover.to_string(),
            String::new(),
        );
        self.as_mut().open_bt_with_context(source, context);
    }

    fn open_bt_with_context(mut self: Pin<&mut Self>, source: String, context: PlaybackContext) {
        let source = source.trim().to_owned();
        if source.is_empty() {
            self.as_mut().rust_mut().error = QString::from("没有种子地址");
            self.as_mut().notify();
            return;
        }
        if let Err(reason) = embed::available() {
            {
                let mut rust = self.as_mut().rust_mut();
                rust.error = QString::from(format!("内嵌播放不可用：{reason}").as_str());
                rust.status = QString::from("BT 播放失败");
            }
            self.as_mut().notify();
            return;
        }

        {
            let mut rust = self.as_mut().rust_mut();
            rust.flush_progress(false);
            rust.current = None;
        }
        embed::stop();
        self.as_mut().stop_bt();
        let title = context.meta.title.clone();
        let subject_id = context.meta.subject_id;
        let episode = context.meta.episode;
        {
            let mut rust = self.as_mut().rust_mut();
            rust.embed_generation = rust.embed_generation.wrapping_add(1);
            rust.current = Some(context);
        }

        let config = BtConfig::from_env();
        let tags = config.subtitle_tags.clone();
        let slot: SubtitleSlot = Arc::new(Mutex::new(None));
        let bt_events = Arc::new(Mutex::new(Vec::new()));
        let events = Arc::clone(&bt_events);
        let session = BtSession::start(&source, config, move |event| {
            push_bt_event(&events, event);
        });

        {
            let mut rust = self.as_mut().rust_mut();
            rust.title = QString::from(title.as_str());
            rust.context_subject_id = subject_id;
            rust.context_episode = episode;
            rust.playing = false;
            rust.paused = false;
            rust.position = 0.0;
            rust.duration = 0.0;
            rust.buffering = true;
            rust.has_video = false;
            rust.ended = false;
            rust.error = QString::default();
            rust.bt_progress = 0.0;
            rust.bt_status = QString::from("正在获取种子信息…");
            rust.bt_tags = tags;
            rust.bt_speed = 0;
            rust.bt_note.clear();
            rust.bt_events = bt_events;
            match session {
                Ok(session) => {
                    rust.bt = Some(session);
                    rust.bt_active = true;
                    rust.bt_subtitle_slot = Some(slot);
                    rust.status = QString::from("正在获取种子信息…");
                }
                Err(reason) => {
                    rust.current = None;
                    rust.bt_active = false;
                    rust.buffering = false;
                    rust.status = QString::from("BT 播放失败");
                    rust.error = QString::from(reason.as_str());
                }
            }
        }
        self.as_mut().notify();
    }

    pub fn toggle_pause(&self) {
        embed::toggle_pause();
    }

    pub fn seek(&self, seconds: f64) {
        embed::seek_absolute(seconds);
    }

    pub fn set_volume(mut self: Pin<&mut Self>, volume: i32) {
        let volume = volume.clamp(0, 100);
        self.as_mut().rust_mut().volume = volume;
        embed::set_volume(volume);
        self.as_mut().notify();
    }

    pub fn toggle_mute(mut self: Pin<&mut Self>) {
        let muted = !self.muted;
        self.as_mut().rust_mut().muted = muted;
        embed::set_muted(muted);
        self.as_mut().notify();
    }

    pub fn set_speed(mut self: Pin<&mut Self>, speed: f64) {
        let speed = if speed.is_finite() {
            speed.clamp(0.5, 3.0)
        } else {
            1.0
        };
        self.as_mut().rust_mut().speed = speed;
        embed::set_speed(speed);
        self.as_mut().notify();
    }

    pub fn stop(mut self: Pin<&mut Self>) {
        {
            let mut rust = self.as_mut().rust_mut();
            let ended = rust.ended;
            rust.flush_progress(ended);
            rust.current = None;
        }
        embed::stop();
        self.as_mut().stop_bt();
        {
            let mut rust = self.as_mut().rust_mut();
            rust.playing = false;
            rust.paused = false;
            rust.buffering = false;
            rust.has_video = false;
            rust.ended = false;
            rust.status = QString::from("已停止");
        }
        self.as_mut().notify();
    }

    pub fn replay(&self) {
        embed::seek_absolute(0.0);
        embed::set_paused(false);
    }

    pub fn shutdown(mut self: Pin<&mut Self>) {
        {
            let mut rust = self.as_mut().rust_mut();
            let ended = rust.ended;
            rust.flush_progress(ended);
            rust.current = None;
        }
        embed::shutdown_all();
        self.as_mut().stop_bt();
    }

    pub fn resume_history(mut self: Pin<&mut Self>, key: QString) {
        let key = key.to_string();
        let item = self.as_mut().rust_mut().history.get(&key).cloned();
        let Some(item) = item else {
            let mut rust = self.as_mut().rust_mut();
            rust.error = QString::from("这条观看记录已经不存在");
            drop(rust);
            self.as_mut().notify();
            return;
        };
        let context = PlaybackContext::from_history(&item);
        match item.source_kind {
            SourceKind::Local => {
                self.as_mut()
                    .open_local(item.source, item.subtitle, Some(context));
            }
            SourceKind::Magnet | SourceKind::Torrent => {
                self.as_mut().open_bt_with_context(item.source, context);
            }
        }
    }

    pub fn remove_history(mut self: Pin<&mut Self>, key: QString) {
        let mut rust = self.as_mut().rust_mut();
        if rust.history.remove(&key.to_string()) {
            rust.continue_json = history_json(&rust.history);
        }
        drop(rust);
        self.as_mut().notify();
    }

    pub fn tick(mut self: Pin<&mut Self>) {
        let events = {
            let mut queue = self
                .events
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *queue)
        };
        let bt_events = {
            let mut queue = self
                .bt_events
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *queue)
        };
        let start_events = Arc::clone(&self.events);

        let mut changed = false;
        let mut rust = self.as_mut().rust_mut();
        for event in bt_events {
            match event {
                BtEvent::Resolving => {
                    rust.bt_status = QString::from("正在获取种子信息…");
                    changed = true;
                }
                BtEvent::Streaming {
                    url,
                    title,
                    video_bytes,
                    subtitle_count,
                } => {
                    let display_title = title.clone();
                    let late = rust
                        .bt_subtitle_slot
                        .clone()
                        .map(|slot| crate::player::subtitles::LateSubtitles { slot });
                    let settings = embed::SessionSettings::new(
                        rust.volume,
                        rust.muted,
                        rust.speed,
                        embed::SubtitleStyle::default(),
                        String::new(),
                        String::new(),
                        rust.bt_tags.clone(),
                    );
                    let resume = rust
                        .current
                        .as_ref()
                        .map(|context| context.key())
                        .and_then(|key| rust.history.resume_for(&key));
                    let notify = {
                        let events = Arc::clone(&start_events);
                        let generation = rust.embed_generation;
                        move |event| push_event(&events, generation, event)
                    };
                    eprintln!(
                        "[ani-qt] BT 已就绪：{}（{} 字节，{} 条字幕）",
                        display_title, video_bytes, subtitle_count
                    );
                    match embed::start(
                        &url,
                        &title,
                        Arc::new(Cancel::default()),
                        PlaybackExtras {
                            late,
                            resume,
                            ..PlaybackExtras::default()
                        },
                        settings,
                        notify,
                    ) {
                        Ok(_) => {
                            rust.title = QString::from(display_title.as_str());
                            rust.has_video = true;
                            rust.buffering = true;
                            rust.ended = false;
                            rust.status = QString::from("BT 播放中");
                            rust.bt_note = if subtitle_count > 0 {
                                format!("{subtitle_count} 条字幕待挂载")
                            } else {
                                String::new()
                            };
                            rust.bt_status = QString::from(
                                bt_status_text(rust.bt_progress, rust.bt_speed, &rust.bt_note)
                                    .as_str(),
                            );
                        }
                        Err(reason) => {
                            if let Some(session) = rust.bt.take() {
                                session.stop();
                            }
                            rust.bt_active = false;
                            rust.has_video = false;
                            rust.buffering = false;
                            rust.status = QString::from("BT 播放失败");
                            rust.error = QString::from(reason.as_str());
                            rust.current = None;
                        }
                    }
                    changed = true;
                }
                BtEvent::Subtitles { paths, note } => {
                    let count = paths.len();
                    if count > 0 {
                        if let Some(slot) = &rust.bt_subtitle_slot {
                            if let Ok(mut guard) = slot.lock() {
                                *guard = Some(SubtitleAssets::from_paths(paths));
                            }
                        }
                    }
                    rust.bt_note = match note {
                        Some(note) => note,
                        None if count > 0 => format!("已挂载 {count} 条外挂字幕"),
                        None => String::new(),
                    };
                    rust.bt_status = QString::from(
                        bt_status_text(rust.bt_progress, rust.bt_speed, &rust.bt_note).as_str(),
                    );
                    changed = true;
                }
                BtEvent::Progress {
                    bytes,
                    total_bytes,
                    bytes_per_second,
                } => {
                    rust.bt_progress = if total_bytes > 0 {
                        (bytes as f64 / total_bytes as f64).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    rust.bt_speed = bytes_per_second;
                    rust.bt_status = QString::from(
                        bt_status_text(rust.bt_progress, rust.bt_speed, &rust.bt_note).as_str(),
                    );
                    changed = true;
                }
                BtEvent::Failed(reason) => {
                    if let Some(session) = rust.bt.take() {
                        session.stop();
                    }
                    rust.bt_active = false;
                    rust.status = QString::from("BT 播放失败");
                    rust.error = QString::from(reason.as_str());
                    if !rust.has_video {
                        rust.buffering = false;
                        rust.current = None;
                    }
                    changed = true;
                }
                BtEvent::Stopped => {
                    if rust.bt_active {
                        rust.bt_active = false;
                        if !rust.has_video {
                            rust.buffering = false;
                            rust.current = None;
                        }
                        changed = true;
                    }
                }
            }
        }
        for (generation, event) in events {
            if generation != rust.embed_generation {
                continue;
            }
            match event {
                StartEvent::Ready { subtitle_note } => {
                    rust.playing = true;
                    rust.paused = false;
                    rust.buffering = false;
                    rust.status = QString::from("播放中");
                    if let Some(note) = subtitle_note {
                        rust.error = QString::from(note.as_str());
                    }
                    changed = true;
                }
                StartEvent::Failed(reason) => {
                    if let Some(session) = rust.bt.take() {
                        session.stop();
                    }
                    rust.playing = false;
                    rust.paused = false;
                    rust.buffering = false;
                    rust.has_video = false;
                    rust.bt_active = false;
                    rust.current = None;
                    rust.error = QString::from(reason.as_str());
                    rust.status = QString::from("播放失败");
                    changed = true;
                }
                StartEvent::Stopped { progress, end } => {
                    if let Some(progress) = progress {
                        let completed = end == EndReason::Eof
                            || progress.seconds.saturating_add(END_MARGIN_SECONDS)
                                >= progress.duration;
                        rust.record_progress(progress.seconds, progress.duration, completed);
                    }
                    if let Some(session) = rust.bt.take() {
                        session.stop();
                    }
                    rust.playing = false;
                    rust.paused = false;
                    rust.buffering = false;
                    rust.has_video = false;
                    rust.bt_active = false;
                    rust.current = None;
                    rust.status = QString::from("已停止");
                    changed = true;
                }
                StartEvent::Progress { progress } => {
                    if rust.record_progress(progress.seconds, progress.duration, false) {
                        changed = true;
                    }
                }
                StartEvent::Cancelled => {}
            }
        }

        if rust.has_video {
            let position = embed::position().unwrap_or(0.0);
            let duration = embed::duration().unwrap_or(0.0);
            let paused = embed::is_paused();
            let buffering = embed::buffering();
            let volume = embed::volume();
            let muted = embed::muted();
            let speed = embed::speed();
            let ended = embed::eof_reached();
            if (rust.position - position).abs() > 0.001 {
                rust.position = position;
                changed = true;
            }
            if (rust.duration - duration).abs() > 0.001 {
                rust.duration = duration;
                changed = true;
            }
            if rust.paused != paused {
                rust.paused = paused;
                changed = true;
            }
            if rust.buffering != buffering {
                rust.buffering = buffering;
                changed = true;
            }
            if rust.volume != volume {
                rust.volume = volume;
                changed = true;
            }
            if rust.muted != muted {
                rust.muted = muted;
                changed = true;
            }
            if (rust.speed - speed).abs() > 0.001 {
                rust.speed = speed;
                changed = true;
            }
            if rust.ended != ended {
                rust.ended = ended;
                rust.status = if ended {
                    QString::from("播放结束")
                } else {
                    QString::from("播放中")
                };
                if ended {
                    rust.paused = true;
                }
                changed = true;
            }
        }
        drop(rust);
        if changed {
            self.as_mut().notify();
        }
    }
}
