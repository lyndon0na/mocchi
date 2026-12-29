//! 进程内 libmpv：mpv 的画面直接进 Mocchi 窗口。
//!
//! 与 `player::session`（外部 mpv / VLC）并列，由 [`start`] 走同一套
//! [`StartEvent`] 回投；外部路径仍然保留，设置里可以切回去。
//!
//! mpv 的 Wayland 连接不指向真实合成器，而是指向 [`proxy`] 里的进程内代理；
//! 代理把 `wl_surface.commit` 上的 dmabuf / shm 帧交给我们，再由 C++ 侧的
//! `WaylandVideoSurface` 直接提交给合成器（不经过 Qt 纹理）。
//! `WAYLAND_SOCKET`（一次性 fd）只在
//! mpv 建连期间存在：客户端真的发出第一个请求后才恢复，避免 mpv 在慢网络上
//! 等太久转而连上真实合成器、弹出第二个播放器窗口。

pub(crate) mod anime4k;
mod color;
pub(crate) mod conf;
mod ffi;
mod mpv;
mod proxy;
#[cfg(test)]
mod tests;

use std::ffi::OsStr;
use std::hash::{Hash, Hasher};
use std::os::fd::IntoRawFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;

use super::{mask_url, PlaybackExtras, StartEvent};
use crate::session::download::Cancel;

pub use anime4k::Anime4kMode;
pub(crate) use proxy::Frame;

/// 单条内嵌播放会话。
pub(crate) struct Session {
    cancel: Arc<Cancel>,
    paused: AtomicBool,
    /// mpv 正在等缓存 / 正在跳转 / 核心空闲（起播前）。界面据此显示缓冲加载环。
    /// 手动暂停不算加载：`core-idle` 与 `pause` 同时为真时按暂停处理。
    paused_for_cache: AtomicBool,
    seeking: AtomicBool,
    core_idle: AtomicBool,
    /// mpv `eof-reached`：`keep-open` 下播完停在最后一帧，不卸载文件。
    eof_reached: AtomicBool,
    /// 当前音量 / 静音：界面和 mpv 原生键位都会改它。
    volume: AtomicI32,
    muted: AtomicBool,
    position: Mutex<Option<f64>>,
    duration: Mutex<Option<f64>>,
    /// 当前倍速（1.0 = 原速）；界面与 mpv 原生键位都会改它。
    speed: Mutex<f64>,
    /// 最近一次从 mpv 读到的轨道列表（切换 / 加载后刷新）。
    tracks: Mutex<Vec<TrackInfo>>,
    /// mpv 实测的视频码率（kbps）；只用于排序反馈，不参与播放逻辑。
    video_bitrate_kbps: Mutex<Option<f64>>,
    /// 章节起点（秒），加载时读一次；进度条据此画刻度。
    chapters: Mutex<Vec<ChapterInfo>>,
    /// 最近一次从 mpv demuxer 读到的可跳转缓冲区间（时间秒）。
    /// 由 mpv 事件线程写入，界面 tick 线程读取，故用 Mutex。
    cache_ranges: Mutex<Vec<(f64, f64)>>,
    /// Anime4K 当前实际生效档位与原因；自动档位降档时给界面展示。
    anime4k_status: Mutex<(Anime4kMode, String)>,
}

/// 跨单集复用、随内嵌 mpv 引擎一起销毁的共享状态。
pub(crate) struct Shared {
    pub(crate) proxy_stop: AtomicBool,
    pub(crate) viewport: Mutex<Option<Viewport>>,
    pub(crate) viewport_dirty: AtomicBool,
    /// 下一次 configure 先发一个 1px 差值再发真实尺寸，模拟用户轻微拖动窗口。
    pub(crate) viewport_nudge: AtomicBool,
    pub(crate) frame_slot: Arc<Mutex<Option<Frame>>>,
    pub(crate) frame_dirty: Arc<AtomicBool>,
    /// 切集等待 mpv 发出新文件的 start-file；期间代理继续提交的旧帧直接丢弃。
    pub(crate) accept_frames: Arc<AtomicBool>,
    /// 代理线程的失败原因；播放失败要把它带给界面，不能只打 stderr。
    pub(crate) proxy_error: Mutex<Option<String>>,
    /// mpv 的 Wayland 客户端已经发来第一个请求：这时恢复 `WAYLAND_SOCKET` 才安全。
    pub(crate) wayland_connected: AtomicBool,
}

impl Shared {
    fn new(viewport: Option<Viewport>) -> Self {
        Self {
            proxy_stop: AtomicBool::new(false),
            viewport: Mutex::new(viewport),
            viewport_dirty: AtomicBool::new(viewport.is_some()),
            viewport_nudge: AtomicBool::new(false),
            frame_slot: Arc::new(Mutex::new(None)),
            frame_dirty: Arc::new(AtomicBool::new(false)),
            accept_frames: Arc::new(AtomicBool::new(true)),
            proxy_error: Mutex::new(None),
            wayland_connected: AtomicBool::new(false),
        }
    }

