//! libmpv 生命周期与事件循环（运行在独立的 `mocchi-embed-mpv` 线程）。
//!
//! 只把 URL 通过 `loadfile` 命令交给 mpv：不进 argv、不落盘，日志只打脱敏后的主机名。

use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use libmpv2::{mpv_error, Error, Format, Mpv};
use libmpv2_sys::{
    mpv_event_end_file, mpv_event_id_MPV_EVENT_END_FILE, mpv_event_id_MPV_EVENT_FILE_LOADED,
    mpv_event_id_MPV_EVENT_LOG_MESSAGE, mpv_event_id_MPV_EVENT_NONE,
    mpv_event_id_MPV_EVENT_PROPERTY_CHANGE, mpv_event_id_MPV_EVENT_SHUTDOWN,
    mpv_event_id_MPV_EVENT_START_FILE, mpv_event_log_message, mpv_event_property,
    mpv_event_start_file, mpv_format_MPV_FORMAT_DOUBLE, mpv_format_MPV_FORMAT_FLAG,
    mpv_format_MPV_FORMAT_INT64, mpv_format_MPV_FORMAT_NODE, mpv_format_MPV_FORMAT_NODE_ARRAY,
    mpv_format_MPV_FORMAT_NODE_MAP, mpv_free_node_contents, mpv_get_property, mpv_node,
    mpv_node_list, mpv_wait_event,
};
use std::ffi::CStr;
use std::mem::MaybeUninit;
use std::ptr;

use super::{
    anime4k, clear_current, color, conf, Anime4kMode, ChapterInfo, Control, EngineMessage,
    EngineProfile, LoadRequest, Session, SessionSettings, Shared, SubtitleStyle, TrackInfo,
    TrackKind, WaylandSocketGuard,
};
use crate::player::progress::ProgressTracker;
use crate::player::screensaver::ScreenInhibitor;
use crate::player::subtitles::{take_slot, SubtitleAssets};
use crate::player::{PlaybackExtras, StartEvent};

/// 事件循环最长阻塞时间；界面控制命令靠它及时生效。
const EVENT_TIMEOUT: f64 = 0.05;
/// 缓冲区间刷新间隔：mpv demuxer 的区间变化不必逐帧通知，200ms 足够跟手。
const CACHE_RANGES_POLL: Duration = Duration::from_millis(200);
/// HTTP(S) 流的默认前向 demuxer 缓存上限。
const STREAM_DEMUXER_MAX_BYTES: u64 = 96 * 1024 * 1024;
/// HTTP(S) 流的默认回退 demuxer 缓存上限。
const STREAM_DEMUXER_MAX_BACK_BYTES: u64 = 32 * 1024 * 1024;

struct MpvDefaults {
    user_agent: String,
    referrer: String,
    http_header_fields: String,
    cache_pause_wait: Option<f64>,
    demuxer_max_bytes: Option<i64>,
    demuxer_max_back_bytes: Option<i64>,
    alang: String,
    slang: String,
    base_shaders: Vec<(String, String)>,
    user_options: Vec<String>,
}

impl MpvDefaults {
    fn user_defined(&self, name: &str) -> bool {
        self.user_options
            .iter()
            .any(|option| option.eq_ignore_ascii_case(name))
    }
}

struct Active {
    session: Arc<Session>,
    url: String,
    title: String,
    notify: Box<dyn Fn(StartEvent) + Send + Sync>,
    settings: SessionSettings,
    tracker: ProgressTracker,
    subtitles: Option<SubtitleAssets>,
    late: Option<crate::player::subtitles::LateSubtitles>,
    late_held: Vec<SubtitleAssets>,
    next_sub_id: u64,
    selected: bool,
    resume_fallback: Option<u64>,
    load_attempts: usize,
    http_error: Option<String>,
    log_hint: Option<String>,
    ready: bool,
    awaiting_start_file: bool,
    last_cache_ranges_poll: Instant,
    anime4k_requested: Anime4kMode,
    anime4k_tier: Anime4kMode,
    anime4k_ctx: anime4k::AutoContext,
    entry_id: Option<i64>,
}

enum ActiveEnd {
    Eof,
    Cancelled,
    Shutdown,
    Premature,
    Failed(String),
}

struct WaitError {
    retryable: bool,
    description: String,
    debug: String,
}

impl WaitError {
    fn from_error(err: &Error) -> Self {
        Self {
            retryable: is_retryable_load_error(err),
            description: describe_error(err),
            debug: format!("{err:?}"),
        }
    }
}

enum OwnedProperty {
    Flag(bool),
    Double(f64),
    Int64(i64),
    Other,
}

enum OwnedEvent {
    StartFile { entry_id: i64 },
    FileLoaded,
    PropertyChange { name: String, change: OwnedProperty },
    LogMessage { prefix: String, text: String },
    EndFile { reason: u32, entry_id: i64 },
    Shutdown,
    Other,
    Error(WaitError),
}

#[allow(non_upper_case_globals)]
fn wait_owned_event(mpv: &Mpv, timeout: f64) -> Option<OwnedEvent> {
    let raw = unsafe { *mpv_wait_event(mpv.ctx.as_ptr(), timeout) };
    if raw.event_id == mpv_event_id_MPV_EVENT_NONE {
        return None;
    }
    if raw.error != 0 {
        return Some(OwnedEvent::Error(WaitError::from_error(&Error::Raw(
            raw.error,
        ))));
    }
    let event = match raw.event_id {
        mpv_event_id_MPV_EVENT_START_FILE => {
            let entry_id = if raw.data.is_null() {
                0
            } else {
                unsafe { (*(raw.data as *const mpv_event_start_file)).playlist_entry_id }
            };
            OwnedEvent::StartFile { entry_id }
        }
        mpv_event_id_MPV_EVENT_FILE_LOADED => OwnedEvent::FileLoaded,
        mpv_event_id_MPV_EVENT_PROPERTY_CHANGE => {
            if raw.data.is_null() {
                OwnedEvent::Other
            } else {
                let property = unsafe { &*(raw.data as *const mpv_event_property) };
                let name = if property.name.is_null() {
                    String::new()
                } else {
                    unsafe { CStr::from_ptr(property.name) }
                        .to_string_lossy()
                        .into_owned()
                };
                let change = if property.data.is_null() {
                    OwnedProperty::Other
                } else {
                    match property.format {
                        mpv_format_MPV_FORMAT_FLAG => {
                            OwnedProperty::Flag(unsafe { *(property.data as *const bool) })
                        }
                        mpv_format_MPV_FORMAT_DOUBLE => {
                            OwnedProperty::Double(unsafe { *(property.data as *const f64) })
                        }
                        mpv_format_MPV_FORMAT_INT64 => {
                            OwnedProperty::Int64(unsafe { *(property.data as *const i64) })
                        }
                        _ => OwnedProperty::Other,
                    }
                };
                OwnedEvent::PropertyChange { name, change }
            }
        }
        mpv_event_id_MPV_EVENT_LOG_MESSAGE => {
            if raw.data.is_null() {
                OwnedEvent::Other
            } else {
                let message = unsafe { &*(raw.data as *const mpv_event_log_message) };
                let string = |ptr: *const std::ffi::c_char| {
                    if ptr.is_null() {
                        String::new()
                    } else {
                        unsafe { CStr::from_ptr(ptr) }
                            .to_string_lossy()
                            .into_owned()
                    }
                };
                OwnedEvent::LogMessage {
                    prefix: string(message.prefix),
                    text: string(message.text),
                }
            }
        }
        mpv_event_id_MPV_EVENT_END_FILE => {
            if raw.data.is_null() {
                OwnedEvent::Other
            } else {
                let end = unsafe { &*(raw.data as *const mpv_event_end_file) };
                if end.error != 0 {
                    OwnedEvent::Error(WaitError::from_error(&Error::Raw(end.error)))
                } else {
                    OwnedEvent::EndFile {
                        reason: end.reason,
                        entry_id: end.playlist_entry_id,
                    }
                }
            }
        }
        mpv_event_id_MPV_EVENT_SHUTDOWN => OwnedEvent::Shutdown,
        _ => OwnedEvent::Other,
    };
    Some(event)
}

fn entry_matches(expected: Option<i64>, actual: i64) -> bool {
    expected.is_none() || actual <= 0 || expected == Some(actual)
}

fn source_path_matches(path: &str, url: &str) -> bool {
    if path == url {
        return true;
    }
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    parsed.scheme() == "file"
        && parsed
            .to_file_path()
            .is_ok_and(|file_path| file_path == std::path::Path::new(path))
}

struct EngineState {
    shared: Arc<Shared>,
    profile: EngineProfile,
    backend: anime4k::RenderBackend,
    software: bool,
    user_conf: Option<conf::Parsed>,
    mpv: Option<Mpv>,
    current_target: Option<color::ColorTarget>,
    defaults: Option<MpvDefaults>,
    shader_state: Option<Anime4kMode>,
    inhibitor: ScreenInhibitor,
    guard: Option<WaylandSocketGuard>,
    active: Option<Active>,
    shutdown: bool,
    engine_fatal: bool,
}

impl EngineState {
    fn new(shared: Arc<Shared>, guard: WaylandSocketGuard, profile: EngineProfile) -> Self {
        let backend = if profile.gpu_api == "vulkan" {
            anime4k::RenderBackend::Vulkan
        } else {
            anime4k::RenderBackend::OpenGL
        };
        let software_reason = anime4k::runtime_software_reason(backend);
        if let Some(reason) = &software_reason {
            eprintln!("[mocchi] 检测到软件渲染：{reason}");
        }
        let user_conf = profile.conf.as_deref().map(conf::Parsed::load);
        Self {
            shared,
            profile,
            backend,
            software: software_reason.is_some(),
            user_conf,
            mpv: None,
            current_target: None,
            defaults: None,
            shader_state: None,
            inhibitor: ScreenInhibitor::new(),
            guard: Some(guard),
            active: None,
            shutdown: false,
            engine_fatal: false,
        }
    }

    fn handle_message(&mut self, message: EngineMessage) {
        match message {
            EngineMessage::Load(request) => self.handle_load(*request),
            EngineMessage::Control(control) => self.handle_control(control),
            EngineMessage::Shutdown => self.shutdown = true,
        }
    }

