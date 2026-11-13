//! QML 播放器桥接：只暴露最小控制面，播放线程通过事件队列回投。

use std::pin::Pin;
use std::sync::{Arc, Mutex};

use cxx_qt::CxxQtType;
use cxx_qt_lib::QString;

use crate::player::embed;
use crate::player::subtitles::SubtitleAssets;
use crate::player::{PlaybackExtras, StartEvent};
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
        type Player = super::PlayerRust;

        #[qsignal]
        fn changed(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "openFile"]
        fn open_file(self: Pin<&mut Self>, path: QString, subtitle_path: QString);

        #[qinvokable]
        #[cxx_name = "openInitial"]
        fn open_initial(self: Pin<&mut Self>);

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
        fn shutdown(self: &Self);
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
    events: Arc<Mutex<Vec<StartEvent>>>,
    initial_path: String,
}

impl Default for PlayerRust {
    fn default() -> Self {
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
            events: Arc::new(Mutex::new(Vec::new())),
            initial_path: std::env::args().nth(1).unwrap_or_default(),
        }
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

fn push_event(events: &Arc<Mutex<Vec<StartEvent>>>, event: StartEvent) {
    if let Ok(mut queue) = events.lock() {
        queue.push(event);
    }
}

impl qobject::Player {
    fn notify(mut self: Pin<&mut Self>) {
        self.as_mut().changed();
    }

    pub fn open_file(mut self: Pin<&mut Self>, path: QString, subtitle_path: QString) {
        let path = path.to_string();
        let subtitle_path = subtitle_path.to_string();
        if path.trim().is_empty() {
            self.as_mut().rust_mut().error = QString::from("没有选择文件");
            self.as_mut().notify();
            return;
        }

        let title = file_title(&path);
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

        embed::stop();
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
                ..PlaybackExtras::default()
            },
            settings,
            move |event| push_event(&events, event),
        );
        if let Err(reason) = result {
            let mut rust = self.as_mut().rust_mut();
            rust.has_video = false;
            rust.buffering = false;
            rust.error = QString::from(reason.as_str());
            rust.status = QString::from("播放器启动失败");
            drop(rust);
            self.as_mut().notify();
        }
    }

    pub fn open_initial(mut self: Pin<&mut Self>) {
        let path = self.initial_path.clone();
        if path.is_empty() {
            return;
        }
        let subtitle = std::env::args().nth(2).unwrap_or_default();
        self.as_mut()
            .open_file(QString::from(path.as_str()), QString::from(subtitle.as_str()));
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
        embed::stop();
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

    pub fn shutdown(&self) {
        embed::shutdown_all();
    }

    pub fn tick(mut self: Pin<&mut Self>) {
        let events = {
            let mut queue = self
                .events
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *queue)
        };

        let mut changed = false;
        let mut rust = self.as_mut().rust_mut();
        for event in events {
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
                    rust.playing = false;
                    rust.paused = false;
                    rust.buffering = false;
                    rust.has_video = false;
                    rust.error = QString::from(reason.as_str());
                    rust.status = QString::from("播放失败");
                    changed = true;
                }
                StartEvent::Stopped { .. } => {
                    rust.playing = false;
                    rust.paused = false;
                    rust.buffering = false;
                    rust.has_video = false;
                    rust.status = QString::from("已停止");
                    changed = true;
                }
                StartEvent::Progress { .. } | StartEvent::Cancelled => {}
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