    pub(crate) fn fail_proxy(&self, reason: String) {
        eprintln!("[mocchi] 内嵌代理失败：{reason}");
        let mut slot = self
            .proxy_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if slot.is_none() {
            *slot = Some(reason);
        }
        self.proxy_stop.store(true, Ordering::Release);
    }

    pub(crate) fn proxy_error(&self) -> Option<String> {
        self.proxy_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn mark_wayland_connected(&self) {
        self.wayland_connected.store(true, Ordering::Release);
    }

    pub(crate) fn wayland_connected(&self) -> bool {
        self.wayland_connected.load(Ordering::Acquire)
    }

    pub(crate) fn set_accept_frames(&self, accept: bool) {
        self.accept_frames.store(accept, Ordering::Release);
    }

    pub(crate) fn clear_frame(&self) {
        self.frame_dirty.store(false, Ordering::Release);
        self.frame_slot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Viewport {
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) scale: f64,
}

/// 界面最近一次报告的视口。
///
/// 「继续播放」会先启动 mpv 会话、随后 QML 才因为 `hasVideo` 变化把
/// `MpvVideoItem` 置为 active；窗口尺寸没变时 item 不会触发 geometryChange，
/// 新会话就永远收不到 viewport，mpv 便按视频原始尺寸出帧、被 presenter
/// 整窗拉伸。这里记住最后一次视口，新会话直接继承。
static LAST_VIEWPORT: Mutex<Option<Viewport>> = Mutex::new(None);

/// 界面线程发给 mpv 事件线程的控制命令。
pub(crate) enum Control {
    TogglePause,
    SetPaused(bool),
    SeekAbsolute(f64),
    SetVolume(i64),
    SetMuted(bool),
    SetSpeed(f64),
    /// 切换音轨 / 字幕轨 / 视频轨；`id < 0` 表示关闭当前轨。
    SelectTrack {
        kind: TrackKind,
        id: i64,
    },
    /// 立即套用新的字幕样式（设置页 / 播放窗口调整时实时预览）。
    SubtitleStyle(SubtitleStyle),
    /// 内置 Anime4K 档位；播放中切换，无需重新加载文件。
    SetAnime4k(Anime4kMode),
    /// 播放窗口换屏 / 合成器 preferred 变化：更新 mpv 的归一化 target-*。
    ///
    /// C++ presenter 只通过 [`set_color_target`] 投递，不跨线程直接调 mpv。
    SetColorTarget(color::ColorTarget),
}

/// 可切换的轨道类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    Audio,
    Subtitle,
    Video,
}

/// 一条可切换的轨道（音轨、字幕轨或视频轨）。
#[derive(Debug, Clone, PartialEq)]
pub struct TrackInfo {
    pub id: i64,
    pub kind: TrackKind,
    pub label: String,
    /// 视频轨分辨率标签，例如 `1080p`；非视频轨为空。
    pub resolution: Option<String>,
    /// 轨道语言标记（mpv 的 `track-list/N/lang`，可能为空）
    pub lang: String,
    pub selected: bool,
}

/// 一个章节的起点与标题。
#[derive(Debug, Clone, PartialEq)]
pub struct ChapterInfo {
    /// 章节起点（秒）
    pub time: f64,
    /// 容器里的章节名；可能为空
    pub title: String,
}

/// 字幕样式（对应 mpv 的 `sub-*` 选项）。
#[derive(Debug, Clone, PartialEq)]
pub struct SubtitleStyle {
    pub font_size: i64,
    /// mpv `sub-pos`：0 = 顶部，100 = 底部
    pub position: i64,
    pub color: String,
    pub outline_size: f64,
    pub outline_color: String,
}

impl SubtitleStyle {
    pub fn new(
        font_size: i32,
        position: i32,
        color: &str,
        outline_size: i32,
        outline_color: &str,
    ) -> Self {
        Self {
            font_size: i64::from(font_size).clamp(
                i64::from(crate::settings::SUB_FONT_SIZE_MIN),
                i64::from(crate::settings::SUB_FONT_SIZE_MAX),
            ),
            position: i64::from(position).clamp(0, i64::from(crate::settings::SUB_POS_MAX)),
            color: sanitize_color(color, crate::settings::DEFAULT_SUB_COLOR),
            outline_size: f64::from(outline_size)
                .clamp(0.0, f64::from(crate::settings::SUB_OUTLINE_SIZE_MAX)),
            outline_color: sanitize_color(
                outline_color,
                crate::settings::DEFAULT_SUB_OUTLINE_COLOR,
            ),
        }
    }
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        Self {
            font_size: i64::from(crate::settings::DEFAULT_SUB_FONT_SIZE),
            position: i64::from(crate::settings::DEFAULT_SUB_POS),
            color: crate::settings::DEFAULT_SUB_COLOR.to_owned(),
            outline_size: f64::from(crate::settings::DEFAULT_SUB_OUTLINE_SIZE),
            outline_color: crate::settings::DEFAULT_SUB_OUTLINE_COLOR.to_owned(),
        }
    }
}