    fn handle_load(&mut self, request: LoadRequest) {
        let LoadRequest {
            session,
            url,
            title,
            extras,
            settings,
            notify,
        } = request;

        if self.active.is_some() {
            // 新 Load 会紧跟着用 loadfile replace 换文件；这里只收尾旧会话。
            self.finish_active(ActiveEnd::Cancelled, false);
        }

        if self.mpv.is_none() {
            match create_engine_mpv(&self.profile, self.user_conf.as_ref()) {
                Ok((mpv, target, defaults)) => {
                    self.mpv = Some(mpv);
                    self.current_target = target;
                    self.defaults = Some(defaults);
                    self.shader_state = None;
                }
                Err(err) => {
                    let reason = describe_error(&err);
                    eprintln!("[mocchi] 内嵌播放器初始化失败：{reason}");
                    notify(StartEvent::Failed(format!(
                        "内嵌播放器初始化失败：{reason}"
                    )));
                    clear_current(&session);
                    self.engine_fatal = true;
                    return;
                }
            }
        }

        let requested = settings.anime4k;
        let context = anime4k_context(&self.shared, self.backend, self.software);
        let decision = anime4k::resolve(requested, &context);
        if requested == Anime4kMode::Auto {
            eprintln!(
                "[mocchi] 自动超分 → {}（{}）",
                decision.tier.label(),
                decision.reason
            );
        }
        session.set_anime4k_status(decision.tier, decision.reason.clone());

        let resume_seconds = extras
            .resume
            .filter(|progress| progress.seconds >= 2)
            .map(|progress| progress.seconds);
        let resume_fallback = {
            let mpv = self.mpv.as_ref().expect("mpv initialized above");
            let defaults = self.defaults.as_ref().expect("defaults initialized above");
            apply_session_settings(
                mpv,
                &settings,
                &title,
                &url,
                decision.tier,
                resume_seconds,
                defaults,
                &mut self.shader_state,
            )
        };

        let PlaybackExtras {
            subtitles,
            late,
            resume,
        } = extras;
        let fallback_duration = resume.map(|progress| progress.duration);
        let tracker = ProgressTracker::new(
            resume.map(|progress| progress.seconds as f64),
            None,
            fallback_duration,
            Instant::now(),
        );
        let mut active = Active {
            session: Arc::clone(&session),
            url,
            title,
            notify,
            settings,
            tracker,
            subtitles,
            late,
            late_held: Vec::new(),
            next_sub_id: 0,
            selected: false,
            resume_fallback,
            load_attempts: 0,
            http_error: None,
            log_hint: None,
            ready: false,
            awaiting_start_file: true,
            last_cache_ranges_poll: Instant::now(),
            anime4k_requested: requested,
            anime4k_tier: decision.tier,
            anime4k_ctx: context,
            entry_id: None,
        };

        self.shared.set_accept_frames(false);
        self.shared.clear_frame();
        let load_args = [active.url.as_str(), "replace"];
        let result = self
            .mpv
            .as_ref()
            .expect("mpv initialized above")
            .command("loadfile", &load_args);
        if let Err(err) = result {
            eprintln!("[mocchi] 内嵌播放器加载失败：{}", describe_error(&err));
            (active.notify)(StartEvent::Failed(failure_message(
                &active.title,
                &describe_error(&err),
            )));
            clear_current(&session);
            self.engine_fatal = true;
            return;
        }
        active.entry_id = self
            .mpv
            .as_ref()
            .expect("mpv initialized above")
            .get_property::<i64>("playlist/0/id")
            .ok();
        self.active = Some(active);
    }

    fn handle_control(&mut self, control: Control) {
        if let Control::SetColorTarget(target) = control {
            if let Some(mpv) = self.mpv.as_ref() {
                if let Some(target) = color::target_update(self.current_target, target) {
                    apply_color_target(mpv, target);
                    self.current_target = Some(target);
                }
            }
            return;
        }
        let Some(mpv) = self.mpv.as_ref() else {
            return;
        };
        let Some(defaults) = self.defaults.as_ref() else {
            return;
        };
        let Some(active) = self.active.as_mut() else {
            return;
        };
        match control {
            Control::TogglePause => {
                let paused = active.session.is_paused();
                if let Err(err) = mpv.set_property("pause", !paused) {
                    eprintln!("[mocchi] 内嵌播放器切换暂停失败：{err}");
                }
            }
            Control::SetPaused(paused) => {
                if let Err(err) = mpv.set_property("pause", paused) {
                    eprintln!("[mocchi] 内嵌播放器设置暂停失败：{err}");
                }
                active.session.set_paused(paused);
            }
            Control::SeekAbsolute(seconds) => {
                let target = format!("{seconds:.3}");
                if let Err(err) = mpv.command("seek", &[&target, "absolute"]) {
                    eprintln!("[mocchi] 内嵌播放器跳转失败：{err}");
                }
            }
            Control::SetVolume(volume) => {
                if let Err(err) = mpv.set_property("volume", volume) {
                    eprintln!("[mocchi] 内嵌播放器调音量失败：{err}");
                }
            }
            Control::SetMuted(muted) => {
                if let Err(err) = mpv.set_property("mute", muted) {
                    eprintln!("[mocchi] 内嵌播放器切换静音失败：{err}");
                }
            }
            Control::SetSpeed(speed) => {
                if let Err(err) = mpv.set_property("speed", speed) {
                    eprintln!("[mocchi] 内嵌播放器改倍速失败：{err}");
                }
                active.session.set_speed(speed);
            }
            Control::SelectTrack { kind, id } => {
                let name = match kind {
                    TrackKind::Audio => "aid",
                    TrackKind::Subtitle => "sid",
                    TrackKind::Video => "vid",
                };
                let result = if id < 0 {
                    mpv.set_property(name, String::from("no"))
                } else {
                    mpv.set_property(name, id)
                };
                if let Err(err) = result {
                    eprintln!("[mocchi] 内嵌播放器切换轨道失败（{name}={id}）：{err}");
                }
                active.session.set_tracks(track_snapshot(mpv));
            }
            Control::SubtitleStyle(style) => apply_subtitle_style(mpv, &style),
            Control::SetAnime4k(mode) => {
                active.anime4k_requested = mode;
                let decision = anime4k::resolve(mode, &active.anime4k_ctx);
                if decision.tier != active.anime4k_tier {
                    apply_anime4k(
                        mpv,
                        decision.tier,
                        &defaults.base_shaders,
                        &mut self.shader_state,
                    );
                    active.anime4k_tier = decision.tier;
                }
                active
                    .session
                    .set_anime4k_status(decision.tier, decision.reason);
            }
            Control::SetColorTarget(_) => unreachable!("handled above"),
        }
    }

    fn poll_runtime(&mut self) {
        if let Some(reason) = self.shared.proxy_error() {
            self.finish_active(ActiveEnd::Failed(reason), false);
            self.engine_fatal = true;
            return;
        }
        if self.shared.proxy_stop.load(Ordering::Acquire) {
            self.finish_active(ActiveEnd::Failed("内嵌播放代理已停止".to_owned()), false);
            self.engine_fatal = true;
            return;
        }
        let cancelled = self
            .active
            .as_ref()
            .is_some_and(|active| active.session.cancel().is_cancelled());
        if cancelled {
            self.finish_active(ActiveEnd::Cancelled, true);
        }
        if self.guard.is_some() && self.shared.wayland_connected() {
            eprintln!("[mocchi] 内嵌播放器已连上 Wayland 代理，恢复 WAYLAND_SOCKET");
            self.guard.take();
        }
        let Some(mpv) = self.mpv.as_ref() else {
            return;
        };
        let Some(defaults) = self.defaults.as_ref() else {
            return;
        };
        let Some(active) = self.active.as_ref() else {
            return;
        };

        let context = anime4k_context(&self.shared, self.backend, self.software);
        if active.anime4k_requested == Anime4kMode::Auto && context != active.anime4k_ctx {
            let decision = anime4k::resolve(Anime4kMode::Auto, &context);
            if decision.tier != active.anime4k_tier {
                eprintln!(
                    "[mocchi] 自动超分 → {}（{}）",
                    decision.tier.label(),
                    decision.reason
                );
                apply_anime4k(
                    mpv,
                    decision.tier,
                    &defaults.base_shaders,
                    &mut self.shader_state,
                );
            }
            if let Some(active) = self.active.as_mut() {
                active.anime4k_ctx = context;
                active.anime4k_tier = decision.tier;
                active
                    .session
                    .set_anime4k_status(decision.tier, decision.reason);
            }
        }

        let late_assets = self.active.as_mut().and_then(|active| {
            if !active.ready {
                return None;
            }
            active.late.as_ref().and_then(|late| take_slot(&late.slot))
        });
        if let Some(assets) = late_assets {
            if !assets.is_empty() {
                let Some(active) = self.active.as_mut() else {
                    return;
                };
                let note = attach_subtitles(
                    mpv,
                    &assets,
                    &mut active.next_sub_id,
                    &active.settings.sub_name_tags,
                    &mut active.selected,
                );
                match note {
                    None => eprintln!("[mocchi] 字幕：播放中补挂 {} 条", assets.tracks().len()),
                    Some(note) => eprintln!("[mocchi] 字幕：播放中补挂失败：{note}"),
                }
                active.session.set_tracks(track_snapshot(mpv));
            }
            if let Some(active) = self.active.as_mut() {
                active.late_held.push(assets);
            }
        }

        let poll_cache = self.active.as_ref().is_some_and(|active| {
            active.ready && active.last_cache_ranges_poll.elapsed() >= CACHE_RANGES_POLL
        });
        if poll_cache {
            let ranges = read_cache_ranges(mpv);
            if let Some(active) = self.active.as_mut() {
                active.last_cache_ranges_poll = Instant::now();
                active.session.set_cache_ranges(ranges);
            }
        }
    }