fn sanitize_color(value: &str, fallback: &str) -> String {
    if crate::settings::valid_color(value) {
        value.to_owned()
    } else {
        fallback.to_owned()
    }
}

/// 新会话的初始状态（全部来自设置，跨视频 / 跨启动记住）。
#[derive(Debug, Clone, PartialEq)]
pub struct SessionSettings {
    pub volume: i32,
    pub muted: bool,
    pub speed: f64,
    pub subtitles: SubtitleStyle,
    /// mpv `alang` 的值；空串 = 不指定。
    pub audio_lang: String,
    /// mpv `slang` 的值；空串 = 不指定。
    pub sub_lang: String,
    /// 外挂字幕文件名匹配用的首选语言标记；空 = 保持中文优先。
    pub sub_name_tags: Vec<String>,
    /// Mocchi 自己的 `embed-mpv.conf`；`None` = 不读配置文件。
    pub conf: Option<std::path::PathBuf>,
    /// Mocchi 自己的 `embed-input.conf`；`None` = 不加键位文件。
    pub input_conf: Option<std::path::PathBuf>,
    /// 是否使用 Vulkan 渲染后端（false = OpenGL）。
    pub vulkan: bool,
    /// 内置 Anime4K 画质增强；`Off` 时不碰用户的 `glsl-shaders`。
    pub anime4k: Anime4kMode,
    /// 缓冲低于阈值后等多久再出首帧；`None` = 使用 mpv 默认值。
    pub cache_pause_wait: Option<f64>,
    /// mpv `demuxer-max-bytes`；`None` = HTTP(S) 流使用 96 MiB，其余走 mpv 默认值。
    pub demuxer_max_bytes: Option<u64>,
    /// mpv `demuxer-max-back-bytes`；`None` = HTTP(S) 流使用 32 MiB，其余走 mpv 默认值。
    pub demuxer_max_back_bytes: Option<u64>,
    /// 交给 mpv 的 HTTP 请求头；`User-Agent` / `Referer` 会映射到对应选项。
    pub http_headers: Vec<(String, String)>,
}

impl SessionSettings {
    pub fn new(
        volume: i32,
        muted: bool,
        speed: f64,
        subtitles: SubtitleStyle,
        audio_lang: String,
        sub_lang: String,
        sub_name_tags: Vec<String>,
    ) -> Self {
        Self {
            volume: volume.clamp(0, 100),
            muted,
            speed: sanitize_speed(speed),
            subtitles,
            audio_lang,
            sub_lang,
            sub_name_tags,
            conf: None,
            input_conf: None,
            vulkan: true,
            anime4k: Anime4kMode::Off,
            cache_pause_wait: None,
            demuxer_max_bytes: None,
            demuxer_max_back_bytes: None,
            http_headers: Vec::new(),
        }
    }
}

fn sanitize_speed(speed: f64) -> f64 {
    if speed.is_finite() {
        speed.clamp(0.5, 3.0)
    } else {
        1.0
    }
}

impl Session {
    fn new(cancel: Arc<Cancel>) -> Self {
        Self {
            cancel,
            paused: AtomicBool::new(false),
            paused_for_cache: AtomicBool::new(false),
            seeking: AtomicBool::new(false),
            core_idle: AtomicBool::new(false),
            eof_reached: AtomicBool::new(false),
            volume: AtomicI32::new(100),
            muted: AtomicBool::new(false),
            position: Mutex::new(None),
            duration: Mutex::new(None),
            speed: Mutex::new(1.0),
            tracks: Mutex::new(Vec::new()),
            video_bitrate_kbps: Mutex::new(None),
            chapters: Mutex::new(Vec::new()),
            cache_ranges: Mutex::new(Vec::new()),
            anime4k_status: Mutex::new((Anime4kMode::Off, String::new())),
        }
    }

    pub(crate) fn cancel(&self) -> &Arc<Cancel> {
        &self.cancel
    }