    fn handle_mpv_event(&mut self, event: Option<OwnedEvent>) {
        let Some(event) = event else {
            return;
        };
        match event {
            OwnedEvent::StartFile { entry_id } => self.on_start_file(entry_id),
            OwnedEvent::FileLoaded => self.on_file_loaded(),
            OwnedEvent::PropertyChange { name, change } => {
                self.on_property_change(&name, change);
            }
            OwnedEvent::LogMessage { prefix, text } => self.on_log_message(&prefix, &text),
            OwnedEvent::EndFile { reason, entry_id } => self.on_end_file(reason, entry_id),
            OwnedEvent::Shutdown => {
                self.finish_active(ActiveEnd::Shutdown, false);
                self.engine_fatal = true;
            }
            OwnedEvent::Other => {}
            OwnedEvent::Error(err) => self.on_wait_error(&err),
        }
    }

    fn on_start_file(&mut self, entry_id: i64) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        let Some(expected) = active.entry_id else {
            return;
        };
        if !active.awaiting_start_file || entry_id <= 0 || entry_id != expected {
            return;
        }
        active.awaiting_start_file = false;
        self.shared.clear_frame();
        self.shared.set_accept_frames(true);
    }

    fn on_file_loaded(&mut self) {
        let Some(active) = self.active.as_ref() else {
            return;
        };
        if active.ready {
            return;
        }
        let url = active.url.clone();
        let awaiting = active.awaiting_start_file;
        let Some(mpv) = self.mpv.as_ref() else {
            return;
        };
        let path: String = mpv.get_property("path").unwrap_or_default();
        if !source_path_matches(&path, &url) {
            return;
        }
        if awaiting {
            if let Some(active) = self.active.as_mut() {
                active.awaiting_start_file = false;
            }
            self.shared.clear_frame();
            self.shared.set_accept_frames(true);
        }
        let note = {
            let active = self.active.as_mut().expect("checked above");
            let note = active.subtitles.as_ref().and_then(|assets| {
                attach_subtitles(
                    mpv,
                    assets,
                    &mut active.next_sub_id,
                    &active.settings.sub_name_tags,
                    &mut active.selected,
                )
            });
            if let Some(seconds) = active.resume_fallback.take() {
                let target = format!("{seconds}.000");
                if let Err(err) = mpv.command("seek", &[&target, "absolute"]) {
                    eprintln!("[mocchi] 恢复播放进度失败（只记日志）：{err}");
                }
            }
            active.session.set_tracks(track_snapshot(mpv));
            active.session.set_chapters(chapter_snapshot(mpv));
            set_video_bitrate(mpv, &active.session);
            active.ready = true;
            active.last_cache_ranges_poll = Instant::now();
            note
        };
        let paused = self
            .active
            .as_ref()
            .is_some_and(|active| active.session.is_paused());
        self.inhibitor.set_active(!paused);
        if let Some(active) = self.active.as_ref() {
            (active.notify)(StartEvent::Ready {
                subtitle_note: note,
            });
        }
    }

    fn on_property_change(&mut self, name: &str, change: OwnedProperty) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        if active.awaiting_start_file {
            return;
        }
        let mut pause_changed = None;
        let mut vo_connected = false;
        let mut vo_failed = false;
        match (name, change) {
            ("time-pos", OwnedProperty::Double(position)) => {
                active.session.set_position(valid_seconds(position));
                active.tracker.update_values(valid_seconds(position), None);
            }
            ("duration", OwnedProperty::Double(duration)) => {
                active.session.set_duration(valid_seconds(duration));
                active.tracker.update_values(None, valid_seconds(duration));
            }
            ("pause", OwnedProperty::Flag(paused)) => {
                active.session.set_paused(paused);
                if active.ready {
                    pause_changed = Some(paused);
                }
            }
            // mpv 原生键位（↑↓ / m / `[` `]`）也能调音量、静音、倍速：
            // 同步回会话，界面据此显示（键位交给 mpv 时尤其重要）。
            ("volume", OwnedProperty::Double(volume)) => {
                active
                    .session
                    .set_volume(volume.round().clamp(0.0, 100.0) as i32);
            }
            ("mute", OwnedProperty::Flag(muted)) => active.session.set_muted(muted),
            ("speed", OwnedProperty::Double(speed)) => active.session.set_speed(speed),
            ("video-bitrate", OwnedProperty::Double(bits_per_second)) => {
                active.session.set_video_bitrate_bps(bits_per_second);
            }
            ("video-bitrate", OwnedProperty::Int64(bits_per_second)) => {
                active.session.set_video_bitrate_bps(bits_per_second as f64);
            }
            // 缓冲 / 跳转 / 起播前核心空闲：界面据此显示加载环，而不是停在旧画面。
            ("paused-for-cache", OwnedProperty::Flag(buffering)) => {
                active.session.set_paused_for_cache(buffering);
            }
            ("seeking", OwnedProperty::Flag(seeking)) => active.session.set_seeking(seeking),
            ("core-idle", OwnedProperty::Flag(idle)) => active.session.set_core_idle(idle),
            ("eof-reached", OwnedProperty::Flag(reached)) => {
                active.session.set_eof_reached(reached);
            }
            ("vo-configured", OwnedProperty::Flag(true)) => {
                if self.shared.wayland_connected() {
                    vo_connected = true;
                } else {
                    // VO 配置成功却没走过内嵌代理：mpv 连到了别的地方，
                    // 画面不可能进 Mocchi 窗口。中止，绝不留黑浮层。
                    vo_failed = true;
                }
            }
            _ => {}
        }
        if let Some(paused) = pause_changed {
            self.inhibitor.set_active(!paused);
        }
        if vo_connected {
            self.guard.take();
        }
        if vo_failed {
            self.finish_active(
                ActiveEnd::Failed("播放器没有接管内嵌画面（渲染器异常）".to_owned()),
                false,
            );
            self.engine_fatal = true;
        }
    }

    fn on_log_message(&mut self, prefix: &str, text: &str) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        if active.awaiting_start_file {
            return;
        }
        // HTTP 状态码只出现在日志里；只留状态码，不碰后面的 URL。
        if let Some(reason) = crate::player::ipc::http_failure_from_text(text) {
            active.http_error = Some(reason);
        }
        // 起播前的错误日志才归因于这一次加载；就绪后的日志（字幕 /
        // 音频设备等）与「为什么打不开」无关。着色器编译失败例外：
        // 它只出现在 VO 日志里，起播后也要留证据。
        if !active.ready || text.contains("shader") || text.contains("glsl") {
            eprintln!("[mocchi] mpv {prefix}: {}", sanitize_log_line(text));
            if !active.ready {
                if let Some(hint) = hint_from_log(text) {
                    active.log_hint = Some(hint);
                }
            }
        }
    }

    fn on_end_file(&mut self, reason: u32, entry_id: i64) {
        let Some(active) = self.active.as_ref() else {
            return;
        };
        if active.awaiting_start_file || !entry_matches(active.entry_id, entry_id) {
            return;
        }
        if reason == libmpv2_sys::mpv_end_file_reason_MPV_END_FILE_REASON_EOF {
            self.finish_active(ActiveEnd::Eof, false);
            return;
        }
        if active.ready {
            self.finish_active(ActiveEnd::Premature, false);
            return;
        }
        if reason == libmpv2_sys::mpv_end_file_reason_MPV_END_FILE_REASON_ERROR {
            self.handle_load_failure(None, true);
        } else {
            self.finish_active(ActiveEnd::Premature, false);
        }
    }

    fn on_wait_error(&mut self, err: &WaitError) {
        let Some(active) = self.active.as_ref() else {
            return;
        };
        if active.awaiting_start_file {
            return;
        }
        if active.ready {
            self.finish_active(ActiveEnd::Premature, false);
            return;
        }
        // libmpv2 的 wait_event 会把 `END_FILE(reason=error)` 的非零
        // error 直接转成 Err（见该 crate 的实现），所以真正的「打不开
        // 链接」通常落在这一支，而不是上面的 EndFile 分支。
        self.handle_load_failure(Some(err), false);
    }

    fn handle_load_failure(&mut self, err: Option<&WaitError>, endfile_error: bool) {
        let Some(active) = self.active.as_ref() else {
            return;
        };
        if active.ready {
            self.finish_active(ActiveEnd::Premature, false);
            return;
        }
        let retryable = err.map(|err| err.retryable).unwrap_or(endfile_error);
        if retryable {
            let attempts = active.load_attempts;
            if attempts < crate::player::ipc::LOAD_RETRIES {
                let delay = crate::player::ipc::retry_delay(attempts);
                let attempt = attempts + 1;
                {
                    let active = self.active.as_mut().expect("checked above");
                    active.load_attempts = attempt;
                    active.http_error = None;
                    active.log_hint = None;
                }
                if let Some(err) = err {
                    eprintln!(
                        "[mocchi] 内嵌播放加载失败（{}，第 {attempt} 次），{delay:?} 后用同一链接重试",
                        err.description
                    );
                } else {
                    eprintln!(
                        "[mocchi] 内嵌播放加载失败（第 {attempt} 次），{delay:?} 后用同一链接重试"
                    );
                }
                let cancel = Arc::clone(
                    self.active
                        .as_ref()
                        .expect("checked above")
                        .session
                        .cancel(),
                );
                if !crate::session::download::sleep_cancellable(&cancel, delay) {
                    self.finish_active(ActiveEnd::Cancelled, true);
                    return;
                }
                let Some(active) = self.active.as_mut() else {
                    return;
                };
                active.awaiting_start_file = true;
                let url = active.url.clone();
                self.shared.set_accept_frames(false);
                self.shared.clear_frame();
                let result = self
                    .mpv
                    .as_ref()
                    .expect("active implies mpv")
                    .command("loadfile", &[url.as_str(), "replace"]);
                if let Err(err) = result {
                    let reason = format!("无法重新加载：{}", describe_error(&err));
                    self.finish_active(ActiveEnd::Failed(reason), false);
                    self.engine_fatal = true;
                } else {
                    let entry_id = self
                        .mpv
                        .as_ref()
                        .expect("active implies mpv")
                        .get_property::<i64>("playlist/0/id")
                        .ok();
                    if let Some(active) = self.active.as_mut() {
                        active.entry_id = entry_id;
                    }
                }
                return;
            }
        }
        let (reason, fatal) = {
            let active = self.active.as_ref().expect("checked above");
            match err {
                Some(err) => {
                    let reason = failure_reason_text(
                        err.description.clone(),
                        active.http_error.clone(),
                        active.log_hint.clone(),
                    );
                    (reason, !err.retryable)
                }
                None => {
                    let reason = match &active.http_error {
                        Some(detail) => format!("链接加载失败（HTTP {detail}）"),
                        None => "链接加载失败".to_owned(),
                    };
                    (reason, false)
                }
            }
        };
        if let Some(err) = err {
            // 界面上给人话，stderr 保留原始错误码，方便对照 mpv 文档排查。
            eprintln!("[mocchi] 内嵌播放失败原因：{reason}（mpv: {}）", err.debug);
        }
        self.finish_active(ActiveEnd::Failed(reason), false);
        if fatal {
            self.engine_fatal = true;
        }
    }

    fn emit_progress(&mut self) {
        if let Some(active) = self.active.as_mut() {
            if let Some(progress) = active.tracker.maybe_emit(Instant::now()) {
                (active.notify)(StartEvent::Progress { progress });
            }
        }
    }

    fn finish_active(&mut self, end: ActiveEnd, unload: bool) {
        let Some(mut active) = self.active.take() else {
            return;
        };
        if let Some(progress) = active.tracker.maybe_emit(Instant::now()) {
            (active.notify)(StartEvent::Progress { progress });
        }
        match end {
            ActiveEnd::Failed(reason) => {
                (active.notify)(StartEvent::Failed(failure_message(&active.title, &reason)))
            }
            _ if active.ready => {
                let end_reason = match end {
                    ActiveEnd::Eof => crate::player::EndReason::Eof,
                    ActiveEnd::Cancelled => crate::player::EndReason::Stopped,
                    ActiveEnd::Shutdown if active.session.cancel().is_cancelled() => {
                        crate::player::EndReason::Stopped
                    }
                    _ => crate::player::EndReason::Unknown,
                };
                (active.notify)(StartEvent::Stopped {
                    progress: active.tracker.final_progress(),
                    end: end_reason,
                });
            }
            ActiveEnd::Cancelled => (active.notify)(StartEvent::Cancelled),
            _ => (active.notify)(StartEvent::Failed(failure_message(
                &active.title,
                "播放提前结束",
            ))),
        }
        self.inhibitor.set_active(false);
        self.shared.set_accept_frames(false);
        self.shared.clear_frame();
        clear_current(&active.session);
        if unload {
            if let Some(mpv) = self.mpv.as_ref() {
                if let Err(err) = mpv.command("stop", &[]) {
                    eprintln!("[mocchi] 内嵌播放器停止当前文件失败：{err}");
                }
            }
        }
        drop(active);
    }
}

pub(super) fn run_engine(
    shared: Arc<Shared>,
    guard: WaylandSocketGuard,
    profile: EngineProfile,
    rx: Receiver<EngineMessage>,
    proxy_handle: std::thread::JoinHandle<()>,
) {
    ensure_c_locale();
    let mut state = EngineState::new(shared, guard, profile);
    loop {
        loop {
            match rx.try_recv() {
                Ok(message) => {
                    state.handle_message(message);
                    if state.shutdown || state.engine_fatal {
                        break;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    state.shutdown = true;
                    break;
                }
            }
        }
        if state.shutdown || state.engine_fatal {
            break;
        }
        state.poll_runtime();
        if state.shutdown || state.engine_fatal {
            break;
        }
        if state.mpv.is_some() {
            let event = {
                let mpv = state.mpv.as_ref().expect("checked above");
                wait_owned_event(mpv, EVENT_TIMEOUT)
            };
            state.handle_mpv_event(event);
        } else {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(message) => state.handle_message(message),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    state.shutdown = true;
                    break;
                }
            }
        }
        state.emit_progress();
    }

    if let Some(active) = state.active.as_ref() {
        let end = if active.session.cancel().is_cancelled() {
            ActiveEnd::Cancelled
        } else {
            ActiveEnd::Shutdown
        };
        state.finish_active(end, false);
    }
    state.inhibitor.set_active(false);
    state.shared.set_accept_frames(false);
    state.shared.clear_frame();
    state.guard.take();
    if let Some(mpv) = state.mpv.take() {
        terminate(mpv);
    }
    state.shared.proxy_stop.store(true, Ordering::Release);
    let _ = proxy_handle.join();
    super::release_session_memory();
}

/// 失败提示条文案：原因在前，文件名在后。
///
/// 提示条单行显示、右侧截断；文件名往往很长，放后面才不会把真正的原因挤掉。
fn failure_message(title: &str, reason: &str) -> String {
    format!("内嵌播放器播放失败：{reason}（「{title}」）")
}

/// 一次失败的原因：HTTP 状态最具体，其次是 mpv 的日志，最后按错误码兜底。
#[cfg(test)]
fn failure_reason(err: &Error, http: Option<String>, hint: Option<String>) -> String {
    failure_reason_text(describe_error(err), http, hint)
}

fn failure_reason_text(description: String, http: Option<String>, hint: Option<String>) -> String {
    if let Some(status) = http {
        return format!("链接加载失败（HTTP {status}）");
    }
    hint.unwrap_or(description)
}

/// 把 libmpv 的错误码翻译成用户能看懂的原因。
///
/// 直接显示 `Error::Display` 只会得到 `Raw(-16)` 这样的调试信息。
fn describe_error(err: &Error) -> String {
    match err {
        Error::Raw(code) => match *code {
            mpv_error::LoadingFailed => {
                "链接加载失败（打不开链接，或服务器拒绝了请求）".to_string()
            }
            mpv_error::AoInitFailed => "音频输出初始化失败（检查系统音频设备）".to_string(),
            mpv_error::VoInitFailed => "视频输出初始化失败（检查显卡驱动或渲染后端）".to_string(),
            mpv_error::NothingToPlay => {
                "没有可播放的音视频流（文件为空、已损坏，或链接返回的不是视频）".to_string()
            }
            mpv_error::UnknownFormat => {
                "无法识别文件格式（链接可能已过期，或文件已损坏）".to_string()
            }
            mpv_error::Unsupported => "当前环境不支持所需的播放功能".to_string(),
            mpv_error::NotImplemented => "当前播放器不支持这项功能".to_string(),
            other => format!(
                "播放器错误（{}，代码 {other}）",
                libmpv2_sys::mpv_error_str(*code)
            ),
        },
        Error::VersionMismatch { linked, loaded } => {
            format!("libmpv 版本不匹配（链接 {linked}，加载 {loaded}）")
        }
        Error::InvalidUtf8 => "播放器返回了无效文本".to_string(),
        Error::Null => "播放器返回了空结果".to_string(),
    }
}

/// 只有「可能只是 CDN 暂时没准备好」的加载错误才值得用同一链接重试。
fn is_retryable_load_error(err: &Error) -> bool {
    matches!(
        err,
        Error::Raw(code)
            if matches!(
                *code,
                mpv_error::LoadingFailed | mpv_error::NothingToPlay | mpv_error::UnknownFormat
            )
    )
}

/// 从 mpv 的错误日志里认出常见原因。
///
/// 只映射已知模式，不把原始日志直接塞进界面：日志里可能带签名直链。
/// 未识别的日志仍然用 [`sanitize_log_line`] 打到 stderr，方便排查。
fn hint_from_log(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    // Flatpak 运行时自带的 ffmpeg 是精简版，h264 / hevc / eac3 等编码需要
    // codecs-extra 扩展；这条日志就是最直接的证据。
    if lower.contains("failed to initialize a decoder for codec")
        || lower.contains("failed to open codec")
        || lower.contains("decoder not found")
    {
        return Some("缺少可用的音视频解码器（Flatpak 版请安装 codecs-extra 扩展）".to_string());
    }
    let hint = if lower.contains("failed to recognize file format")
        || lower.contains("unrecognized file format")
        || lower.contains("could not detect file format")
    {
        "无法识别文件格式（链接可能已过期，或服务器返回的不是视频内容）"
    } else if lower.contains("invalid data found when processing input") {
        "文件内容无效或已损坏"
    } else if lower.contains("moov atom not found") || lower.contains("failed to read header") {
        "文件不完整或已损坏"
    } else if lower.contains("could not find codec parameters") {
        "找不到可用的音视频编码信息（文件可能不完整）"
    } else if lower.contains("no audio or video streams") {
        "文件里没有音视频流"
    } else if lower.contains("could not open codec") || lower.contains("unsupported codec") {
        "缺少可用的解码器（当前播放器不支持这个视频编码）"
    } else if lower.contains("protocol not found") {
        "播放器不支持这个链接的协议"
    } else {
        return None;
    };
    Some(hint.to_string())
}

/// 日志脱敏：带协议的地址只留主机名，去掉控制字符并截断。
fn sanitize_log_line(text: &str) -> String {
    let mut out = String::new();
    for token in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        if token.contains("://") {
            out.push_str(&crate::player::mask_url(token));
        } else {
            out.extend(token.chars().filter(|ch| !ch.is_control()));
        }
        if out.chars().count() >= 200 {
            break;
        }
    }
    out.chars().take(200).collect()
}