    pub(crate) fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }

    pub(crate) fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    pub(crate) fn set_paused_for_cache(&self, paused: bool) {
        self.paused_for_cache.store(paused, Ordering::Release);
    }

    pub(crate) fn set_seeking(&self, seeking: bool) {
        self.seeking.store(seeking, Ordering::Release);
    }

    pub(crate) fn set_core_idle(&self, idle: bool) {
        self.core_idle.store(idle, Ordering::Release);
    }

    pub(crate) fn set_eof_reached(&self, reached: bool) {
        self.eof_reached.store(reached, Ordering::Release);
    }

    fn eof_reached(&self) -> bool {
        self.eof_reached.load(Ordering::Acquire)
    }

    /// 是否正在加载 / 缓冲：等缓存、跳转中，或起播前核心空闲。
    ///
    /// 手动暂停时 `core-idle` 也会为真，所以只有 `pause` 为假时才把空闲算作加载；
    /// `paused-for-cache` 是 mpv 自己因缓存不足暂停，和用户暂停无关。
    fn buffering(&self) -> bool {
        self.paused_for_cache.load(Ordering::Acquire)
            || self.seeking.load(Ordering::Acquire)
            || (self.core_idle.load(Ordering::Acquire) && !self.paused.load(Ordering::Acquire))
    }

    pub(crate) fn set_volume(&self, volume: i32) {
        self.volume.store(volume.clamp(0, 100), Ordering::Release);
    }

    pub(crate) fn volume(&self) -> i32 {
        self.volume.load(Ordering::Acquire)
    }

    pub(crate) fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Release);
    }

    pub(crate) fn muted(&self) -> bool {
        self.muted.load(Ordering::Acquire)
    }

    pub(crate) fn set_position(&self, position: Option<f64>) {
        *self
            .position
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = position;
    }

    pub(crate) fn set_duration(&self, duration: Option<f64>) {
        *self
            .duration
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = duration;
    }

    fn position(&self) -> Option<f64> {
        *self
            .position
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn duration(&self) -> Option<f64> {
        *self
            .duration
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn set_speed(&self, speed: f64) {
        *self
            .speed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = sanitize_speed(speed);
    }

    fn speed(&self) -> f64 {
        *self
            .speed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn set_tracks(&self, tracks: Vec<TrackInfo>) {
        *self
            .tracks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = tracks;
    }

    fn tracks(&self) -> Vec<TrackInfo> {
        self.tracks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn set_video_bitrate_bps(&self, bits_per_second: f64) {
        let kbps = (bits_per_second.is_finite()
            && (50_000.0..=1_000_000_000.0).contains(&bits_per_second))
        .then(|| bits_per_second / 1000.0);
        if kbps.is_some() {
            *self
                .video_bitrate_kbps
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = kbps;
        }
    }

    fn video_bitrate_kbps(&self) -> Option<f64> {
        *self
            .video_bitrate_kbps
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn set_chapters(&self, chapters: Vec<ChapterInfo>) {
        *self
            .chapters
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = chapters;
    }

    fn chapters(&self) -> Vec<ChapterInfo> {
        self.chapters
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn set_cache_ranges(&self, ranges: Vec<(f64, f64)>) {
        *self
            .cache_ranges
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = ranges;
    }

    fn cache_ranges(&self) -> Vec<(f64, f64)> {
        self.cache_ranges
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn set_anime4k_status(&self, tier: Anime4kMode, reason: String) {
        *self
            .anime4k_status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = (tier, reason);
    }

    fn anime4k_status(&self) -> (Anime4kMode, String) {
        self.anime4k_status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

/// 影响 mpv 初始化、不能在一局播放中热切换的配置。
#[derive(Clone, PartialEq, Eq)]
struct EngineProfile {
    gpu_context: &'static str,
    gpu_api: &'static str,
    conf: Option<std::path::PathBuf>,
    input_conf: Option<std::path::PathBuf>,
    conf_fingerprint: Option<u64>,
    input_fingerprint: Option<u64>,
}

impl EngineProfile {
    fn for_settings(settings: &SessionSettings) -> Self {
        let (gpu_context, gpu_api) = mpv::backend_for(settings.vulkan);
        Self {
            gpu_context,
            gpu_api,
            conf: settings.conf.clone(),
            input_conf: settings.input_conf.clone(),
            conf_fingerprint: conf_fingerprint(settings.conf.as_deref()),
            input_fingerprint: input_fingerprint(settings.input_conf.as_deref()),
        }
    }
}

fn conf_fingerprint(path: Option<&Path>) -> Option<u64> {
    let path = path?;
    let parsed = conf::Parsed::load(path);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parsed.options.hash(&mut hasher);
    Some(hasher.finish())
}

fn input_fingerprint(path: Option<&Path>) -> Option<u64> {
    let path = path?;
    let contents = std::fs::read(path).ok();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    contents.hash(&mut hasher);
    Some(hasher.finish())
}

struct LoadRequest {
    session: Arc<Session>,
    url: String,
    title: String,
    extras: PlaybackExtras,
    settings: SessionSettings,
    notify: Box<dyn Fn(StartEvent) + Send + Sync>,
}

enum EngineMessage {
    Load(Box<LoadRequest>),
    Control(Control),
    Shutdown,
}

struct Engine {
    shared: Arc<Shared>,
    tx: Sender<EngineMessage>,
    profile: EngineProfile,
    handle: JoinHandle<()>,
}

#[cfg(test)]
static ENGINE_CREATIONS: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
pub(super) fn engine_creations() -> u64 {
    ENGINE_CREATIONS.load(Ordering::Relaxed)
}

impl Engine {
    fn is_usable(&self) -> bool {
        !self.handle.is_finished()
            && !self.shared.proxy_stop.load(Ordering::Acquire)
            && self.shared.proxy_error().is_none()
    }
}

fn current_slot() -> &'static Mutex<Option<Arc<Session>>> {
    static CURRENT: OnceLock<Mutex<Option<Arc<Session>>>> = OnceLock::new();
    CURRENT.get_or_init(|| Mutex::new(None))
}

fn current() -> Option<Arc<Session>> {
    current_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

fn replace_current(next: Option<Arc<Session>>) {
    *current_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = next;
}

fn clear_current(session: &Arc<Session>) {
    let mut slot = current_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if slot
        .as_ref()
        .is_some_and(|current| Arc::ptr_eq(current, session))
    {
        *slot = None;
    }
}

fn engine_slot() -> &'static Mutex<Option<Engine>> {
    static ENGINE: OnceLock<Mutex<Option<Engine>>> = OnceLock::new();
    ENGINE.get_or_init(|| Mutex::new(None))
}

fn take_engine() -> Option<Engine> {
    engine_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
}

fn engine_sender() -> Option<Sender<EngineMessage>> {
    engine_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        .map(|engine| engine.tx.clone())
}

fn engine_shared() -> Option<Arc<Shared>> {
    engine_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        .map(|engine| Arc::clone(&engine.shared))
}

fn send_control(control: Control) {
    if let Some(tx) = engine_sender() {
        let _ = tx.send(EngineMessage::Control(control));
    }
}

fn shutdown_engine(engine: Engine, wait: bool) {
    let Engine { tx, handle, .. } = engine;
    let _ = tx.send(EngineMessage::Shutdown);
    if wait {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !handle.is_finished() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    if handle.is_finished() {
        let _ = handle.join();
    }
}

fn create_engine(profile: EngineProfile) -> Result<Engine, String> {
    let upstream = std::env::var("WAYLAND_DISPLAY")
        .map_err(|_| "内嵌播放需要 Wayland 会话（当前没有 WAYLAND_DISPLAY）".to_owned())?;
    let viewport = *LAST_VIEWPORT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let shared = Arc::new(Shared::new(viewport));
    let (client, server) =
        UnixStream::pair().map_err(|err| format!("内嵌播放代理创建失败：{err}"))?;
    let proxy_handle = proxy::spawn(Arc::clone(&shared), upstream, server)
        .map_err(|err| format!("内嵌播放代理线程启动失败：{err}"))?;
    let guard = WaylandSocketGuard::arm(client);
    let (tx, rx) = mpsc::channel();
    let thread_shared = Arc::clone(&shared);
    let thread_profile = profile.clone();
    mpv::log_backend((profile.gpu_context, profile.gpu_api));
    let started = std::thread::Builder::new()
        .name("mocchi-embed-mpv".into())
        .spawn(move || {
            mpv::run_engine(thread_shared, guard, thread_profile, rx, proxy_handle);
        });
    match started {
        Ok(handle) => {
            #[cfg(test)]
            ENGINE_CREATIONS.fetch_add(1, Ordering::Relaxed);
            Ok(Engine {
                shared,
                tx,
                profile,
                handle,
            })
        }
        Err(err) => {
            shared.proxy_stop.store(true, Ordering::Release);
            Err(format!("内嵌播放监控线程启动失败：{err}"))
        }
    }
}

fn ensure_engine(profile: EngineProfile) -> Result<(Arc<Shared>, Sender<EngineMessage>), String> {
    loop {
        let replace = {
            let mut slot = engine_slot()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match slot.as_ref() {
                Some(engine) if engine.profile == profile && engine.is_usable() => {
                    return Ok((Arc::clone(&engine.shared), engine.tx.clone()));
                }
                Some(_) => slot.take(),
                None => None,
            }
        };
        if let Some(engine) = replace {
            shutdown_engine(engine, true);
        }
        let engine = create_engine(profile.clone())?;
        let shared = Arc::clone(&engine.shared);
        let tx = engine.tx.clone();
        *engine_slot()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(engine);
        return Ok((shared, tx));
    }
}

fn next_session_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// 内嵌引擎退出 / 重建后把 glibc 各 arena 里已释放的页还给内核。
///
/// mpv / Vulkan / Wayland 代理线程留下的分配 arena 在退出后仍缓存着高水位
/// 空闲块；延迟片刻等界面处理完最后一次事件、拆掉帧对象后再 trim 一次。
fn release_session_memory() {
    std::thread::sleep(std::time::Duration::from_millis(300));
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::malloc_trim(0);
    }
}

/// 内嵌播放的前置条件：mpv 的 VO 必须能连到 Wayland 代理。
pub fn available() -> Result<(), String> {
    if std::env::var("WAYLAND_DISPLAY").is_ok_and(|value| !value.is_empty()) {
        Ok(())
    } else {
        Err("当前会话没有 WAYLAND_DISPLAY".to_owned())
    }
}

/// 启动一次内嵌播放。失败时返回可直接放进提示条的中文原因。
pub fn start(
    url: &str,
    title: &str,
    cancel: Arc<Cancel>,
    extras: PlaybackExtras,
    settings: SessionSettings,
    notify: impl Fn(StartEvent) + Send + Sync + 'static,
) -> Result<u64, String> {
    if url.trim().is_empty() {
        return Err("播放链接为空".to_owned());
    }
    available().map_err(|reason| format!("内嵌播放不可用：{reason}"))?;
    let profile = EngineProfile::for_settings(&settings);

    // 先让上一条会话收手；新 Load 会在同一个 mpv 上替换文件。
    if let Some(previous) = current() {
        previous.cancel().cancel();
    }

    let session = Arc::new(Session::new(Arc::clone(&cancel)));
    session.set_volume(settings.volume);
    session.set_muted(settings.muted);
    session.set_speed(settings.speed);
    // 自动档位的实际生效值由 mpv 线程按后端 / 视口算；在它跑起来之前先放
    // 一个保守占位，界面此刻若读也只会看到「关闭」而不是旧会话的档位。
    session.set_anime4k_status(
        match settings.anime4k {
            Anime4kMode::Auto => Anime4kMode::Off,
            mode => mode,
        },
        String::new(),
    );
    replace_current(Some(Arc::clone(&session)));
    eprintln!("[mocchi] 内嵌播放「{title}」→ {}", mask_url(url));
    let url = url.to_owned();
    let title = title.to_owned();
    let mut request = EngineMessage::Load(Box::new(LoadRequest {
        session: Arc::clone(&session),
        url,
        title,
        extras,
        settings,
        notify: Box::new(notify),
    }));
    let mut retried = false;
    loop {
        let (shared, tx) = match ensure_engine(profile.clone()) {
            Ok(engine) => engine,
            Err(err) => {
                clear_current(&session);
                return Err(err);
            }
        };
        // 新会话开始前先挡住旧文件的尾帧；mpv 发出新文件的 start-file
        // 后引擎线程才会重新放行。
        shared.set_accept_frames(false);
        shared.clear_frame();
        match tx.send(request) {
            Ok(()) => return Ok(next_session_id()),
            Err(err) => {
                request = err.0;
                if retried {
                    clear_current(&session);
                    return Err("内嵌播放线程启动后已退出".to_owned());
                }
                retried = true;
                if let Some(engine) = take_engine() {
                    shutdown_engine(engine, true);
                }
            }
        }
    }
}

/// 屏幕上的「关闭」：结束当前内嵌会话，收尾线程照常回投 Stopped。
pub fn stop() {
    if let Some(session) = current() {
        session.cancel().cancel();
        if let Some(shared) = engine_shared() {
            shared.set_accept_frames(false);
            shared.clear_frame();
        }
    }
}

/// 退出播放器：结束当前会话并异步回收 mpv 引擎与代理线程。
pub fn close() {
    if let Some(session) = current() {
        session.cancel().cancel();
    }
    let Some(engine) = take_engine() else {
        replace_current(None);
        return;
    };
    engine.shared.set_accept_frames(false);
    engine.shared.clear_frame();
    shutdown_engine(engine, false);
}

/// Mocchi 真退出：等内嵌 mpv 收完再走，避免留下半死的线程。
pub fn shutdown_all() {
    if let Some(session) = current() {
        session.cancel().cancel();
    }
    let Some(engine) = take_engine() else {
        replace_current(None);
        return;
    };
    engine.shared.set_accept_frames(false);
    let Engine { tx, handle, .. } = engine;
    let _ = tx.send(EngineMessage::Shutdown);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while !handle.is_finished() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    if handle.is_finished() {
        let _ = handle.join();
    }
}

#[cfg(test)]
pub fn is_active() -> bool {
    current().is_some()
}

pub fn set_viewport(width: i32, height: i32, scale: f64) {
    if width <= 0 || height <= 0 || !scale.is_finite() || scale <= 0.0 {
        return;
    }
    let viewport = Viewport {
        width,
        height,
        scale,
    };
    *LAST_VIEWPORT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(viewport);
    let Some(shared) = engine_shared() else {
        return;
    };
    if *shared
        .viewport
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        == Some(viewport)
    {
        return;
    }
    *shared
        .viewport
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(viewport);
    shared.viewport_dirty.store(true, Ordering::Release);
}

/// 请求代理把当前视口重新 configure 给 mpv。
///
/// 起播时 mpv 偶尔会在处理首个 configure 前先按视频原始尺寸出帧，界面会
/// 一直按整窗拉伸，直到用户手动改窗口。C++ presenter 发现帧比例持续和
/// item 比例不符时调用这里，让 mpv 重新按当前视口配置。
pub fn refresh_viewport() {
    let Some(shared) = engine_shared() else {
        return;
    };
    let mut viewport = *shared
        .viewport
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if viewport.is_none() {
        viewport = *LAST_VIEWPORT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *shared
            .viewport
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = viewport;
    }
    if viewport.is_some() {
        shared.viewport_dirty.store(true, Ordering::Release);
        shared.viewport_nudge.store(true, Ordering::Release);
    }
}

pub fn toggle_pause() {
    if current().is_some() {
        send_control(Control::TogglePause);
    }
}

/// 明确设置暂停状态（重播用：`TogglePause` 读的是可能过期的缓存）。
pub fn set_paused(paused: bool) {
    if current().is_some() {
        send_control(Control::SetPaused(paused));
    }
}

/// 调音量（0–100）。没有会话时静默忽略：值由调用方持久化，下次开播生效。
pub fn set_volume(percent: i32) {
    let percent = percent.clamp(0, 100);
    if let Some(session) = current() {
        // 先记下再下发：界面紧接着读 `volume()` 时能立刻看到新值。
        session.set_volume(percent);
        send_control(Control::SetVolume(i64::from(percent)));
    }
}

pub fn set_muted(muted: bool) {
    if let Some(session) = current() {
        session.set_muted(muted);
        send_control(Control::SetMuted(muted));
    }
}

/// 切换内置 Anime4K 档位；没有会话时静默忽略，值由调用方持久化。
pub fn set_anime4k(mode: Anime4kMode) {
    if current().is_some() {
        send_control(Control::SetAnime4k(mode));
    }
}

/// 当前会话 Anime4K 实际生效档位与原因；没有会话时返回 `None`。
pub fn anime4k_status() -> Option<(Anime4kMode, String)> {
    current().map(|session| session.anime4k_status())
}

/// 当前会话音量（没有会话时 100）。mpv 原生键位改的音量也从这里读。
pub fn volume() -> i32 {
    current().map_or(100, |session| session.volume())
}

/// 当前会话是否静音（没有会话时 false）。
pub fn muted() -> bool {
    current().is_some_and(|session| session.muted())
}

/// 改倍速（0.5–3.0）。没有会话时静默忽略：值由设置持久化，下次开播生效。
pub fn set_speed(speed: f64) {
    if !speed.is_finite() {
        return;
    }
    let speed = sanitize_speed(speed);
    if let Some(session) = current() {
        // 先记下再下发：界面紧接着读 `speed()` 时能立刻看到新值。
        session.set_speed(speed);
        send_control(Control::SetSpeed(speed));
    }
}

/// 当前倍速（会话不存在时按原速）。
pub fn speed() -> f64 {
    current().map_or(1.0, |session| session.speed())
}

/// 切换音轨 / 字幕轨 / 视频轨；`kind` 为 `audio`、`sub` 或 `video`，
/// `id < 0` 表示关闭当前轨。
pub fn select_track(kind: &str, id: i64) {
    let kind = match kind {
        "audio" => TrackKind::Audio,
        "video" => TrackKind::Video,
        _ => TrackKind::Subtitle,
    };
    if current().is_some() {
        send_control(Control::SelectTrack { kind, id });
    }
}

/// 立即套用字幕样式（实时预览；持久化由调用方负责）。
pub fn set_subtitle_style(style: SubtitleStyle) {
    if current().is_some() {
        send_control(Control::SubtitleStyle(style));
    }
}

/// 播放窗口 / 换屏后合成器 preferred 变了：投递给 mpv 线程。
///
/// 引擎会跨单集复用，所以没有活动会话时也要把 target 带给仍存活的 mpv。
pub(crate) fn set_color_target(target: color::ColorTarget) {
    send_control(Control::SetColorTarget(target));
}

/// 当前会话的轨道列表；没有会话时为空。
pub fn tracks() -> Vec<TrackInfo> {
    current().map_or_else(Vec::new, |session| session.tracks())
}

/// 当前会话的章节（起点 + 标题）；没有会话或文件没有章节时为空。
pub fn chapters() -> Vec<ChapterInfo> {
    current().map_or_else(Vec::new, |session| session.chapters())
}

pub fn seek_absolute(seconds: f64) {
    if !seconds.is_finite() || seconds < 0.0 {
        return;
    }
    if current().is_some() {
        send_control(Control::SeekAbsolute(seconds));
    }
}

pub fn is_paused() -> bool {
    current().is_some_and(|session| session.is_paused())
}

/// 当前会话是否已播到文件结尾（`keep-open` 下停在最后一帧）。
pub fn eof_reached() -> bool {
    current().is_some_and(|session| session.eof_reached())
}

/// 当前会话是否正在加载 / 缓冲（等缓存、跳转或起播前空闲）。
pub fn buffering() -> bool {
    current().is_some_and(|session| session.buffering())
}

pub fn position() -> Option<f64> {
    current().and_then(|session| session.position())
}

pub fn duration() -> Option<f64> {
    current().and_then(|session| session.duration())
}

/// 当前视频轨的实测码率（kbps）；mpv 尚未报告时返回 `None`。
pub fn video_bitrate_kbps() -> Option<f64> {
    current().and_then(|session| session.video_bitrate_kbps())
}

/// 当前会话已缓冲区间，归一化到 0..1 的 JSON（`[[start,end],...]`）。
///
/// 区间来自 mpv demuxer 的时间秒数，按总时长归一化，因此横轴为时间的进度条
/// 可以精确对齐，且对 PikPak / BT / 直链一视同仁。没有会话或时长未知时返回空。
pub fn cache_ranges_json() -> String {
    let Some(session) = current() else {
        return "[]".to_owned();
    };
    let Some(duration) = session.duration().filter(|value| *value > 0.0) else {
        return "[]".to_owned();
    };
    cache_ranges_to_json(&session.cache_ranges(), duration)
}

/// 把时间秒区间按总时长归一化成 `[[start,end],...]` JSON（0..1）。
fn cache_ranges_to_json(ranges: &[(f64, f64)], duration: f64) -> String {
    let mut json = String::with_capacity(2 + ranges.len() * 20);
    json.push('[');
    let mut first = true;
    for (start, end) in ranges {
        let (start, end) = (*start / duration, *end / duration);
        if !start.is_finite() || !end.is_finite() || end <= start {
            continue;
        }
        let start = start.clamp(0.0, 1.0);
        let end = end.clamp(0.0, 1.0);
        if end <= start {
            continue;
        }
        if !first {
            json.push(',');
        }
        first = false;
        use std::fmt::Write;
        let _ = write!(json, "[{start:.6},{end:.6}]");
    }
    json.push(']');
    json
}

/// 有新帧等着画（C++ 侧轮询用）。
pub fn frame_pending() -> bool {
    if current().is_none() {
        return false;
    }
    let Some(shared) = engine_shared() else {
        return false;
    };
    if !shared.accept_frames.load(Ordering::Acquire) || !shared.frame_dirty.load(Ordering::Acquire)
    {
        return false;
    }
    let has_frame = shared
        .frame_slot
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .is_some();
    has_frame
}

/// 取走最新一帧；调用方负责 `mocchi_embed_frame_free`。
pub fn take_frame() -> Option<Frame> {
    current()?;
    let shared = engine_shared()?;
    if !shared.accept_frames.load(Ordering::Acquire) {
        return None;
    }
    let frame = shared
        .frame_slot
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    if frame.is_some() {
        shared.frame_dirty.store(false, Ordering::Release);
    }
    frame
}

/// 让 mpv 通过一次性 fd 连到代理；`vo-configured` 后恢复。
struct WaylandSocketGuard {
    value: String,
    previous: Option<std::ffi::OsString>,
}

impl WaylandSocketGuard {
    fn arm(client: UnixStream) -> Self {
        // 坑：libwayland 会直接接管这个 fd，不能在这里 close。
        let fd = client.into_raw_fd();
        let value = fd.to_string();
        let _lock = env_lock();
        let previous = std::env::var_os("WAYLAND_SOCKET");
        std::env::set_var("WAYLAND_SOCKET", &value);
        Self { value, previous }
    }
}

impl Drop for WaylandSocketGuard {
    fn drop(&mut self) {
        let _lock = env_lock();
        // 新会话可能已经换了值：只恢复自己设置的那一份。
        if std::env::var_os("WAYLAND_SOCKET").as_deref() == Some(OsStr::new(&self.value)) {
            match self.previous.take() {
                Some(previous) => std::env::set_var("WAYLAND_SOCKET", previous),
                None => std::env::remove_var("WAYLAND_SOCKET"),
            }
        }
    }
}

fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    static ENV: Mutex<()> = Mutex::new(());
    ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