/// 按合成器首选色彩（已归一化）决定 mpv 的 output target。
///
/// SDR / HDR 都用同一个 target；HDR 源由 mpv tone-map 到它。返回创建时
/// 实际采用的 target，播放中换屏后由 [`Control::SetColorTarget`] 更新。
fn create_engine_mpv(
    profile: &EngineProfile,
    user_conf: Option<&conf::Parsed>,
) -> Result<(Mpv, Option<color::ColorTarget>, MpvDefaults), libmpv2::Error> {
    let hwdec = std::env::var("MOCHI_HWDEC").unwrap_or_else(|_| "auto-safe".to_owned());
    // 合成器首选色彩；播放窗口出现在另一个 output 后由 C++ presenter 更新。
    let preferred = color::preferred_target();
    let mpv = Mpv::with_initializer(|init| {
        // 先应用用户配置，再写内嵌固定项：固定的 vo / gpu / 输入配置永远赢。
        if let Some(parsed) = user_conf {
            for (name, value) in &parsed.options {
                // 单条写错（未知选项 / 非法值）只跳过，不阻断播放。
                if let Err(err) = init.set_option(name.as_str(), value.as_str()) {
                    eprintln!("[mocchi] embed-mpv.conf 忽略选项「{name}」：{err}");
                }
            }
        }
        let (gpu_context, gpu_api) = (profile.gpu_context, profile.gpu_api);
        for (name, value) in [
            ("vo", "gpu-next"),
            ("gpu-context", gpu_context),
            ("gpu-api", gpu_api),
            // mpv 的 surface 是代理造的，image description 由 Mocchi 设到真
            // surface 上。让 mpv 自己发 colorspace hint 时，Vulkan/Wayland
            // 没有 color surface 会把 target 改回 sRGB，导致 target-* 被忽略、
            // 画面用 sRGB 编码却贴着 PQ 描述（非常暗）。禁用 hint，让
            // target-* 真正决定渲染目标。
            ("target-colorspace-hint", "no"),
            ("hwdec", hwdec.as_str()),
            // 测试自检时把 mpv 日志打到 stderr，方便排查链路；正式构建保持静默。
            ("terminal", if cfg!(test) { "yes" } else { "no" }),
            // 错误级日志仍要生成：HTTP 403 这类状态码只出现在日志里。
            ("msg-level", if cfg!(test) { "all=v" } else { "all=error" }),
            // 剪贴板只走 VO：默认的 wayland 后端会抢在 VO 之前用掉 WAYLAND_SOCKET。
            ("clipboard-backends", "vo"),
            // 保留 mpv 默认键位；Mocchi 自己的 embed-input.conf 叠加在上面。
            // 不读用户 input.conf / 脚本。
            ("input-default-bindings", "yes"),
            // 键盘事件不由 mpv 自己的 VO 接收。
            ("input-vo-keyboard", "no"),
            ("osd-level", "0"),
            ("config", "no"),
            ("idle", "yes"),
            ("force-window", "yes"),
            // 屏幕抑制由 Mocchi 自己持有：内嵌 mpv 的 surface 不交给合成器，
            // 它的 idle-inhibit 建立不起来（见 player/screensaver.rs）。
            ("stop-screensaver", "no"),
            ("audio-display", "no"),
            ("sub-auto", "no"),
            // 播放窗口由 Mocchi 决定尺寸：mpv 必须按 configure 的整窗出帧，
            // 由它在 buffer 内部留黑边；否则 mpv 会为保持视频比例自行改变
            // 窗口尺寸（如 640x360 被改成 640x1138），C++ 再按整窗拉伸 viewport
            // 就会把画面压扁 / 拉长。
            ("keepaspect-window", "no"),
            // 播完停在最后一帧，不卸载文件：播放页据此显示「播放结束 / 重播」，
            // 而不是把原生 surface 拆掉、露出透明窗口。
            ("keep-open", "yes"),
        ] {
            if let Err(err) = init.set_option(name, value) {
                eprintln!("[mocchi] 内嵌播放器固定选项「{name}={value}」设置失败：{err}");
                return Err(err);
            }
        }
        // osc / ytdl 由 mpv 内置 Lua 脚本提供，load-scripts 也只在启用 Lua 时
        // 存在；Flatpak 的 libmpv 关闭 Lua 后这些选项都不存在，此时也没有
        // 脚本会加载，忽略 OPTION_NOT_FOUND 即可。
        for (name, value) in [("osc", "no"), ("load-scripts", "no"), ("ytdl", "no")] {
            match init.set_option(name, value) {
                Ok(()) | Err(Error::Raw(mpv_error::OptionNotFound)) => {}
                Err(err) => {
                    eprintln!("[mocchi] 内嵌播放器固定选项「{name}={value}」设置失败：{err}");
                    return Err(err);
                }
            }
        }
        // 直链回退也要扛弱网：mpv 默认不重连，网络稍微一抖就断流。
        // 用户 embed-mpv.conf 显式写过同名项时尊重用户配置。
        for (name, value) in [
            ("network-timeout", "60"),
            (
                "stream-lavf-o",
                "reconnect=1,reconnect_streamed=1,reconnect_delay_max=5",
            ),
        ] {
            if user_conf.is_some_and(|parsed| {
                parsed
                    .options
                    .iter()
                    .any(|(key, _)| key.eq_ignore_ascii_case(name))
            }) {
                continue;
            }
            if let Err(err) = init.set_option(name, value) {
                eprintln!("[mocchi] 内嵌播放器弱网选项「{name}」设置失败：{err}");
            }
        }
        // 一次性设好归一化后的输出 target；HDR 源也会被 mpv tone-map 到
        // 这个 target，和外部 mpv 的 target-colorspace-hint 行为一致。
        if let Some(target) = preferred {
            if let Some(primaries) = color::primaries_name(target.primaries) {
                init.set_option("target-prim", primaries)?;
            }
            if let Some(transfer) = color::transfer_name(target.transfer) {
                init.set_option("target-trc", transfer)?;
            }
            if target.max_luminance > 0 {
                init.set_option("target-peak", target.max_luminance.to_string().as_str())?;
            }
        }
        // 键位文件交给 mpv 解析；文件不存在时不设置，免得每次开播都报读文件失败。
        if let Some(input_conf) = &profile.input_conf {
            if input_conf.is_file() {
                let path = input_conf.to_string_lossy();
                init.set_option("input-conf", path.as_ref())?;
            }
        }
        Ok(())
    })?;
    if let Some(parsed) = user_conf {
        eprintln!(
            "[mocchi] embed-mpv.conf 已读取 {} 项（忽略内嵌必需项 {} 项）",
            parsed.options.len(),
            parsed.ignored
        );
        for warning in &parsed.warnings {
            eprintln!("[mocchi] embed-mpv.conf：{warning}");
        }
    }
    // 自动重试与错误提示都要读 HTTP 状态码；请求错误级日志。
    // SAFETY: ctx 来自刚创建好的 libmpv2 句柄，字符串静态且以 NUL 结尾。
    unsafe {
        libmpv2_sys::mpv_request_log_messages(mpv.ctx.as_ptr(), c"error".as_ptr());
    }
    for (index, (name, format)) in [
        ("time-pos", Format::Double),
        ("duration", Format::Double),
        ("pause", Format::Flag),
        ("volume", Format::Double),
        ("mute", Format::Flag),
        ("speed", Format::Double),
        ("vo-configured", Format::Flag),
        // 缓冲提示：等缓存 / 跳转中 / 起播前核心空闲（与手动暂停区分）。
        ("paused-for-cache", Format::Flag),
        ("seeking", Format::Flag),
        ("core-idle", Format::Flag),
        ("eof-reached", Format::Flag),
        ("video-bitrate", Format::Double),
    ]
    .into_iter()
    .enumerate()
    {
        mpv.observe_property(name, format, index as u64 + 1)?;
    }
    let defaults = read_mpv_defaults(&mpv, user_conf);
    Ok((mpv, preferred, defaults))
}

fn user_conf_value(user_conf: Option<&conf::Parsed>, name: &str) -> Option<String> {
    user_conf.and_then(|parsed| {
        parsed
            .options
            .iter()
            .rev()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.clone())
    })
}

fn base_shader_options(user_conf: Option<&conf::Parsed>) -> Vec<(String, String)> {
    user_conf
        .map(|parsed| {
            parsed
                .options
                .iter()
                .filter(|(key, _)| {
                    key.eq_ignore_ascii_case("glsl-shaders")
                        || key.eq_ignore_ascii_case("glsl-shader")
                        || key.eq_ignore_ascii_case("glsl-shaders-append")
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

fn read_mpv_defaults(mpv: &Mpv, user_conf: Option<&conf::Parsed>) -> MpvDefaults {
    let user_options: Vec<String> = user_conf
        .map(|parsed| parsed.options.iter().map(|(key, _)| key.clone()).collect())
        .unwrap_or_default();
    let user_agent = user_conf_value(user_conf, "user-agent")
        .or_else(|| mpv.get_property::<String>("user-agent").ok())
        .unwrap_or_else(|| "libmpv".to_owned());
    let referrer = user_conf_value(user_conf, "referrer")
        .or_else(|| mpv.get_property::<String>("referrer").ok())
        .unwrap_or_default();
    let http_header_fields = user_conf_value(user_conf, "http-header-fields").unwrap_or_default();
    let cache_pause_wait = user_conf_value(user_conf, "cache-pause-wait")
        .and_then(|value| value.parse::<f64>().ok())
        .or_else(|| mpv.get_property::<f64>("cache-pause-wait").ok())
        .or(Some(1.0));
    let user_defined_demuxer_max = user_options
        .iter()
        .any(|name| name.eq_ignore_ascii_case("demuxer-max-bytes"));
    let user_defined_demuxer_back = user_options
        .iter()
        .any(|name| name.eq_ignore_ascii_case("demuxer-max-back-bytes"));
    let demuxer_max_bytes = mpv
        .get_property::<i64>("demuxer-max-bytes")
        .ok()
        .or_else(|| (!user_defined_demuxer_max).then_some(150 * 1024 * 1024));
    let demuxer_max_back_bytes = mpv
        .get_property::<i64>("demuxer-max-back-bytes")
        .ok()
        .or_else(|| (!user_defined_demuxer_back).then_some(50 * 1024 * 1024));
    let alang = user_conf_value(user_conf, "alang")
        .or_else(|| mpv.get_property::<String>("alang").ok())
        .unwrap_or_default();
    let slang = user_conf_value(user_conf, "slang")
        .or_else(|| mpv.get_property::<String>("slang").ok())
        .unwrap_or_default();
    MpvDefaults {
        user_agent,
        referrer,
        http_header_fields,
        cache_pause_wait,
        demuxer_max_bytes,
        demuxer_max_back_bytes,
        alang,
        slang,
        base_shaders: base_shader_options(user_conf),
        user_options,
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_session_settings(
    mpv: &Mpv,
    settings: &SessionSettings,
    title: &str,
    url: &str,
    anime4k_tier: Anime4kMode,
    resume_seconds: Option<u64>,
    defaults: &MpvDefaults,
    shader_state: &mut Option<Anime4kMode>,
) -> Option<u64> {
    let set = |name: &str, result: Result<(), Error>| {
        if let Err(err) = result {
            eprintln!("[mocchi] 内嵌播放器设置 {name} 失败：{err}");
        }
    };
    set(
        "force-media-title",
        mpv.set_property("force-media-title", title),
    );
    // 音量 / 静音 / 倍速 / 暂停状态逐集重新套用，不能继承上一集。
    set(
        "volume",
        mpv.set_property("volume", i64::from(settings.volume)),
    );
    set("mute", mpv.set_property("mute", settings.muted));
    set("speed", mpv.set_property("speed", settings.speed));
    set("pause", mpv.set_property("pause", false));
    apply_subtitle_style(mpv, &settings.subtitles);

    let alang = if settings.audio_lang.is_empty() {
        defaults.alang.as_str()
    } else {
        settings.audio_lang.as_str()
    };
    let slang = if settings.sub_lang.is_empty() {
        defaults.slang.as_str()
    } else {
        settings.sub_lang.as_str()
    };
    set("alang", mpv.set_property("alang", alang));
    set("slang", mpv.set_property("slang", slang));

    let mut user_agent = defaults.user_agent.clone();
    let mut referrer = defaults.referrer.clone();
    let mut header_fields = defaults.http_header_fields.clone();
    for (name, value) in http_header_options(&settings.http_headers) {
        match name {
            "user-agent" => user_agent = value,
            "referrer" => referrer = value,
            "http-header-fields" => header_fields = value,
            _ => {}
        }
    }
    set(
        "user-agent",
        mpv.set_property("user-agent", user_agent.as_str()),
    );
    set("referrer", mpv.set_property("referrer", referrer.as_str()));
    set(
        "http-header-fields",
        mpv.set_property("http-header-fields", header_fields.as_str()),
    );

    if let Some(wait) = settings.cache_pause_wait.or(defaults.cache_pause_wait) {
        set(
            "cache-pause-wait",
            mpv.set_property("cache-pause-wait", wait),
        );
    }
    let (forward, back) = resolve_demuxer_limits(
        url,
        settings.demuxer_max_bytes,
        settings.demuxer_max_back_bytes,
        |name| defaults.user_defined(name),
    );
    let forward = forward.or_else(|| defaults.demuxer_max_bytes.map(|value| value.max(0) as u64));
    let back = back.or_else(|| {
        defaults
            .demuxer_max_back_bytes
            .map(|value| value.max(0) as u64)
    });
    for (name, bytes) in [
        ("demuxer-max-bytes", forward),
        ("demuxer-max-back-bytes", back),
    ] {
        if let Some(bytes) = bytes {
            set(
                name,
                mpv.set_property(name, bytes.min(i64::MAX as u64) as i64),
            );
        }
    }

    apply_anime4k(mpv, anime4k_tier, &defaults.base_shaders, shader_state);

    // 续播在加载阶段定位；不续播时必须清掉上一集留下的 start。
    if let Some(seconds) = resume_seconds {
        match mpv.set_property("start", seconds.to_string().as_str()) {
            Ok(()) => None,
            Err(err) => {
                eprintln!("[mocchi] 设置续播起点失败，改用加载后 seek：{err}");
                Some(seconds)
            }
        }
    } else {
        if let Err(err) = mpv.set_property("start", "none") {
            eprintln!("[mocchi] 清除续播起点失败：{err}");
            if let Err(err) = mpv.set_property("start", "0") {
                eprintln!("[mocchi] 重置续播起点失败：{err}");
            }
        }
        None
    }
}

fn resolve_demuxer_limits(
    url: &str,
    forward: Option<u64>,
    back: Option<u64>,
    user_defined: impl Fn(&str) -> bool,
) -> (Option<u64>, Option<u64>) {
    let scheme = url.split_once("://").map_or("", |(scheme, _)| scheme);
    let network_stream =
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
    let forward = forward.or_else(|| {
        (network_stream && !user_defined("demuxer-max-bytes")).then_some(STREAM_DEMUXER_MAX_BYTES)
    });
    let back = back.or_else(|| {
        (network_stream && !user_defined("demuxer-max-back-bytes"))
            .then_some(STREAM_DEMUXER_MAX_BACK_BYTES)
    });
    (forward, back)
}

fn set_video_bitrate(mpv: &Mpv, session: &Session) {
    if let Ok(value) = mpv.get_property::<f64>("video-bitrate") {
        session.set_video_bitrate_bps(value);
        return;
    }
    if let Ok(value) = mpv.get_property::<i64>("video-bitrate") {
        session.set_video_bitrate_bps(value as f64);
        return;
    }
    let count: i64 = mpv.get_property("track-list/count").unwrap_or(0);
    for index in 0..count.max(0) {
        let is_video = mpv
            .get_property::<String>(&format!("track-list/{index}/type"))
            .is_ok_and(|kind| kind == "video");
        let is_selected = mpv
            .get_property::<bool>(&format!("track-list/{index}/selected"))
            .unwrap_or(false);
        if !is_video || !is_selected {
            continue;
        }
        let property = format!("track-list/{index}/demux-bitrate");
        if let Ok(value) = mpv.get_property::<f64>(&property) {
            session.set_video_bitrate_bps(value);
            return;
        }
        if let Ok(value) = mpv.get_property::<i64>(&property) {
            session.set_video_bitrate_bps(value as f64);
            return;
        }
    }
}

/// 把流媒体解析出的请求头映射成 mpv 选项；丢弃空名、控制字符和非法字段，
/// 避免不可信插件配置把 mpv 的参数解析弄坏。
fn http_header_options(headers: &[(String, String)]) -> Vec<(&'static str, String)> {
    let mut user_agent = None;
    let mut referrer = None;
    let mut extra = Vec::new();
    for (name, value) in headers {
        let name = name.trim();
        let valid_name = !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte > 0x20 && byte != b':' && byte < 0x7f);
        let value = value.trim();
        let valid_value = !value.is_empty() && !value.chars().any(char::is_control);
        if !valid_name || !valid_value {
            continue;
        }
        if name.eq_ignore_ascii_case("user-agent") {
            user_agent = Some(value.to_owned());
        } else if name.eq_ignore_ascii_case("referer") {
            referrer = Some(value.to_owned());
        } else if !value.contains(',') {
            extra.push(format!("{name}: {value}"));
        }
    }
    let mut options = Vec::new();
    if let Some(user_agent) = user_agent {
        options.push(("user-agent", user_agent));
    }
    if let Some(referrer) = referrer {
        options.push(("referrer", referrer));
    }
    if !extra.is_empty() {
        options.push(("http-header-fields", extra.join(",")));
    }
    options
}

/// 播放中切换 Anime4K：mpv 会重建滤镜链，不需要重新加载文件。
///
/// `shader_state` 记录当前 `glsl-shaders` 是 mpv 初始（含用户配置）状态，
/// 还是被内置档位覆盖；从内置档位回到 Off 时恢复 `embed-mpv.conf` 里的
/// `glsl-shaders` / `glsl-shader`，而不是简单清空。
fn apply_anime4k(
    mpv: &Mpv,
    mode: Anime4kMode,
    base_shaders: &[(String, String)],
    shader_state: &mut Option<Anime4kMode>,
) {
    match anime4k::option_value(mode) {
        Ok(Some(value)) => {
            if *shader_state == Some(mode) {
                return;
            }
            let result = mpv.command("change-list", &["glsl-shaders", "set", &value]);
            if let Err(err) = result {
                eprintln!("[mocchi] 内置 Anime4K 设置失败：{err}");
            } else {
                eprintln!("[mocchi] 内置 {} 已启用", mode.label());
                *shader_state = Some(mode);
            }
        }
        Ok(None) => {
            if shader_state.is_none() {
                return;
            }
            let result = mpv.command("change-list", &["glsl-shaders", "clr", ""]);
            if let Err(err) = result {
                eprintln!("[mocchi] 关闭 Anime4K 失败：{err}");
                return;
            }
            for (name, value) in base_shaders {
                let operation = if name.eq_ignore_ascii_case("glsl-shaders") {
                    "set"
                } else {
                    "append"
                };
                if let Err(err) = mpv.command("change-list", &["glsl-shaders", operation, value]) {
                    eprintln!("[mocchi] 恢复用户 glsl-shaders 失败：{err}");
                    break;
                }
            }
            *shader_state = None;
        }
        Err(err) => eprintln!("[mocchi] 内置 Anime4K 不可用：{err}"),
    }
}

/// 把首选 target 写进 mpv；单项失败只记日志，不中断播放。
fn apply_color_target(mpv: &Mpv, target: color::ColorTarget) {
    let set = |name: &str, result: Result<(), libmpv2::Error>| {
        if let Err(err) = result {
            eprintln!("[mocchi] 内嵌播放器设置 {name} 失败：{err}");
        }
    };
    if let Some(primaries) = color::primaries_name(target.primaries) {
        set("target-prim", mpv.set_property("target-prim", primaries));
    }
    if let Some(transfer) = color::transfer_name(target.transfer) {
        set("target-trc", mpv.set_property("target-trc", transfer));
    }
    if target.max_luminance > 0 {
        set(
            "target-peak",
            mpv.set_property("target-peak", i64::from(target.max_luminance)),
        );
    }
    eprintln!(
        "[mocchi] 内嵌播放器色彩 target 更新：primaries={} transfer={} peak={}",
        color::primaries_name(target.primaries).unwrap_or("unknown"),
        color::transfer_name(target.transfer).unwrap_or("unknown"),
        target.max_luminance
    );
}

/// 内嵌渲染后端（`gpu-context` + `gpu-api`）。
///
/// 默认跟随设置（Vulkan）；`KICHI_EMBED_GPU` 可强制覆盖，方便对比与排查。
pub(super) fn backend_for(use_vulkan: bool) -> (&'static str, &'static str) {
    let override_value = std::env::var("MOCHI_EMBED_GPU")
        .ok()
        .or_else(|| std::env::var("KICHI_EMBED_GPU").ok());
    parse_gpu_backend(override_value.as_deref(), use_vulkan)
}

pub(super) fn log_backend(backend: (&'static str, &'static str)) {
    let override_value = std::env::var("MOCHI_EMBED_GPU")
        .ok()
        .or_else(|| std::env::var("KICHI_EMBED_GPU").ok());
    if let Some(value) = override_value {
        if !value.eq_ignore_ascii_case("vulkan") && !value.eq_ignore_ascii_case("opengl") {
            eprintln!(
                "[mocchi] 无法识别 KICHI_EMBED_GPU={value}，按设置使用 {}",
                backend.1
            );
        }
    }
    eprintln!("[mocchi] 内嵌播放渲染后端：{}", backend.1);
}

/// 自动选档所需的当前输出尺寸：视口逻辑尺寸 × devicePixelRatio。
///
/// 视口尚未到达时宽高为 0，由 [`anime4k::resolve`] 按 1080p 默认处理，
/// 视口到达后 mpv 事件循环会再算一次。
fn anime4k_context(
    shared: &Shared,
    backend: anime4k::RenderBackend,
    software: bool,
) -> anime4k::AutoContext {
    let viewport = *shared
        .viewport
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let to_pixels = |logical: i32, scale: f64| -> u32 {
        let value = (f64::from(logical) * scale).round();
        if value.is_finite() {
            value.clamp(0.0, f64::from(u32::MAX)) as u32
        } else {
            0
        }
    };
    let (output_width, output_height) = viewport.map_or((0, 0), |viewport| {
        (
            to_pixels(viewport.width, viewport.scale),
            to_pixels(viewport.height, viewport.scale),
        )
    });
    anime4k::AutoContext {
        output_width,
        output_height,
        backend,
        software,
    }
}

fn parse_gpu_backend(
    override_value: Option<&str>,
    use_vulkan: bool,
) -> (&'static str, &'static str) {
    let vulkan = match override_value {
        Some(value) if value.eq_ignore_ascii_case("vulkan") => true,
        Some(value) if value.eq_ignore_ascii_case("opengl") => false,
        _ => use_vulkan,
    };
    if vulkan {
        ("waylandvk", "vulkan")
    } else {
        ("wayland", "opengl")
    }
}

/// 读一遍 mpv 的轨道列表（音轨 + 字幕轨 + 视频轨）。
///
/// libmpv 没有公开 node 取值接口，只能按 `track-list/N/<field>` 逐项查；
/// 轨道数很少（个位数），在加载 / 切轨 / 按键之后刷新一次足够。
fn track_snapshot(mpv: &Mpv) -> Vec<TrackInfo> {
    let count: i64 = mpv.get_property("track-list/count").unwrap_or(0);
    let mut tracks = Vec::new();
    for index in 0..count {
        let Ok(kind) = mpv.get_property::<String>(&format!("track-list/{index}/type")) else {
            continue;
        };
        let kind = match kind.as_str() {
            "audio" => TrackKind::Audio,
            "sub" => TrackKind::Subtitle,
            "video" => TrackKind::Video,
            _ => continue,
        };
        let Ok(id) = mpv.get_property::<i64>(&format!("track-list/{index}/id")) else {
            continue;
        };
        let title: String = mpv
            .get_property(&format!("track-list/{index}/title"))
            .unwrap_or_default();
        let lang: String = mpv
            .get_property(&format!("track-list/{index}/lang"))
            .unwrap_or_default();
        let codec: String = mpv
            .get_property(&format!("track-list/{index}/codec"))
            .unwrap_or_default();
        let resolution = (kind == TrackKind::Video)
            .then(|| {
                let width: i64 = mpv
                    .get_property(&format!("track-list/{index}/demux-w"))
                    .unwrap_or(0);
                let height: i64 = mpv
                    .get_property(&format!("track-list/{index}/demux-h"))
                    .unwrap_or(0);
                video_resolution(width, height)
            })
            .flatten();
        let selected: bool = mpv
            .get_property(&format!("track-list/{index}/selected"))
            .unwrap_or(false);
        let label = if !title.trim().is_empty() {
            title
        } else if kind == TrackKind::Video {
            resolution
                .clone()
                .or_else(|| (!codec.trim().is_empty()).then(|| codec.trim().to_owned()))
                .unwrap_or_else(|| format!("视频轨道 {}", index + 1))
        } else if !lang.trim().is_empty() {
            lang.clone()
        } else if !codec.trim().is_empty() {
            codec
        } else {
            let prefix = if kind == TrackKind::Audio {
                "音轨"
            } else {
                "字幕"
            };
            format!("{prefix} {}", index + 1)
        };
        tracks.push(TrackInfo {
            id,
            kind,
            label,
            resolution,
            lang,
            selected,
        });
    }
    tracks
}

/// 把视频轨宽高归成清晰的画质标签。
fn video_resolution(width: i64, height: i64) -> Option<String> {
    if width <= 0 || height <= 0 {
        return None;
    }
    Some(match height {
        2160.. => "2160p".to_owned(),
        1440.. => "1440p".to_owned(),
        1080.. => "1080p".to_owned(),
        720.. => "720p".to_owned(),
        480.. => "480p".to_owned(),
        _ => format!("{width}×{height}"),
    })
}

/// 读一遍章节（起点 + 标题）。和轨道一样按 `chapter-list/N/<field>` 逐项查；
/// 章节是容器元数据，文件加载完就不会变，读一次足够。
fn chapter_snapshot(mpv: &Mpv) -> Vec<ChapterInfo> {
    let count: i64 = mpv.get_property("chapter-list/count").unwrap_or(0);
    (0..count)
        .filter_map(|index| {
            let time = mpv
                .get_property::<f64>(&format!("chapter-list/{index}/time"))
                .ok()
                .and_then(valid_seconds)?;
            let title: String = mpv
                .get_property(&format!("chapter-list/{index}/title"))
                .unwrap_or_default();
            Some(ChapterInfo { time, title })
        })
        .collect()
}

/// 套用字幕样式；单个属性失败只记日志，其余继续。
fn apply_subtitle_style(mpv: &Mpv, style: &SubtitleStyle) {
    let set = |name: &str, result: Result<(), libmpv2::Error>| {
        if let Err(err) = result {
            eprintln!("[mocchi] 内嵌播放器设置字幕 {name} 失败：{err}");
        }
    };
    set(
        "sub-font-size",
        mpv.set_property("sub-font-size", style.font_size),
    );
    set("sub-pos", mpv.set_property("sub-pos", style.position));
    set(
        "sub-color",
        mpv.set_property("sub-color", style.color.clone()),
    );
    set(
        "sub-outline-size",
        mpv.set_property("sub-outline-size", style.outline_size),
    );
    set(
        "sub-outline-color",
        mpv.set_property("sub-outline-color", style.outline_color.clone()),
    );
}

/// 挂字幕；返回一句失败原因（成功 / 没有字幕时 `None`）。
///
/// 首选语言已在下载阶段排到最前；这里只在「当前没有选中任何字幕」时 `select`
/// 第一条。若内封字幕已经选中且语言命中首选，外挂字幕只挂不选，避免抢掉用户
/// 想要的内封字幕。
fn attach_subtitles(
    mpv: &Mpv,
    assets: &SubtitleAssets,
    _next_sub_id: &mut u64,
    preferred: &[String],
    selected: &mut bool,
) -> Option<String> {
    let mut select_next = !*selected && !selected_subtitle_matches(mpv, preferred);
    for track in assets.tracks() {
        let path = track.path.to_string_lossy();
        let flag = if select_next { "select" } else { "auto" };
        if let Err(err) = mpv.command("sub-add", &[&path, flag, &track.title]) {
            eprintln!("[mocchi] 字幕：sub-add 失败：{err}");
            return Some(format!("字幕未能加载：{err}"));
        }
        if select_next {
            select_next = false;
            *selected = true;
        }
    }
    if assets.is_empty() {
        None
    } else {
        eprintln!("[mocchi] 字幕：已挂载 {} 条", assets.tracks().len());
        None
    }
}

fn selected_subtitle_matches(mpv: &Mpv, preferred: &[String]) -> bool {
    if preferred.is_empty() {
        return false;
    }
    track_snapshot(mpv).into_iter().any(|track| {
        track.kind == TrackKind::Subtitle
            && track.selected
            && crate::player::subtitles::matches_language(&track.lang, preferred)
    })
}

fn valid_seconds(value: f64) -> Option<f64> {
    value
        .is_finite()
        .then_some(value)
        .filter(|value| *value >= 0.0)
}

fn ensure_c_locale() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // HACK(LC_NUMERIC)：libmpv 要求 LC_NUMERIC=C；进程范围只设一次。
        unsafe {
            libc::setlocale(libc::LC_NUMERIC, c"C".as_ptr());
        }
    });
}

fn terminate(mpv: Mpv) {
    // libmpv2 的 Drop 只调 mpv_destroy（不等待核心退出）；这里显式等它收尾。
    let ctx = mpv.ctx.as_ptr();
    unsafe { libmpv2_sys::mpv_terminate_destroy(ctx) };
    std::mem::forget(mpv);
}

/// 把 mpv `demuxer-cache-state` 的 seekable-ranges 里单个 double 字段读出。
unsafe fn node_double(entry: *const mpv_node, key: &str) -> Option<f64> {
    if entry.is_null() || unsafe { (*entry).format } != mpv_format_MPV_FORMAT_NODE_MAP {
        return None;
    }
    let list = unsafe { (*entry).u.list };
    if list.is_null() {
        return None;
    }
    for index in 0..unsafe { (*list).num } as usize {
        let key_ptr = unsafe { *(*list).keys.add(index) };
        if key_ptr.is_null() || unsafe { CStr::from_ptr(key_ptr).to_str() } != Ok(key) {
            continue;
        }
        let value = unsafe { (*list).values.add(index) };
        if unsafe { (*value).format } == mpv_format_MPV_FORMAT_DOUBLE {
            let seconds = unsafe { (*value).u.double_ };
            if seconds.is_finite() {
                return Some(seconds);
            }
        }
    }
    None
}

/// 从 mpv `demuxer-cache-state` 的 node 里提取可跳转缓冲区间（时间秒）。
///
/// mpv 官方把这些区间定义为网络进度条上"已下载"的区域，单位秒。用它们画
/// 缓冲条天然适配可变码率，且对 PikPak / BT / 直链一视同仁。
unsafe fn seekable_ranges(node: *const mpv_node) -> Vec<(f64, f64)> {
    let mut ranges = Vec::new();
    if node.is_null() || unsafe { (*node).format } != mpv_format_MPV_FORMAT_NODE_MAP {
        return ranges;
    }
    let top = unsafe { (*node).u.list };
    if top.is_null() {
        return ranges;
    }
    for index in 0..unsafe { (*top).num } as usize {
        let key_ptr = unsafe { *(*top).keys.add(index) };
        if key_ptr.is_null() || unsafe { CStr::from_ptr(key_ptr).to_str() } != Ok("seekable-ranges")
        {
            continue;
        }
        let value = unsafe { (*top).values.add(index) };
        if unsafe { (*value).format } != mpv_format_MPV_FORMAT_NODE_ARRAY {
            continue;
        }
        let ranges_list: *const mpv_node_list = unsafe { (*value).u.list };
        if ranges_list.is_null() {
            continue;
        }
        for item in 0..unsafe { (*ranges_list).num } as usize {
            let entry = unsafe { (*ranges_list).values.add(item) };
            let (Some(start), Some(end)) = (unsafe { node_double(entry, "start") }, unsafe {
                node_double(entry, "end")
            }) else {
                continue;
            };
            if end > start {
                ranges.push((start, end));
            }
        }
        break;
    }
    merge_ranges(ranges)
}

/// 排序并合并重叠 / 相邻区间，避免进度条上半透明矩形叠加导致颜色深浅不一。
/// mpv 的 seekable-ranges 顺序不定且可能重叠，这里统一整理成有序不重叠的段。
fn merge_ranges(mut ranges: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    ranges.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut merged: Vec<(f64, f64)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        if let Some(last) = merged.last_mut() {
            if start <= last.1 {
                last.1 = last.1.max(end);
                continue;
            }
        }
        merged.push((start, end));
    }
    merged
}

/// 读取当前 mpv 会话的可跳转缓冲区间（时间秒）；失败或旧版本 mpv 返回空。
fn read_cache_ranges(mpv: &Mpv) -> Vec<(f64, f64)> {
    let mut storage = MaybeUninit::<mpv_node>::zeroed();
    let status = unsafe {
        mpv_get_property(
            mpv.ctx.as_ptr(),
            c"demuxer-cache-state".as_ptr(),
            mpv_format_MPV_FORMAT_NODE,
            storage.as_mut_ptr() as *mut _,
        )
    };
    if status < 0 {
        return Vec::new();
    }
    let mut node = unsafe { storage.assume_init() };
    let ranges = unsafe { seekable_ranges(ptr::from_ref(&node)) };
    unsafe { mpv_free_node_contents(ptr::from_mut(&mut node)) };
    ranges
}

#[cfg(test)]
mod tests {
    use super::{
        describe_error, entry_matches, failure_message, failure_reason, hint_from_log,
        http_header_options, is_retryable_load_error, merge_ranges, parse_gpu_backend,
        resolve_demuxer_limits, sanitize_log_line, source_path_matches, video_resolution,
        STREAM_DEMUXER_MAX_BACK_BYTES, STREAM_DEMUXER_MAX_BYTES,
    };
    use libmpv2::{mpv_error, Error};

    #[test]
    fn stale_playlist_entries_do_not_match_new_load() {
        assert!(entry_matches(Some(7), 7));
        assert!(!entry_matches(Some(7), 6));
        assert!(entry_matches(Some(7), 0));
        assert!(entry_matches(None, 6));
    }

    #[test]
    fn loaded_path_matches_file_url_and_remote_url() {
        assert!(source_path_matches(
            "/tmp/Show Episode.mkv",
            "file:///tmp/Show%20Episode.mkv"
        ));
        assert!(!source_path_matches(
            "/tmp/other.mkv",
            "file:///tmp/Show%20Episode.mkv"
        ));
        assert!(source_path_matches(
            "http://127.0.0.1:9000/video?id=1",
            "http://127.0.0.1:9000/video?id=1"
        ));
        assert!(!source_path_matches(
            "http://127.0.0.1:9000/video?id=2",
            "http://127.0.0.1:9000/video?id=1"
        ));
    }

    #[test]
    fn video_resolution_labels_common_heights() {
        assert_eq!(video_resolution(1920, 1080).as_deref(), Some("1080p"));
        assert_eq!(video_resolution(1280, 720).as_deref(), Some("720p"));
        assert_eq!(video_resolution(3840, 2160).as_deref(), Some("2160p"));
        assert_eq!(video_resolution(1440, 900).as_deref(), Some("720p"));
        assert_eq!(video_resolution(640, 360).as_deref(), Some("640×360"));
        assert_eq!(video_resolution(0, 1080), None);
    }

    #[test]
    fn merge_ranges_sorts_and_coalesces_overlaps() {
        let ranges = vec![(90.0, 100.0), (0.0, 10.0), (5.0, 15.0), (20.0, 30.0)];
        assert_eq!(
            merge_ranges(ranges),
            vec![(0.0, 15.0), (20.0, 30.0), (90.0, 100.0)]
        );
    }

    #[test]
    fn http_streams_get_bounded_demuxer_cache_by_default() {
        assert_eq!(
            resolve_demuxer_limits("https://cdn.example/video.m3u8", None, None, |_| false),
            (
                Some(STREAM_DEMUXER_MAX_BYTES),
                Some(STREAM_DEMUXER_MAX_BACK_BYTES),
            )
        );
        assert_eq!(
            resolve_demuxer_limits("HTTP://127.0.0.1:1234/video", None, None, |_| false),
            (
                Some(STREAM_DEMUXER_MAX_BYTES),
                Some(STREAM_DEMUXER_MAX_BACK_BYTES),
            )
        );
        assert_eq!(
            resolve_demuxer_limits("file:///tmp/video.mkv", None, None, |_| false),
            (None, None)
        );
    }

    #[test]
    fn explicit_and_user_demuxer_limits_take_precedence() {
        assert_eq!(
            resolve_demuxer_limits("https://cdn.example/video.mkv", Some(64), Some(8), |_| {
                false
            }),
            (Some(64), Some(8))
        );
        assert_eq!(
            resolve_demuxer_limits("https://cdn.example/video.mkv", None, None, |name| {
                name == "demuxer-max-bytes"
            }),
            (None, Some(STREAM_DEMUXER_MAX_BACK_BYTES))
        );
    }

    #[test]
    fn gpu_backend_prefers_setting_and_env_override() {
        assert_eq!(parse_gpu_backend(None, true), ("waylandvk", "vulkan"));
        assert_eq!(parse_gpu_backend(None, false), ("wayland", "opengl"));
        assert_eq!(
            parse_gpu_backend(Some("opengl"), true),
            ("wayland", "opengl")
        );
        assert_eq!(
            parse_gpu_backend(Some("Vulkan"), false),
            ("waylandvk", "vulkan")
        );
        assert_eq!(
            parse_gpu_backend(Some("metal"), false),
            ("wayland", "opengl")
        );
    }

    #[test]
    fn raw_error_codes_become_readable_chinese() {
        // 防回归：界面不再显示 Raw(-16) 这种调试信息。
        let nothing = Error::Raw(mpv_error::NothingToPlay);
        let text = describe_error(&nothing);
        assert!(text.contains("音视频流"), "{text}");
        assert!(!text.contains("Raw"), "{text}");
        assert!(is_retryable_load_error(&nothing));

        assert!(!is_retryable_load_error(&Error::Raw(
            mpv_error::VoInitFailed
        )));
        assert!(describe_error(&Error::Raw(mpv_error::VoInitFailed)).contains("视频输出"));
        assert!(describe_error(&Error::Raw(mpv_error::AoInitFailed)).contains("音频输出"));
    }

    #[test]
    fn failure_message_puts_the_reason_before_the_title() {
        // 提示条会在右侧截断；原因放前面才看得到。
        let text = failure_message("很长的文件名.S02E04.1080p.mkv", "无法识别文件格式");
        assert!(
            text.starts_with("内嵌播放器播放失败：无法识别文件格式"),
            "{text}"
        );
        assert!(text.contains("很长的文件名"), "{text}");
    }

    #[test]
    fn http_status_wins_over_more_generic_hints() {
        let err = Error::Raw(mpv_error::LoadingFailed);
        let text = failure_reason(
            &err,
            Some("403 Forbidden".into()),
            Some("无法识别文件格式".into()),
        );
        assert_eq!(text, "链接加载失败（HTTP 403 Forbidden）");
    }

    #[test]
    fn stream_headers_map_to_mpv_options_and_reject_control_characters() {
        let options = http_header_options(&[
            ("User-Agent".to_owned(), "Test UA".to_owned()),
            ("Referer".to_owned(), "https://example.com/".to_owned()),
            ("Cookie".to_owned(), "a=1".to_owned()),
            ("X-Bad".to_owned(), "line\r\nbreak".to_owned()),
            ("Bad:Name".to_owned(), "value".to_owned()),
        ]);
        assert_eq!(
            options,
            vec![
                ("user-agent", "Test UA".to_owned()),
                ("referrer", "https://example.com/".to_owned()),
                ("http-header-fields", "Cookie: a=1".to_owned()),
            ]
        );
    }

    #[test]
    fn known_mpv_log_lines_become_hints() {
        assert!(hint_from_log("Failed to recognize file format.")
            .unwrap()
            .contains("无法识别文件格式"));
        assert!(
            hint_from_log("[ffmpeg] Could not open codec: Invalid argument")
                .unwrap()
                .contains("解码器")
        );
        // Flatpak 精简版 ffmpeg 的实际日志（真实复现过）。
        let flatpak =
            hint_from_log("vd: Failed to initialize a decoder for codec 'h264'.").unwrap();
        assert!(flatpak.contains("codecs-extra"), "{flatpak}");
        assert_eq!(hint_from_log("some unrelated error"), None);
    }

    #[test]
    fn log_sanitizer_keeps_host_but_drops_signed_url() {
        let line =
            "http: HTTP error 403 Forbidden from https://cdn.example.com/a.mkv?sign=SECRET&x=1";
        let clean = sanitize_log_line(line);
        assert!(clean.contains("cdn.example.com/…"), "{clean}");
        assert!(!clean.contains("SECRET"), "{clean}");
    }
}
