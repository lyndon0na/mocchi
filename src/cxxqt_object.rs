//! QML 播放器桥接：只暴露最小控制面，播放线程通过事件队列回投。

use std::collections::HashSet;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cxx_qt::CxxQtType;
use cxx_qt_lib::QString;

use mocchi_bt::{
    cached_ranges, local_cache, Config as BtConfig, Event as BtEvent, Session as BtSession,
};
use mocchi_source::{StreamRelease, StreamTarget};

extern "C" {
    fn mocchi_purge_image_cache();
    fn mocchi_trim_memory();
}

use crate::cache_scan::{CacheRangeScanner, CacheScanJob};
use crate::downloads::{self, DownloadDraft, ForegroundTransfers};
use crate::history::{is_finished, HistoryItem, HistoryStore};
use crate::media::{
    episode_key, episode_number, is_magnet, playback_episode, resource_display_name,
    source_episode_hint, PlaybackMeta, PlaybackRoute, SourceKind,
};
use crate::pikpak::stream::RangeProxy;
use crate::pikpak::worker::{self, Command as PikPakCommand, PlaybackEvent};
use crate::player::embed;
use crate::player::language::PreferredLanguage;
use crate::player::subtitles::{SubtitleAssets, SubtitleSlot};
use crate::player::{EndReason, PlaybackExtras, StartEvent};
use crate::player_prefs::{kbps_to_bps, PlayerPrefs, PlayerPrefsStore};
use crate::session::download::Cancel;
use crate::source_plan::{self, PlanPreferences, PlannedSource};
use crate::stream_scores::StreamScoreStore;

/// 取链阶段长时间没有进展就回退 BT，避免界面无限停在加载状态。
const PIKPAK_RESOLVE_TIMEOUT: Duration = Duration::from_secs(75);
/// 自动选源时 PikPak 只等这么久，失败就交给同一条候选的 BT / 下一条候选。
const AUTO_PIKPAK_TIMEOUT: Duration = Duration::from_secs(25);
/// 自动选源等 PikPak 缓存探测的上限；超时就按普通排序直接开播。
const AUTO_PROBE_TIMEOUT: Duration = Duration::from_secs(8);
/// 自动选源时 BT 获取 metadata / 等待串流就绪的上限。
const AUTO_BT_METADATA_TIMEOUT: Duration = Duration::from_secs(60);
/// BT 已进入准备阶段但没有 peer、也没有下载进展时，等待多久后换源。
const AUTO_BT_NO_PEERS_TIMEOUT: Duration = Duration::from_secs(60);
/// BT 已经下载出数据后，完全停滞多久才判定该候选不可用。
const AUTO_BT_STALL_TIMEOUT: Duration = Duration::from_secs(90);
/// 流媒体候选取直链与起播的超时；provider 内部单次请求通常 15 秒。
const STREAM_RESOLVE_TIMEOUT: Duration = Duration::from_secs(45);
/// 流媒体候选总时长低于该阈值时，视为错误提示/占位视频而不是正片。
const MIN_PLAUSIBLE_STREAM_DURATION: f64 = 15.0;
/// 自动播放最多保留的候选数，手动换源也受这个上限约束。
const AUTO_PLAN_LIMIT: usize = 6;
/// 码率样本至少覆盖这么久的有效播放才参与排序，避免起播缓冲和短暂试看污染数据。
const STREAM_SCORE_MIN_PLAYED_SECONDS: f64 = 30.0;
const STREAM_SCORE_MIN_SAMPLE_SECONDS: f64 = 10.0;
/// PikPak 串流的前向 demuxer 缓存：够覆盖网络抖动，又不会预取几分钟。
const PIKPAK_DEMUXER_MAX_BYTES: u64 = 64 * 1024 * 1024;
/// PikPak 串流允许回退的 demuxer 缓存。
const PIKPAK_DEMUXER_MAX_BACK_BYTES: u64 = 16 * 1024 * 1024;
/// mpv 的缓存区间事件约 200ms 更新一次，界面无需按播放页 100ms tick 重复取。
const CACHE_RANGES_INTERVAL: Duration = Duration::from_millis(200);
/// 流媒体分辨率通常起播就固定；降低查询轨道列表的频率，避免重复克隆轨道快照。
const STREAM_TRACK_PROBE_INTERVAL: Duration = Duration::from_secs(2);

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
        #[qproperty(QString, file_name, cxx_name = "fileName", READ, NOTIFY = changed)]
        #[qproperty(bool, playing, READ, NOTIFY = changed)]
        #[qproperty(bool, paused, READ, NOTIFY = changed)]
        #[qproperty(f64, position, READ, NOTIFY = progress_changed)]
        #[qproperty(f64, duration, READ, NOTIFY = progress_changed)]
        #[qproperty(bool, buffering, READ, NOTIFY = changed)]
        #[qproperty(QString, cache_ranges_json, cxx_name = "cacheRangesJson", READ, NOTIFY = transfer_changed)]
        #[qproperty(bool, has_video, cxx_name = "hasVideo", READ, NOTIFY = changed)]
        #[qproperty(QString, error, READ, NOTIFY = changed)]
        #[qproperty(i32, volume, READ, NOTIFY = changed)]
        #[qproperty(bool, muted, READ, NOTIFY = changed)]
        #[qproperty(f64, speed, READ, NOTIFY = changed)]
        #[qproperty(i32, sub_font_size, cxx_name = "subFontSize", READ, NOTIFY = changed)]
        #[qproperty(i32, sub_position, cxx_name = "subPosition", READ, NOTIFY = changed)]
        #[qproperty(QString, sub_color, cxx_name = "subColor", READ, NOTIFY = changed)]
        #[qproperty(i32, sub_outline_size, cxx_name = "subOutlineSize", READ, NOTIFY = changed)]
        #[qproperty(QString, sub_outline_color, cxx_name = "subOutlineColor", READ, NOTIFY = changed)]
        #[qproperty(QString, audio_lang, cxx_name = "audioLang", READ, NOTIFY = changed)]
        #[qproperty(QString, sub_lang, cxx_name = "subLang", READ, NOTIFY = changed)]
        #[qproperty(i32, anime4k, READ, NOTIFY = changed)]
        #[qproperty(i32, anime4k_effective, cxx_name = "anime4kEffective", READ, NOTIFY = changed)]
        #[qproperty(QString, anime4k_reason, cxx_name = "anime4kReason", READ, NOTIFY = changed)]
        #[qproperty(bool, auto_mark_watched, cxx_name = "autoMarkWatched", READ, NOTIFY = changed)]
        #[qproperty(bool, local_watch_uncollected, cxx_name = "localWatchUncollected", READ, NOTIFY = changed)]
        #[qproperty(bool, auto_play_next, cxx_name = "autoPlayNext", READ, NOTIFY = changed)]
        #[qproperty(bool, episode_grid, cxx_name = "episodeGrid", READ, NOTIFY = changed)]
        #[qproperty(bool, pikpak_enabled, cxx_name = "pikpakEnabled", READ, NOTIFY = changed)]
        #[qproperty(bool, show_nsfw, cxx_name = "showNsfw", READ, NOTIFY = changed)]
        #[qproperty(bool, nsfw_blur, cxx_name = "nsfwBlur", READ, NOTIFY = changed)]
        #[qproperty(i32, download_limit_kbps, cxx_name = "downloadLimitKbps", READ, NOTIFY = changed)]
        #[qproperty(i32, upload_limit_kbps, cxx_name = "uploadLimitKbps", READ, NOTIFY = changed)]
        #[qproperty(QString, bt_peer_blacklist, cxx_name = "btPeerBlacklist", READ, NOTIFY = changed)]
        #[qproperty(bool, ended, READ, NOTIFY = changed)]
        #[qproperty(bool, bt_active, cxx_name = "btActive", READ, NOTIFY = changed)]
        #[qproperty(f64, bt_progress, cxx_name = "btProgress", READ, NOTIFY = transfer_changed)]
        #[qproperty(QString, bt_status, cxx_name = "btStatus", READ, NOTIFY = transfer_changed)]
        #[qproperty(QString, bt_picker_json, cxx_name = "btPickerJson", READ, NOTIFY = changed)]
        #[qproperty(f64, bt_picker_hint, cxx_name = "btPickerHint", READ, NOTIFY = changed)]
        #[qproperty(bool, bt_picker_visible, cxx_name = "btPickerVisible", READ, NOTIFY = changed)]
        #[qproperty(bool, resolving, READ, NOTIFY = changed)]
        #[qproperty(bool, stream_resolving, cxx_name = "streamResolving", READ, NOTIFY = changed)]
        #[qproperty(bool, preparing, READ, NOTIFY = changed)]
        #[qproperty(QString, resolve_status, cxx_name = "resolveStatus", READ, NOTIFY = changed)]
        #[qproperty(i32, context_subject_id, cxx_name = "contextSubjectId", READ, NOTIFY = changed)]
        #[qproperty(f64, context_episode, cxx_name = "contextEpisode", READ, NOTIFY = changed)]
        #[qproperty(i32, context_source_episode, cxx_name = "contextSourceEpisode", READ, NOTIFY = changed)]
        #[qproperty(i32, context_episode_type, cxx_name = "contextEpisodeType", READ, NOTIFY = changed)]
        #[qproperty(i32, context_episode_id, cxx_name = "contextEpisodeId", READ, NOTIFY = changed)]
        #[qproperty(QString, context_episode_label, cxx_name = "contextEpisodeLabel", READ, NOTIFY = changed)]
        #[qproperty(QString, continue_json, cxx_name = "continueJson", READ, NOTIFY = changed)]
        #[qproperty(QString, home_hidden_json, cxx_name = "homeHiddenJson", READ, NOTIFY = changed)]
        #[qproperty(bool, can_try_next_source, cxx_name = "canTryNextSource", READ, NOTIFY = changed)]
        #[qproperty(QString, sources_json, cxx_name = "sourcesJson", READ, NOTIFY = changed)]
        #[qproperty(bool, auto_exhausted, cxx_name = "autoExhausted", READ, NOTIFY = changed)]
        #[qproperty(QString, resource_name, cxx_name = "resourceName", READ, NOTIFY = changed)]
        #[qproperty(QString, playback_stage, cxx_name = "playbackStage", READ, NOTIFY = changed)]
        type Player = super::PlayerRust;

        #[qsignal]
        fn changed(self: Pin<&mut Self>);

        /// 高频播放进度：position / duration。与 changed 分开，避免每 100ms
        /// 的进度刷新触发播放器页整页绑定和通用同步。
        #[qsignal]
        #[cxx_name = "progressChanged"]
        fn progress_changed(self: Pin<&mut Self>);

        /// 传输/缓冲进度：btProgress / btStatus / cacheRangesJson。
        #[qsignal]
        #[cxx_name = "transferChanged"]
        fn transfer_changed(self: Pin<&mut Self>);

        /// 播放进度达到“看完”阈值；QML 只负责把这一集标成已看。
        /// 注意：qsignal 不会自动转 camelCase，必须写 cxx_name，否则 QML 的 onXxx 接不到。
        #[qsignal]
        #[cxx_name = "watchedThresholdReached"]
        fn watched_threshold_reached(
            self: Pin<&mut Self>,
            subject_id: i32,
            episode_id: i32,
            episode_type: i32,
        );

        /// 自然播放到片尾；QML 用来连播下一集。
        #[qsignal]
        #[cxx_name = "playbackEnded"]
        fn playback_ended(
            self: Pin<&mut Self>,
            subject_id: i32,
            episode_id: i32,
            episode: f64,
            episode_type: i32,
        );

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
            episode_id: i32,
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
            episode_id: i32,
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
            episode_id: i32,
        );

        #[qinvokable]
        #[cxx_name = "openRelease"]
        fn open_release(
            self: Pin<&mut Self>,
            infohash: QString,
            torrent_url: QString,
            prefer_pikpak: bool,
            title: QString,
            subject_id: i32,
            episode: f64,
            source_episode: i32,
            episode_type: i32,
            subject_title: QString,
            episode_label: QString,
            cover: QString,
            episode_id: i32,
            resource_title: QString,
        );

        #[qinvokable]
        #[cxx_name = "playBest"]
        fn play_best(
            self: Pin<&mut Self>,
            releases_json: QString,
            title: QString,
            subject_id: i32,
            episode: f64,
            source_episode: i32,
            episode_type: i32,
            subject_title: QString,
            episode_label: QString,
            cover: QString,
            episode_id: i32,
        );

        #[qinvokable]
        #[cxx_name = "updateAutoSources"]
        fn update_auto_sources(self: Pin<&mut Self>, releases_json: QString, search_pending: bool);

        /// 只把候选资源装进选源计划供面板预览，不开始播放，也不打断当前播放。
        #[qinvokable]
        #[cxx_name = "previewSources"]
        fn preview_sources(
            self: Pin<&mut Self>,
            releases_json: QString,
            title: QString,
            subject_id: i32,
            episode: f64,
            episode_type: i32,
            subject_title: QString,
            episode_label: QString,
            cover: QString,
            episode_id: i32,
        );

        #[qinvokable]
        #[cxx_name = "playNextSource"]
        fn play_next_source(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "playSource"]
        fn play_source(self: Pin<&mut Self>, index: i32);

        #[qinvokable]
        #[cxx_name = "resumeHistory"]
        fn resume_history(self: Pin<&mut Self>, key: QString);

        /// 该集已有观看记录时，直接复用上次的资源与播放方式；返回是否命中。
        #[qinvokable]
        #[cxx_name = "playEpisodeFromHistory"]
        fn play_episode_from_history(
            self: Pin<&mut Self>,
            subject_id: i32,
            episode: f64,
            episode_type: i32,
            episode_id: i32,
        ) -> bool;

        #[qinvokable]
        #[cxx_name = "removeHistory"]
        fn remove_history(self: Pin<&mut Self>, key: QString);

        #[qinvokable]
        #[cxx_name = "hideHomeSubject"]
        fn hide_home_subject(self: Pin<&mut Self>, subject_id: i32);

        #[qinvokable]
        #[cxx_name = "unhideHomeSubject"]
        fn unhide_home_subject(self: Pin<&mut Self>, subject_id: i32);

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

        /// 拖动倍速滑块时只改当前会话，不写设置。
        #[qinvokable]
        #[cxx_name = "previewSpeed"]
        fn preview_speed(self: &Self, speed: f64);

        /// 当前音轨 / 字幕轨：JSON 数组，每项 `{ id, kind, label, lang, selected }`。
        #[qinvokable]
        #[cxx_name = "tracksJson"]
        fn tracks_json(self: &Self) -> QString;

        /// 当前章节：JSON 数组，每项 `{ time, title }`。
        #[qinvokable]
        #[cxx_name = "chaptersJson"]
        fn chapters_json(self: &Self) -> QString;

        /// 切换音轨 / 字幕轨；`id < 0` 表示关闭字幕。
        #[qinvokable]
        #[cxx_name = "selectTrack"]
        fn select_track(self: &Self, kind: QString, id: i32);

        #[qinvokable]
        #[cxx_name = "setSubtitleFontSize"]
        fn set_subtitle_font_size(self: Pin<&mut Self>, value: i32);

        #[qinvokable]
        #[cxx_name = "setSubtitlePosition"]
        fn set_subtitle_position(self: Pin<&mut Self>, value: i32);

        #[qinvokable]
        #[cxx_name = "setSubtitleColor"]
        fn set_subtitle_color(self: Pin<&mut Self>, value: QString);

        #[qinvokable]
        #[cxx_name = "setSubtitleOutlineSize"]
        fn set_subtitle_outline_size(self: Pin<&mut Self>, value: i32);

        #[qinvokable]
        #[cxx_name = "setSubtitleOutlineColor"]
        fn set_subtitle_outline_color(self: Pin<&mut Self>, value: QString);

        #[qinvokable]
        #[cxx_name = "setAudioLang"]
        fn set_audio_lang(self: Pin<&mut Self>, value: QString);

        #[qinvokable]
        #[cxx_name = "setSubLang"]
        fn set_sub_lang(self: Pin<&mut Self>, value: QString);

        #[qinvokable]
        #[cxx_name = "setAnime4k"]
        fn set_anime4k(self: Pin<&mut Self>, mode: i32);

        #[qinvokable]
        #[cxx_name = "setAutoMarkWatched"]
        fn set_auto_mark_watched(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setLocalWatchUncollected"]
        fn set_local_watch_uncollected(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setAutoPlayNext"]
        fn set_auto_play_next(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setEpisodeGrid"]
        fn set_episode_grid(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setPikPakEnabled"]
        fn set_pikpak_enabled(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setShowNsfw"]
        fn set_show_nsfw(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setNsfwBlur"]
        fn set_nsfw_blur(self: Pin<&mut Self>, enabled: bool);

        #[qinvokable]
        #[cxx_name = "setDownloadLimitKbps"]
        fn set_download_limit_kbps(self: Pin<&mut Self>, kbps: i32);

        #[qinvokable]
        #[cxx_name = "setUploadLimitKbps"]
        fn set_upload_limit_kbps(self: Pin<&mut Self>, kbps: i32);

        #[qinvokable]
        #[cxx_name = "setBtPeerBlacklist"]
        fn set_bt_peer_blacklist(self: Pin<&mut Self>, value: QString);

        #[qinvokable]
        #[cxx_name = "stop"]
        fn stop(self: Pin<&mut Self>);

        /// 把当前 BT 播放会话转成后台下载任务，然后停止播放。
        #[qinvokable]
        #[cxx_name = "backgroundDownload"]
        fn background_download(self: Pin<&mut Self>);

        /// 退出播放器时调用：未完成的 BT 播放自动转后台下载，然后停止播放。
        #[qinvokable]
        #[cxx_name = "stopKeepDownloading"]
        fn stop_keep_downloading(self: Pin<&mut Self>);

        /// 释放 Qt Quick 图片缓存中已不再被引用或显示的图片。
        #[qinvokable]
        #[cxx_name = "purgeImageCache"]
        fn purge_image_cache(self: &Self);

        /// 在空闲时触发 QML GC 并裁剪堆内存；不要放在点击/转场路径上。
        #[qinvokable]
        #[cxx_name = "trimMemory"]
        fn trim_memory(self: &Self);

        /// 从下载页打开一条已完成/部分完成的资源；仍走 BT 本地缓存。
        #[qinvokable]
        #[cxx_name = "playDownload"]
        fn play_download(self: Pin<&mut Self>, id: QString);

        /// 直接播放本地缓存扫描出来的资源；来源可以是历史里的种子地址。
        #[qinvokable]
        #[cxx_name = "playCached"]
        fn play_cached(
            self: Pin<&mut Self>,
            source: QString,
            episode: f64,
            title: QString,
            subject_id: i32,
            subject_title: QString,
            episode_label: QString,
            cover: QString,
        );

        #[qinvokable]
        #[cxx_name = "chooseBtFile"]
        fn choose_bt_file(self: Pin<&mut Self>, index: i32);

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
    file_name: QString,
    playing: bool,
    paused: bool,
    position: f64,
    duration: f64,
    buffering: bool,
    cache_ranges_json: QString,
    /// 当前播放的文件已经完整落盘，缓存条直接画满。
    local_cache_complete: bool,
    /// BT 边下边播时，磁盘上真实已有数据的区间（按文件字节归一化）。
    local_cache_ranges_json: QString,
    /// 磁盘区间后台扫描；GUI tick 只做非阻塞调度与取结果。
    cache_scan: CacheRangeScanner,
    has_video: bool,
    error: QString,
    volume: i32,
    muted: bool,
    speed: f64,
    sub_font_size: i32,
    sub_position: i32,
    sub_color: QString,
    sub_outline_size: i32,
    sub_outline_color: QString,
    audio_lang: QString,
    sub_lang: QString,
    anime4k: i32,
    /// 自动档位当前实际生效的档位下标；`-1` 表示当前没有会话 / 尚未判定。
    anime4k_effective: i32,
    /// 自动档位降档原因（手动档位为空）。
    anime4k_reason: QString,
    auto_mark_watched: bool,
    local_watch_uncollected: bool,
    auto_play_next: bool,
    episode_grid: bool,
    pikpak_enabled: bool,
    show_nsfw: bool,
    nsfw_blur: bool,
    download_limit_kbps: i32,
    upload_limit_kbps: i32,
    bt_peer_blacklist: QString,
    ended: bool,
    bt_active: bool,
    bt_progress: f64,
    bt_status: QString,
    bt_picker_json: QString,
    bt_picker_hint: f64,
    bt_picker_visible: bool,
    bt: Option<BtSession>,
    bt_events: Arc<Mutex<Vec<BtEvent>>>,
    bt_tags: Vec<String>,
    bt_subtitle_slot: Option<SubtitleSlot>,
    bt_speed: u64,
    bt_upload_speed: u64,
    /// 当前会话最近一次观测到的 BT 已下载字节数，用于判断准备阶段是否仍有进展。
    bt_downloaded_bytes: u64,
    /// 当前 BT 会话的 peer 数；有 peer 时准备阶段不因等待数据而自动换源。
    bt_peers: u32,
    /// 最近一次 BT 下载有进展或仍连着 peer 的时间。
    bt_last_progress_at: Option<Instant>,
    bt_note: String,
    resolving: bool,
    resolve_status: QString,
    resolve_deadline: Option<Instant>,
    pikpak_events: Arc<Mutex<Vec<PlaybackEvent>>>,
    pikpak_generation: u64,
    /// 当前 PikPak 播放的本地多连接串流；换源/停止时随手丢掉。
    pikpak_proxy: Option<RangeProxy>,
    playback_source: String,
    playback_stage: QString,
    context_subject_id: i32,
    context_episode: f64,
    context_source_episode: i32,
    context_episode_type: i32,
    context_episode_id: i32,
    context_episode_label: QString,
    resource_name: QString,
    continue_json: QString,
    home_hidden_json: QString,
    home_hidden: crate::home_hidden::HomeHiddenStore,
    can_try_next_source: bool,
    sources_json: QString,
    auto_exhausted: bool,
    auto_plan: Option<AutoPlan>,
    auto_probe_generation: u64,
    history: HistoryStore,
    prefs: PlayerPrefsStore,
    prefs_dirty: bool,
    prefs_saved_at: Instant,
    current: Option<PlaybackContext>,
    /// 已经通知过“看完”的剧集 key，避免同一集重复请求。
    watched_key: String,
    /// 已经通知过“自然播完”的剧集 key。
    ended_key: String,
    events: Arc<Mutex<Vec<(u64, StartEvent)>>>,
    embed_generation: u64,
    stream_events: Arc<Mutex<Vec<StreamResolveEvent>>>,
    stream_resolving: bool,
    stream_deadline: Option<Instant>,
    /// 流媒体 / BT 已启动 mpv，但尚未收到 Ready；加载层保持“准备播放”。
    preparing: bool,
    stream_observation: Option<StreamObservation>,
    /// 上一次同步给下载管理器的前台 BT 上传状态，避免每个 tick 都抢全局锁。
    foreground_synced: ForegroundTransfers,
    next_cache_ranges_at: Instant,
    initial_path: String,
}

#[derive(Debug)]
struct StreamObservation {
    subject_id: i32,
    source_ref: String,
    channel: String,
    resolution: String,
    played_seconds: f64,
    sample_seconds: f64,
    bitrate_integral: f64,
    last_tick: Instant,
    next_track_probe_at: Instant,
}

struct StreamResolveEvent {
    generation: u64,
    result: Result<StreamTarget, String>,
}

impl Default for PlayerRust {
    fn default() -> Self {
        let history = HistoryStore::new();
        let prefs = PlayerPrefsStore::new();
        let saved = prefs.prefs().clone();
        if let Ok(mut manager) = downloads::service().lock() {
            manager.set_history(history.entries());
            manager.set_download_limit_bps(kbps_to_bps(saved.download_limit_kbps));
            manager.set_upload_limit_bps(kbps_to_bps(saved.upload_limit_kbps));
        }
        mocchi_bt::set_peer_blacklist(&saved.bt_peer_blacklist);
        crate::settings::set_show_nsfw(saved.show_nsfw);
        let continue_json = history_json(&history);
        let home_hidden = crate::home_hidden::HomeHiddenStore::new();
        Self {
            status: QString::from("打开一个本地视频开始"),
            title: QString::default(),
            file_name: QString::default(),
            playing: false,
            paused: false,
            position: 0.0,
            duration: 0.0,
            buffering: false,
            cache_ranges_json: QString::from("[]"),
            local_cache_complete: false,
            local_cache_ranges_json: QString::from("[]"),
            cache_scan: CacheRangeScanner::new(Duration::from_secs(1)),
            has_video: false,
            error: QString::default(),
            volume: saved.volume,
            muted: saved.muted,
            speed: saved.speed,
            sub_font_size: saved.sub_font_size,
            sub_position: saved.sub_pos,
            sub_color: QString::from(saved.sub_color.as_str()),
            sub_outline_size: saved.sub_outline_size,
            sub_outline_color: QString::from(saved.sub_outline_color.as_str()),
            audio_lang: QString::from(saved.audio_lang.as_str()),
            sub_lang: QString::from(saved.sub_lang.as_str()),
            anime4k: saved.anime4k.index(),
            anime4k_effective: -1,
            anime4k_reason: QString::default(),
            auto_mark_watched: saved.auto_mark_watched,
            local_watch_uncollected: saved.local_watch_uncollected,
            auto_play_next: saved.auto_play_next,
            episode_grid: saved.episode_grid,
            pikpak_enabled: saved.pikpak_enabled,
            show_nsfw: saved.show_nsfw,
            nsfw_blur: saved.nsfw_blur,
            download_limit_kbps: saved.download_limit_kbps,
            upload_limit_kbps: saved.upload_limit_kbps,
            bt_peer_blacklist: QString::from(saved.bt_peer_blacklist.as_str()),
            ended: false,
            bt_active: false,
            bt_progress: 0.0,
            bt_status: QString::default(),
            bt_picker_json: QString::default(),
            bt_picker_hint: 0.0,
            bt_picker_visible: false,
            bt: None,
            bt_events: Arc::new(Mutex::new(Vec::new())),
            bt_tags: mocchi_bt::default_subtitle_tags(),
            bt_subtitle_slot: None,
            bt_speed: 0,
            bt_upload_speed: 0,
            bt_downloaded_bytes: 0,
            bt_peers: 0,
            bt_last_progress_at: None,
            bt_note: String::new(),
            resolving: false,
            resolve_status: QString::default(),
            resolve_deadline: None,
            pikpak_events: worker::service().playback_events(),
            pikpak_generation: 0,
            pikpak_proxy: None,
            playback_source: String::new(),
            playback_stage: QString::default(),
            context_subject_id: 0,
            context_episode: 0.0,
            context_source_episode: 0,
            context_episode_type: 0,
            context_episode_id: 0,
            context_episode_label: QString::default(),
            resource_name: QString::default(),
            continue_json,
            home_hidden_json: QString::from(home_hidden.json().as_str()),
            home_hidden,
            can_try_next_source: false,
            sources_json: QString::from("[]"),
            auto_exhausted: false,
            auto_plan: None,
            auto_probe_generation: 0,
            history,
            prefs,
            prefs_dirty: false,
            prefs_saved_at: Instant::now(),
            current: None,
            watched_key: String::new(),
            ended_key: String::new(),
            events: Arc::new(Mutex::new(Vec::new())),
            embed_generation: 0,
            stream_events: Arc::new(Mutex::new(Vec::new())),
            stream_resolving: false,
            stream_deadline: None,
            preparing: false,
            stream_observation: None,
            foreground_synced: ForegroundTransfers::default(),
            next_cache_ranges_at: Instant::now(),
            initial_path: std::env::args().nth(1).unwrap_or_default(),
        }
    }
}

#[derive(Debug, Clone)]
struct PlaybackContext {
    meta: PlaybackMeta,
}

struct BtDownloadTransfer {
    session: BtSession,
    events: Arc<Mutex<Vec<BtEvent>>>,
    draft: DownloadDraft,
}

/// 一次新播放会话里与来源无关的 QML 可见状态。
struct SessionStart {
    status: &'static str,
    playback_source: &'static str,
    has_video: bool,
    local_cache_complete: bool,
    file_name: String,
}

impl PlaybackContext {
    #[allow(clippy::too_many_arguments)]
    fn new(
        source: String,
        title: String,
        subject_id: i32,
        episode: f64,
        episode_type: i32,
        episode_id: i32,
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
            source_episode: None,
            episode_type,
            episode_id,
            title,
            subject_title,
            episode_label,
            cover,
            source,
            resource_title: String::new(),
            source_kind: None,
            subtitle,
        };
        Self { meta }
    }

    fn from_history(item: &crate::history::HistoryItem) -> Self {
        let mut meta = item.media.clone();
        meta.source_kind = Some(item.source_kind());
        Self { meta }
    }

    fn key(&self) -> String {
        self.meta.key()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AutoPhase {
    /// 正在探测前两条候选的 PikPak 缓存。
    Probing,
    /// 已选定一条，正在等 PikPak / BT 出流。
    Starting,
    /// 已经开始播放；之后的失败不再静默换源。
    Playing,
    /// 自动尝试结束，但保留候选供手动换源。
    Stopped,
}

#[derive(Debug, Clone)]
struct AutoPlan {
    base: PlaybackContext,
    candidates: Vec<PlannedSource>,
    /// 参与 PikPak 探测的候选下标，最多两条。
    probe_indices: Vec<usize>,
    index: usize,
    phase: AutoPhase,
    probe_deadline: Option<Instant>,
    stage_deadline: Option<Instant>,
    /// 只加载候选给界面预览，还没有真正开始播放。
    preview: bool,
    /// 自动失败后是否继续尝试其他候选；手动点选后关闭。
    auto_select: bool,
    /// 搜索仍在进行；当前候选耗尽时先等待后续结果而不是直接停止。
    search_pending: bool,
    tried_keys: HashSet<String>,
    /// 本次播放中已经播放失败的流媒体候选；仅用于当前播放会话。
    failed_keys: HashSet<String>,
    current_key: Option<String>,
}

/// `tick` 各阶段汇总出的跨阶段动作，统一在借用结束后处理。
#[derive(Default)]
struct TickEffects {
    fallback: Option<(String, PlaybackContext, Option<String>)>,
    auto_advance: Option<String>,
    auto_start: Option<usize>,
    watched: Vec<PlaybackMeta>,
    ended: Vec<PlaybackMeta>,
}

/// `tick` 中每类可见字段的变化，用来选择对应的 qsignal，避免高频进度
/// 刷新触发通用 `changed` 绑定。
#[derive(Default, Clone, Copy)]
struct TickChange {
    /// 通用状态字段变化，对应 `changed`。
    general: bool,
    /// position / duration 变化，对应 `progressChanged`。
    progress: bool,
    /// btProgress / btStatus / cacheRangesJson 变化，对应 `transferChanged`。
    transfer: bool,
}

impl TickChange {
    fn general() -> Self {
        Self {
            general: true,
            ..Self::default()
        }
    }

    fn merge(&mut self, other: Self) {
        self.general |= other.general;
        self.progress |= other.progress;
        self.transfer |= other.transfer;
    }
}

fn normal_title(title: QString) -> String {
    let title = title.to_string();
    if title.trim().is_empty() {
        "磁力播放".to_owned()
    } else {
        title
    }
}

fn planned_source_title(candidate: &PlannedSource) -> String {
    let title = candidate.title.trim();
    if title.is_empty() {
        candidate.label.clone()
    } else {
        title.to_owned()
    }
}

/// 候选资源在本地已有完整 BT 缓存时直接走本地，省掉一次 PikPak 取链。
///
/// 只读缓存的元数据和目标文件已落盘的数据区，不联网。点集、自动回退和
/// 手动换源都走这里，行为和续播保持同一套判断。
fn has_complete_cache(source: &str, episode: Option<u32>) -> bool {
    local_cache(&BtConfig::from_env(), source, episode).is_complete()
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

fn spawn_stream_resolve(
    generation: u64,
    stream: StreamRelease,
    events: &Arc<Mutex<Vec<StreamResolveEvent>>>,
) {
    let queue = Arc::clone(events);
    let spawned = std::thread::Builder::new()
        .name("mocchi-stream-resolve".to_owned())
        .spawn(move || {
            let result = crate::stream_registry::resolve_registered_stream(&stream)
                .map_err(|error| error.message());
            if let Ok(mut queue) = queue.lock() {
                queue.push(StreamResolveEvent { generation, result });
            }
        });
    if let Err(error) = spawned {
        if let Ok(mut queue) = events.lock() {
            queue.push(StreamResolveEvent {
                generation,
                result: Err(format!("无法启动流媒体解析线程：{error}")),
            });
        }
    }
}

fn push_bt_event(events: &Arc<Mutex<Vec<BtEvent>>>, event: BtEvent) {
    if let Ok(mut queue) = events.lock() {
        queue.push(event);
    }
}

/// 后台执行一次磁盘区间扫描；结果通过 `CacheScanJob::slot` 回投 GUI。
fn spawn_cache_range_scan(
    job: CacheScanJob,
    source: String,
    episode: Option<u32>,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("mocchi-cache-ranges".to_owned())
        .spawn(move || {
            let ranges = cached_ranges(&BtConfig::from_env(), &source, episode);
            let mut slot = job
                .slot
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *slot = Some(ranges);
        })
        .map(|_| ())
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

fn update_foreground_transfers(foreground: ForegroundTransfers) {
    if let Ok(mut manager) = downloads::service().lock() {
        manager.set_foreground_transfers(foreground);
    }
}

fn bt_status_text(bytes_per_second: u64, note: &str) -> String {
    let mut text = String::new();
    if bytes_per_second > 0 {
        text.push_str(&speed_text(bytes_per_second));
    }
    if !note.is_empty() {
        if !text.is_empty() {
            text.push_str(" · ");
        }
        text.push_str(note);
    }
    text
}

fn bt_seed_status_text(upload_bytes_per_second: u64) -> String {
    if upload_bytes_per_second > 0 {
        format!("BT 做种中 · {}", speed_text(upload_bytes_per_second))
    } else {
        String::from("BT 做种中 · 等待上传")
    }
}

fn history_json(history: &HistoryStore) -> QString {
    QString::from(history.active_json().as_str())
}

fn subtitle_style(rust: &PlayerRust) -> embed::SubtitleStyle {
    let color = rust.sub_color.to_string();
    let outline_color = rust.sub_outline_color.to_string();
    embed::SubtitleStyle::new(
        rust.sub_font_size,
        rust.sub_position,
        &color,
        rust.sub_outline_size,
        &outline_color,
    )
}

impl PlayerRust {
    /// 初始化一次新会话的可见状态，并推进 mpv 事件代次。
    fn begin_session(&mut self, mut context: PlaybackContext, start: SessionStart) -> u64 {
        self.finish_stream_observation();
        if context.meta.resource_title.trim().is_empty() {
            context.meta.resource_title = resource_display_name(&context.meta.source);
        }
        let resource_name = context.meta.resource_title.trim().to_owned();
        let meta = context.meta.clone();
        self.cache_scan.reset(Instant::now());
        self.local_cache_ranges_json = QString::from("[]");
        self.next_cache_ranges_at = Instant::now();
        self.embed_generation = self.embed_generation.wrapping_add(1);
        self.current = Some(context);
        self.title = QString::from(meta.title.as_str());
        self.file_name = QString::from(start.file_name.as_str());
        self.context_subject_id = meta.subject_id;
        self.context_episode = meta.episode;
        self.context_source_episode = meta.source_number().unwrap_or(0) as i32;
        self.context_episode_type = meta.episode_type;
        self.context_episode_id = meta.episode_id;
        self.context_episode_label = QString::from(meta.episode_label.as_str());
        self.resource_name = QString::from(resource_name.as_str());
        self.playback_source = start.playback_source.to_owned();
        self.playback_stage = match meta.source_kind() {
            SourceKind::Stream => QString::from("stream"),
            SourceKind::Magnet | SourceKind::Torrent | SourceKind::PikPak => QString::from("bt"),
            SourceKind::Local => QString::default(),
        };
        self.local_cache_complete = start.local_cache_complete;
        self.playing = false;
        self.paused = false;
        self.position = 0.0;
        self.duration = 0.0;
        self.buffering = true;
        self.has_video = start.has_video;
        self.ended = false;
        self.error = QString::default();
        self.bt_active = false;
        self.bt_progress = 0.0;
        self.bt_downloaded_bytes = 0;
        self.bt_peers = 0;
        self.bt_last_progress_at = None;
        self.bt_upload_speed = 0;
        self.bt_status = QString::default();
        self.bt_picker_json = QString::default();
        self.bt_picker_hint = 0.0;
        self.bt_picker_visible = false;
        self.status = QString::from(start.status);
        self.stream_resolving = false;
        self.stream_deadline = None;
        self.preparing = false;
        self.stream_observation =
            mocchi_source::decode_stream_uri(&meta.source).and_then(|stream| {
                let source_ref = stream.source_ref.trim().to_owned();
                if source_ref.is_empty() {
                    return None;
                }
                Some(StreamObservation {
                    subject_id: meta.subject_id,
                    source_ref,
                    channel: stream.channel.trim().to_owned(),
                    resolution: stream.resolution.trim().to_owned(),
                    played_seconds: 0.0,
                    sample_seconds: 0.0,
                    bitrate_integral: 0.0,
                    last_tick: Instant::now(),
                    next_track_probe_at: Instant::now(),
                })
            });
        self.embed_generation
    }

    fn observe_stream_playback(&mut self) {
        let now = Instant::now();
        let Some(observation) = self.stream_observation.as_mut() else {
            return;
        };
        let elapsed = now
            .duration_since(observation.last_tick)
            .as_secs_f64()
            .clamp(0.0, 1.0);
        observation.last_tick = now;
        if !self.has_video || !self.playing || self.paused || self.buffering {
            return;
        }
        observation.played_seconds += elapsed;
        if let Some(bitrate_kbps) = embed::video_bitrate_kbps() {
            observation.sample_seconds += elapsed;
            observation.bitrate_integral += bitrate_kbps * elapsed;
        }
        if now >= observation.next_track_probe_at {
            observation.next_track_probe_at = now + STREAM_TRACK_PROBE_INTERVAL;
            if let Some(resolution) = embed::tracks()
                .into_iter()
                .find(|track| track.kind == embed::TrackKind::Video && track.selected)
                .and_then(|track| track.resolution)
            {
                observation.resolution = resolution;
            }
        }
    }

    fn finish_stream_observation(&mut self) {
        let Some(observation) = self.stream_observation.take() else {
            return;
        };
        if observation.played_seconds < STREAM_SCORE_MIN_PLAYED_SECONDS
            || observation.sample_seconds < STREAM_SCORE_MIN_SAMPLE_SECONDS
        {
            return;
        }
        let bitrate_kbps = observation.bitrate_integral / observation.sample_seconds;
        let mut store = StreamScoreStore::new();
        if let Err(error) = store.record(
            observation.subject_id,
            &observation.source_ref,
            &observation.channel,
            bitrate_kbps,
            &observation.resolution,
        ) {
            eprintln!("[mocchi] 写入流媒体码率样本失败：{error}");
        }
    }

    fn record_current_stream_failure(&mut self) {
        let route = self
            .stream_observation
            .take()
            .map(|observation| {
                (
                    observation.subject_id,
                    observation.source_ref,
                    observation.channel,
                )
            })
            .or_else(|| {
                self.current.as_ref().and_then(|context| {
                    mocchi_source::decode_stream_uri(&context.meta.source).and_then(|stream| {
                        let source_ref = stream.source_ref.trim().to_owned();
                        (!source_ref.is_empty()).then(|| {
                            (
                                context.meta.subject_id,
                                source_ref,
                                stream.channel.trim().to_owned(),
                            )
                        })
                    })
                })
            });
        let Some((subject_id, source_ref, channel)) = route else {
            return;
        };
        let mut store = StreamScoreStore::new();
        if let Err(error) = store.record_failure(subject_id, &source_ref, &channel) {
            eprintln!("[mocchi] 写入流媒体失败样本失败：{error}");
        }
    }

    fn save_prefs(&mut self) {
        let prefs = PlayerPrefs {
            volume: self.volume,
            muted: self.muted,
            speed: self.speed,
            anime4k: embed::Anime4kMode::from_index(self.anime4k),
            auto_mark_watched: self.auto_mark_watched,
            local_watch_uncollected: self.local_watch_uncollected,
            auto_play_next: self.auto_play_next,
            episode_grid: self.episode_grid,
            pikpak_enabled: self.pikpak_enabled,
            show_nsfw: self.show_nsfw,
            nsfw_blur: self.nsfw_blur,
            download_limit_kbps: self.download_limit_kbps,
            upload_limit_kbps: self.upload_limit_kbps,
            bt_peer_blacklist: self.bt_peer_blacklist.to_string(),
            sub_font_size: self.sub_font_size,
            sub_pos: self.sub_position,
            sub_color: self.sub_color.to_string(),
            sub_outline_size: self.sub_outline_size,
            sub_outline_color: self.sub_outline_color.to_string(),
            audio_lang: PreferredLanguage::parse(&self.audio_lang.to_string()),
            sub_lang: PreferredLanguage::parse(&self.sub_lang.to_string()),
        };
        if let Err(error) = self.prefs.save(prefs) {
            eprintln!("[mocchi] 写入播放器设置失败：{error}");
        }
        self.prefs_dirty = false;
        self.prefs_saved_at = Instant::now();
    }

    fn foreground_transfers(&self) -> ForegroundTransfers {
        ForegroundTransfers {
            bt_upload: self.bt_active && self.bt.is_some(),
            bt_upload_bytes_per_second: self.bt_upload_speed,
        }
    }

    fn record_progress(&mut self, position: u64, duration: u64, completed: bool) -> bool {
        if self.is_short_stream_video(duration as f64) {
            return false;
        }
        let Some(meta) = self.current.as_ref().map(|context| context.meta.clone()) else {
            return false;
        };
        if !self.history.record(&meta, position, duration, completed) {
            return false;
        }
        self.continue_json = history_json(&self.history);
        self.sync_downloads_history();
        true
    }

    fn is_short_stream_video(&self, duration: f64) -> bool {
        self.playback_source == "流媒体"
            && duration.is_finite()
            && duration > 0.0
            && duration < MIN_PLAUSIBLE_STREAM_DURATION
    }

    /// 短流媒体通常是站点返回的错误提示/占位视频，不能当正片记录或连播。
    fn reject_short_stream(&mut self, duration: f64, effects: &mut TickEffects) -> bool {
        if !self.is_short_stream_video(duration) {
            return false;
        }
        let seconds = duration.round().max(0.0) as u64;
        let reason = format!("流媒体片源异常（视频仅 {seconds} 秒）");
        eprintln!("[mocchi] {reason}，跳过该候选");
        self.record_current_stream_failure();
        embed::stop();
        // 让当前批次中旧会话剩下的 Progress / Stopped 事件全部失效。
        self.embed_generation = self.embed_generation.wrapping_add(1);
        if let Some(session) = self.bt.take() {
            session.stop();
        }
        self.playing = false;
        self.paused = false;
        self.buffering = false;
        self.has_video = false;
        self.preparing = false;
        self.ended = false;
        self.position = 0.0;
        self.duration = 0.0;
        self.bt_active = false;
        self.bt_picker_json = QString::default();
        self.bt_picker_hint = 0.0;
        self.bt_picker_visible = false;
        self.current = None;
        self.pikpak_proxy.take();
        self.playback_source.clear();
        self.error = QString::from(reason.as_str());
        self.mark_current_stream_failed();
        let can_advance = self.auto_plan.as_mut().is_some_and(|plan| {
            if plan.preview {
                return false;
            }
            match plan.phase {
                AutoPhase::Starting | AutoPhase::Playing => {
                    plan.phase = AutoPhase::Starting;
                    plan.stage_deadline = None;
                    true
                }
                _ => false,
            }
        });
        if can_advance {
            effects.auto_advance = Some(reason);
            self.status = QString::from("流媒体片源异常，正在尝试下一个资源…");
        } else {
            self.status = QString::from("流媒体片源异常");
        }
        true
    }

    fn sync_downloads_history(&self) {
        let mut manager = downloads::service()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        manager.set_history(self.history.entries());
    }

    /// 记录当前进度；达到完成条件时返回对应剧集，供调用方在借用结束后通知 QML。
    fn flush_progress(&mut self, completed: bool) -> Option<PlaybackMeta> {
        if !self.has_video {
            return None;
        }
        if self.is_short_stream_video(self.duration) {
            return None;
        }
        let duration = self.duration.max(0.0).floor() as u64;
        if duration == 0 {
            return None;
        }
        let last_second = duration.saturating_sub(1);
        let position = (self.position.max(0.0).floor() as u64).min(last_second);
        let finished = completed || is_finished(position, duration);
        let meta = self.current.as_ref().map(|context| context.meta.clone())?;
        self.record_progress(position, duration, finished);
        finished.then_some(meta)
    }

    fn cancel_pikpak(&mut self) {
        worker::service().cancel_playback();
        self.pikpak_generation = 0;
        self.resolving = false;
        self.resolve_status = QString::default();
        self.resolve_deadline = None;
        self.stream_resolving = false;
        self.stream_deadline = None;
    }

    fn clear_auto(&mut self) {
        self.auto_plan = None;
        self.auto_probe_generation = 0;
        self.can_try_next_source = false;
        self.sources_json = QString::from("[]");
        self.auto_exhausted = false;
    }

    /// 标记当前播放候选为失败的流媒体源，供界面标灰并阻止再次选择。
    ///
    /// 失败记录只保存在当前 `AutoPlan` 中：切换剧集或重新选择播放会重建计划，
    /// 不会影响之后的播放。
    fn mark_current_stream_failed(&mut self) -> bool {
        let inserted = {
            let Some(plan) = self.auto_plan.as_mut() else {
                return false;
            };
            let Some(key) = plan.current_key.clone() else {
                return false;
            };
            let is_stream = plan.candidates.iter().any(|candidate| {
                candidate.key == key && mocchi_source::is_stream_uri(&candidate.source)
            });
            if !is_stream {
                return false;
            }
            plan.failed_keys.insert(key)
        };
        if inserted {
            self.refresh_auto_props();
        }
        inserted
    }

    fn refresh_auto_props(&mut self) {
        let Some(plan) = self.auto_plan.as_ref() else {
            self.can_try_next_source = false;
            self.sources_json = QString::from("[]");
            return;
        };
        // 预览态还没开始播，用当前实际播放的源标记勾选；其余情况按计划下标标记。
        let playing_source = if plan.preview {
            self.current
                .as_ref()
                .map(|context| context.meta.source.clone())
        } else {
            None
        };
        self.can_try_next_source = plan
            .candidates
            .iter()
            .enumerate()
            .skip(plan.index.saturating_add(1))
            .any(|(_, candidate)| !plan.failed_keys.contains(&candidate.key));
        let items = plan
            .candidates
            .iter()
            .enumerate()
            .map(|(index, candidate)| {
                let failed = plan.failed_keys.contains(&candidate.key);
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
                    "active": if plan.preview {
                        playing_source.as_deref() == Some(candidate.source.as_str())
                    } else {
                        index == plan.index
                    },
                    "failed": failed,
                })
            })
            .collect::<Vec<_>>();
        let text = serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_owned());
        self.sources_json = QString::from(text.as_str());
    }

    /// 应用 BT 线程回投的事件；返回 QML 可见字段的变化分类。
    fn apply_bt_events(
        &mut self,
        bt_events: Vec<BtEvent>,
        effects: &mut TickEffects,
    ) -> TickChange {
        let mut change = TickChange::default();
        for event in bt_events {
            match event {
                BtEvent::Resolving => {
                    self.bt_status = QString::from(
                        if self.bt_note.is_empty() {
                            "正在获取种子信息…".to_owned()
                        } else {
                            format!("正在获取种子信息… · {}", self.bt_note)
                        }
                        .as_str(),
                    );
                    change.transfer = true;
                }
                BtEvent::Candidates {
                    videos,
                    episode_hint,
                } => {
                    let payload = videos
                        .iter()
                        .map(|video| {
                            serde_json::json!({
                                "index": video.index,
                                "name": video
                                    .path
                                    .file_name()
                                    .map(|name| name.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| {
                                        video.path.to_string_lossy().into_owned()
                                    }),
                                "episode": video.episode,
                                "bytes": video.len,
                            })
                        })
                        .collect::<Vec<_>>();
                    self.bt_picker_json = QString::from(
                        serde_json::to_string(&payload)
                            .unwrap_or_else(|_| "[]".to_owned())
                            .as_str(),
                    );
                    let auto = self
                        .auto_plan
                        .as_ref()
                        .is_some_and(|plan| plan.phase == AutoPhase::Starting);
                    if auto {
                        let chosen = episode_hint.and_then(|hint| {
                            videos
                                .iter()
                                .filter(|video| video.episode == Some(hint))
                                .max_by_key(|video| video.len)
                                .map(|video| video.index)
                        });
                        if let Some(index) = chosen {
                            if self
                                .bt
                                .as_ref()
                                .is_some_and(|session| session.choose_file(index).is_ok())
                            {
                                self.bt_picker_json = QString::default();
                                self.bt_picker_hint = 0.0;
                                self.bt_picker_visible = false;
                                self.bt_status = QString::from("正在准备所选视频…");
                                self.error = QString::default();
                                if let Some(plan) = self.auto_plan.as_mut() {
                                    plan.stage_deadline =
                                        Some(Instant::now() + AUTO_BT_METADATA_TIMEOUT);
                                }
                                change.general = true;
                                continue;
                            }
                        }
                        effects.auto_advance = Some(String::from("这个资源里没有找到当前集"));
                        change.general = true;
                        continue;
                    }
                    self.bt_picker_hint = episode_hint.map(f64::from).unwrap_or(0.0);
                    self.bt_picker_visible = true;
                    self.bt_status = QString::from(
                        if self.bt_note.is_empty() {
                            "请选择要播放的集数".to_owned()
                        } else {
                            format!("请选择要播放的集数 · {}", self.bt_note)
                        }
                        .as_str(),
                    );
                    self.error = QString::default();
                    change.general = true;
                }
                BtEvent::Streaming {
                    url,
                    title,
                    file_name,
                    video_bytes,
                    subtitle_count,
                } => {
                    let display_title = self
                        .current
                        .as_ref()
                        .map(|context| context.meta.title.clone())
                        .filter(|title| !title.trim().is_empty())
                        .unwrap_or_else(|| title.clone());
                    self.file_name = QString::from(file_name.as_str());
                    let late = self
                        .bt_subtitle_slot
                        .clone()
                        .map(|slot| crate::player::subtitles::LateSubtitles { slot });
                    let audio_tags =
                        PreferredLanguage::parse(&self.audio_lang.to_string()).audio_tags();
                    let sub_tags = PreferredLanguage::parse(&self.sub_lang.to_string()).tags();
                    let sub_mpv = sub_tags.mpv_value().unwrap_or_default();
                    let start_events = Arc::clone(&self.events);
                    let mut settings = embed::SessionSettings::new(
                        self.volume,
                        self.muted,
                        self.speed,
                        subtitle_style(self),
                        audio_tags.mpv_value().unwrap_or_default(),
                        sub_mpv,
                        self.bt_tags.clone(),
                    );
                    settings.anime4k = embed::Anime4kMode::from_index(self.anime4k);
                    let resume = self
                        .current
                        .as_ref()
                        .map(|context| context.key())
                        .and_then(|key| self.history.resume_for(&key));
                    let notify = {
                        let events = start_events;
                        let generation = self.embed_generation;
                        move |event| push_event(&events, generation, event)
                    };
                    eprintln!(
                        "[mocchi] BT 已就绪：{}（{} 字节，{} 条字幕）",
                        display_title, video_bytes, subtitle_count
                    );
                    match embed::start(
                        &url,
                        &display_title,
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
                            self.title = QString::from(display_title.as_str());
                            self.has_video = false;
                            self.preparing = true;
                            self.buffering = true;
                            self.ended = false;
                            self.playback_source = "BT".to_owned();
                            self.status = QString::from("正在准备 BT 播放…");
                            self.error = QString::default();
                            self.bt_picker_json = QString::default();
                            self.bt_picker_hint = 0.0;
                            self.bt_picker_visible = false;
                            self.bt_note = if subtitle_count > 0 {
                                format!("{subtitle_count} 条字幕待挂载")
                            } else {
                                String::new()
                            };
                            self.bt_status = QString::from(
                                bt_status_text(self.bt_speed, &self.bt_note).as_str(),
                            );
                            self.bt_peers = 0;
                            self.bt_last_progress_at = Some(Instant::now());
                            if let Some(plan) = self.auto_plan.as_mut() {
                                if plan.phase == AutoPhase::Starting {
                                    plan.stage_deadline =
                                        Some(Instant::now() + AUTO_BT_NO_PEERS_TIMEOUT);
                                }
                            }
                        }
                        Err(reason) => {
                            if let Some(session) = self.bt.take() {
                                session.stop();
                            }
                            self.bt_active = false;
                            self.has_video = false;
                            self.preparing = false;
                            self.buffering = false;
                            self.status = QString::from("BT 播放失败");
                            self.error = QString::from(reason.as_str());
                            self.current = None;
                            if self
                                .auto_plan
                                .as_ref()
                                .is_some_and(|plan| plan.phase == AutoPhase::Starting)
                            {
                                effects.auto_advance = Some(format!("播放器启动失败：{reason}"));
                            }
                        }
                    }
                    change.general = true;
                }
                BtEvent::Downloading { file_name, .. } => {
                    self.file_name = QString::from(file_name.as_str());
                    change.general = true;
                }
                BtEvent::Subtitles { paths, note } => {
                    let count = paths.len();
                    if count > 0 {
                        if let Some(slot) = &self.bt_subtitle_slot {
                            if let Ok(mut guard) = slot.lock() {
                                *guard = Some(SubtitleAssets::from_paths(paths));
                            }
                        }
                    }
                    self.bt_note = match note {
                        Some(note) => note,
                        None if count > 0 => format!("已挂载 {count} 条外挂字幕"),
                        None => String::new(),
                    };
                    self.bt_status =
                        QString::from(bt_status_text(self.bt_speed, &self.bt_note).as_str());
                    change.transfer = true;
                }
                BtEvent::Progress {
                    bytes,
                    total_bytes,
                    bytes_per_second,
                    upload_bytes_per_second,
                    peers,
                    finished,
                    ..
                } => {
                    let now = Instant::now();
                    let advanced = bytes > self.bt_downloaded_bytes || bytes_per_second > 0;
                    self.bt_downloaded_bytes = bytes;
                    self.bt_peers = peers;
                    if advanced || (bytes == 0 && peers > 0) {
                        self.bt_last_progress_at = Some(now);
                    }
                    self.bt_progress = if total_bytes > 0 {
                        (bytes as f64 / total_bytes as f64).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    if finished {
                        self.local_cache_complete = true;
                    }
                    self.bt_speed = bytes_per_second;
                    self.bt_upload_speed = upload_bytes_per_second;
                    let status = if finished {
                        bt_seed_status_text(upload_bytes_per_second)
                    } else {
                        bt_status_text(self.bt_speed, &self.bt_note)
                    };
                    self.bt_status = QString::from(status.as_str());
                    if self.bt_active && self.preparing {
                        let last = self.bt_last_progress_at.unwrap_or(now);
                        let deadline = if bytes > 0 {
                            Some(last + AUTO_BT_STALL_TIMEOUT)
                        } else if peers > 0 {
                            None
                        } else {
                            Some(last + AUTO_BT_NO_PEERS_TIMEOUT)
                        };
                        if let Some(plan) = self.auto_plan.as_mut() {
                            if plan.phase == AutoPhase::Starting {
                                plan.stage_deadline = deadline;
                            }
                        }
                    }
                    change.transfer = true;
                }
                BtEvent::Failed(reason) => {
                    if let Some(session) = self.bt.take() {
                        session.stop();
                    }
                    self.bt_active = false;
                    self.bt_picker_json = QString::default();
                    self.bt_picker_hint = 0.0;
                    self.bt_picker_visible = false;
                    self.status = QString::from("BT 播放失败");
                    self.error = QString::from(reason.as_str());
                    if !self.has_video {
                        if self.preparing {
                            embed::stop();
                            self.embed_generation = self.embed_generation.wrapping_add(1);
                        }
                        self.preparing = false;
                        self.buffering = false;
                        self.current = None;
                        if self
                            .auto_plan
                            .as_ref()
                            .is_some_and(|plan| plan.phase == AutoPhase::Starting)
                        {
                            effects.auto_advance = Some(reason.clone());
                        }
                    }
                    change.general = true;
                }
                BtEvent::Stopped => {
                    if self.bt_active {
                        self.bt_active = false;
                        self.bt_picker_json = QString::default();
                        self.bt_picker_hint = 0.0;
                        self.bt_picker_visible = false;
                        if !self.has_video {
                            if self.preparing {
                                embed::stop();
                                self.embed_generation = self.embed_generation.wrapping_add(1);
                            }
                            self.preparing = false;
                            self.buffering = false;
                            self.current = None;
                        }
                        change.general = true;
                    }
                }
            }
        }
        change
    }

    /// 应用 PikPak 取链线程回投的事件。
    fn apply_pikpak_events(
        &mut self,
        pikpak_events: Vec<PlaybackEvent>,
        effects: &mut TickEffects,
    ) -> bool {
        let mut changed = false;
        for event in pikpak_events {
            match event {
                PlaybackEvent::Probe {
                    generation,
                    logged_in,
                    cached,
                    error,
                } if generation == self.auto_probe_generation => {
                    self.auto_probe_generation = 0;
                    let chosen = {
                        let Some(plan) = self.auto_plan.as_mut() else {
                            continue;
                        };
                        if plan.phase != AutoPhase::Probing {
                            continue;
                        }
                        plan.probe_deadline = None;
                        let chosen = plan
                            .probe_indices
                            .iter()
                            .zip(cached.iter())
                            .find(|(_, cached)| **cached)
                            .map(|(index, _)| *index)
                            .unwrap_or(0);
                        plan.phase = AutoPhase::Starting;
                        chosen
                    };
                    self.resolving = false;
                    self.resolve_status = QString::default();
                    self.status = QString::from(if !logged_in {
                        "未登录 PikPak，使用 BT"
                    } else if cached.iter().any(|cached| *cached) {
                        "PikPak 已有缓存，准备秒开"
                    } else if error.is_some() {
                        "PikPak 缓存探测失败，按普通候选播放"
                    } else {
                        "没有命中 PikPak 缓存，按普通候选播放"
                    });
                    effects.auto_start = Some(chosen);
                    changed = true;
                }
                PlaybackEvent::Stage { generation, text }
                    if generation == self.pikpak_generation =>
                {
                    let text = match self
                        .auto_plan
                        .as_ref()
                        .and_then(|plan| plan.candidates.get(plan.index))
                    {
                        Some(candidate) => {
                            format!("{} · {text}", planned_source_title(candidate))
                        }
                        None => {
                            let name = self
                                .current
                                .as_ref()
                                .map(|context| context.meta.resource_display_name())
                                .unwrap_or_default();
                            if name.is_empty() {
                                text
                            } else {
                                format!("{name} · {text}")
                            }
                        }
                    };
                    self.resolving = true;
                    self.resolve_status = QString::from(text.as_str());
                    let auto = self.auto_plan.is_some();
                    self.resolve_deadline = Some(
                        Instant::now()
                            + if auto {
                                AUTO_PIKPAK_TIMEOUT
                            } else {
                                PIKPAK_RESOLVE_TIMEOUT
                            },
                    );
                    if auto {
                        if let Some(plan) = self.auto_plan.as_mut() {
                            plan.stage_deadline = Some(Instant::now() + AUTO_PIKPAK_TIMEOUT);
                        }
                    }
                    self.status = QString::from(text.as_str());
                    changed = true;
                }
                PlaybackEvent::Ready {
                    generation,
                    urls,
                    label,
                    file_name,
                    size,
                } if generation == self.pikpak_generation => {
                    self.resolving = false;
                    self.resolve_status = QString::default();
                    self.resolve_deadline = None;
                    self.pikpak_generation = 0;
                    let display_title = self
                        .current
                        .as_ref()
                        .map(|context| context.meta.title.clone())
                        .filter(|title| !title.trim().is_empty())
                        .unwrap_or_else(|| file_name.clone());
                    self.file_name = QString::from(file_name.as_str());
                    let resume = self
                        .current
                        .as_ref()
                        .map(|context| context.key())
                        .and_then(|key| self.history.resume_for(&key));
                    let prime = resume.as_ref().is_none_or(|progress| progress.seconds < 2);
                    let audio_tags =
                        PreferredLanguage::parse(&self.audio_lang.to_string()).audio_tags();
                    let sub_tags = PreferredLanguage::parse(&self.sub_lang.to_string()).tags();
                    let mut settings = embed::SessionSettings::new(
                        self.volume,
                        self.muted,
                        self.speed,
                        subtitle_style(self),
                        audio_tags.mpv_value().unwrap_or_default(),
                        sub_tags.mpv_value().unwrap_or_default(),
                        sub_tags.names,
                    );
                    settings.anime4k = embed::Anime4kMode::from_index(self.anime4k);
                    let start_events = Arc::clone(&self.events);
                    let notify = {
                        let events = start_events;
                        let generation = self.embed_generation;
                        move |event| push_event(&events, generation, event)
                    };
                    self.pikpak_proxy.take();
                    self.cache_ranges_json = QString::from("[]");
                    let direct_url = urls.first().cloned().unwrap_or_default();
                    // 播放中所有 CDN 节点都失败时，代理会回调这里刷新直链；
                    // 只换地址，不重启 mpv，也不丢已下载的分块。
                    let relink = self
                        .current
                        .as_ref()
                        .filter(|context| is_magnet(&context.meta.source))
                        .map(|context| {
                            let magnet = context.meta.source.clone();
                            let episode = playback_episode(&context.meta);
                            let relink: Arc<dyn Fn() -> Option<Vec<String>> + Send + Sync> =
                                Arc::new(move || {
                                    worker::service()
                                        .relink(&magnet, episode, Duration::from_secs(20))
                                        .map_err(|error| {
                                            eprintln!("[mocchi] PikPak 刷新直链失败：{error}");
                                            error
                                        })
                                        .ok()
                                });
                            relink
                        });
                    let stream_disabled = std::env::var("MOCHI_PIKPAK_STREAM")
                        .map(|value| {
                            matches!(
                                value.trim().to_ascii_lowercase().as_str(),
                                "off" | "0" | "direct"
                            )
                        })
                        .unwrap_or(false);
                    let play_url = if stream_disabled {
                        eprintln!("[mocchi] MOCHI_PIKPAK_STREAM 已关闭本地多连接串流，使用直链");
                        settings.cache_pause_wait = Some(0.5);
                        direct_url
                    } else {
                        match RangeProxy::start_with_relink(
                            &urls, size, &file_name, prime, relink, None,
                        ) {
                            Ok(proxy) => {
                                let local = proxy.url().to_owned();
                                eprintln!(
                                    "[mocchi] PikPak 本地多连接串流已就绪：{} 字节，{} 个候选节点",
                                    size,
                                    urls.len()
                                );
                                self.pikpak_proxy = Some(proxy);
                                settings.cache_pause_wait = Some(0.5);
                                settings.demuxer_max_bytes = Some(PIKPAK_DEMUXER_MAX_BYTES);
                                settings.demuxer_max_back_bytes =
                                    Some(PIKPAK_DEMUXER_MAX_BACK_BYTES);
                                local
                            }
                            Err(error) => {
                                eprintln!(
                                    "[mocchi] PikPak 本地多连接代理启动失败，改用直链：{error}"
                                );
                                settings.cache_pause_wait = Some(0.5);
                                direct_url
                            }
                        }
                    };
                    eprintln!("[mocchi] PikPak 已就绪：{}（{}）", display_title, label);
                    match embed::start(
                        &play_url,
                        &display_title,
                        Arc::new(Cancel::default()),
                        PlaybackExtras {
                            resume,
                            ..PlaybackExtras::default()
                        },
                        settings,
                        notify,
                    ) {
                        Ok(_) => {
                            self.title = QString::from(display_title.as_str());
                            self.has_video = true;
                            self.buffering = true;
                            self.ended = false;
                            self.playback_source = "PikPak".to_owned();
                            self.local_cache_complete = false;
                            self.status = QString::from("PikPak 播放中");
                            self.error = QString::default();
                        }
                        Err(reason) => {
                            self.pikpak_proxy.take();
                            self.has_video = false;
                            self.buffering = false;
                            self.status = QString::from("PikPak 播放失败");
                            self.error = QString::from(reason.as_str());
                            self.current = None;
                            if self
                                .auto_plan
                                .as_ref()
                                .is_some_and(|plan| plan.phase == AutoPhase::Starting)
                            {
                                effects.auto_advance =
                                    Some(format!("PikPak 播放器启动失败：{reason}"));
                            }
                        }
                    }
                    changed = true;
                }
                PlaybackEvent::Fallback { generation, reason }
                    if generation == self.pikpak_generation =>
                {
                    eprintln!("[mocchi] PikPak 事件：请求回退（{reason:?}）");
                    self.resolving = false;
                    self.resolve_status = QString::default();
                    self.resolve_deadline = None;
                    self.pikpak_generation = 0;
                    self.pikpak_proxy.take();
                    if let Some(context) = self.current.clone() {
                        let source = context.meta.source.clone();
                        self.current = None;
                        self.has_video = false;
                        self.buffering = false;
                        self.status = QString::from("PikPak 不可用，正在回退 BT…");
                        effects.fallback = Some((source, context, reason));
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        changed
    }

    /// 应用 mpv 回投的播放事件。
    fn apply_embed_events(
        &mut self,
        events: Vec<(u64, StartEvent)>,
        effects: &mut TickEffects,
    ) -> bool {
        let mut changed = false;
        for (generation, event) in events {
            if generation != self.embed_generation {
                continue;
            }
            match event {
                StartEvent::Ready { subtitle_note } => {
                    if self.reject_short_stream(self.duration, effects) {
                        changed = true;
                        continue;
                    }
                    self.preparing = false;
                    self.has_video = true;
                    self.playing = true;
                    self.paused = false;
                    self.buffering = false;
                    self.status = QString::from(
                        if self.playback_source.is_empty() {
                            "播放中".to_owned()
                        } else {
                            format!("{} 播放中", self.playback_source)
                        }
                        .as_str(),
                    );
                    if let Some(note) = subtitle_note {
                        self.error = QString::from(note.as_str());
                    }
                    if let Some(plan) = self.auto_plan.as_mut() {
                        plan.phase = AutoPhase::Playing;
                        plan.stage_deadline = None;
                    }
                    self.refresh_auto_props();
                    changed = true;
                }
                StartEvent::Failed(reason) => {
                    self.finish_stream_observation();
                    self.record_current_stream_failure();
                    let auto_start_failed = self
                        .auto_plan
                        .as_ref()
                        .is_some_and(|plan| plan.phase == AutoPhase::Starting);
                    self.mark_current_stream_failed();
                    if let Some(session) = self.bt.take() {
                        session.stop();
                    }
                    self.playing = false;
                    self.paused = false;
                    self.buffering = false;
                    self.has_video = false;
                    self.preparing = false;
                    self.bt_active = false;
                    self.bt_picker_json = QString::default();
                    self.bt_picker_hint = 0.0;
                    self.bt_picker_visible = false;
                    self.current = None;
                    self.pikpak_proxy.take();
                    self.error = QString::from(reason.as_str());
                    self.status = QString::from("播放失败");
                    if auto_start_failed {
                        effects.auto_advance = Some(format!("播放器启动失败：{reason}"));
                    }
                    changed = true;
                }
                StartEvent::Stopped { progress, end } => {
                    self.finish_stream_observation();
                    let observed_duration = progress
                        .map(|progress| progress.duration as f64)
                        .unwrap_or(self.duration);
                    if self.reject_short_stream(observed_duration, effects) {
                        changed = true;
                        continue;
                    }
                    let meta = self.current.as_ref().map(|context| context.meta.clone());
                    let mut finished = false;
                    let mut natural_end = false;
                    if let Some(progress) = progress {
                        finished = is_finished(progress.seconds, progress.duration);
                        natural_end = end == EndReason::Eof && finished;
                        if end == EndReason::Eof && !finished {
                            eprintln!(
                                "[mocchi] 忽略提前 EOF：{} / {} 秒，不标记已看或连播",
                                progress.seconds, progress.duration
                            );
                        }
                        self.record_progress(progress.seconds, progress.duration, finished);
                    } else if end == EndReason::Eof {
                        eprintln!("[mocchi] 忽略没有播放进度的 EOF");
                    }
                    if finished {
                        if let Some(meta) = meta.clone() {
                            effects.watched.push(meta);
                        }
                    }
                    if natural_end {
                        if let Some(meta) = meta {
                            effects.ended.push(meta);
                        }
                    } else if end != EndReason::Stopped {
                        self.record_current_stream_failure();
                    }
                    if let Some(session) = self.bt.take() {
                        session.stop();
                    }
                    self.playing = false;
                    self.paused = false;
                    self.buffering = false;
                    self.has_video = false;
                    self.preparing = false;
                    self.bt_active = false;
                    self.bt_picker_json = QString::default();
                    self.bt_picker_hint = 0.0;
                    self.bt_picker_visible = false;
                    self.ended = natural_end;
                    self.current = None;
                    self.status = QString::from(if natural_end {
                        "播放结束"
                    } else if end == EndReason::Eof {
                        "播放中断：片源提前结束"
                    } else {
                        "已停止"
                    });
                    changed = true;
                }
                StartEvent::Progress { progress } => {
                    if self.reject_short_stream(progress.duration as f64, effects) {
                        changed = true;
                        continue;
                    }
                    let completed = is_finished(progress.seconds, progress.duration);
                    if self.record_progress(progress.seconds, progress.duration, completed) {
                        changed = true;
                    }
                    if completed {
                        if let Some(meta) =
                            self.current.as_ref().map(|context| context.meta.clone())
                        {
                            effects.watched.push(meta);
                        }
                    }
                }
                StartEvent::Cancelled => {
                    if self.preparing {
                        self.preparing = false;
                        changed = true;
                    }
                }
            }
        }

        changed
    }

    /// 应用后台流媒体解析结果；成功后把带请求头的新会话交给内嵌 mpv。
    fn apply_stream_events(
        &mut self,
        events: Vec<StreamResolveEvent>,
        effects: &mut TickEffects,
    ) -> bool {
        let mut changed = false;
        for event in events {
            if event.generation != self.embed_generation || !self.stream_resolving {
                continue;
            }
            self.stream_resolving = false;
            self.stream_deadline = None;
            self.resolving = false;
            self.resolve_status = QString::default();
            self.resolve_deadline = None;
            match event.result {
                Ok(target) => {
                    let title = self
                        .current
                        .as_ref()
                        .map(|context| {
                            let title = context.meta.title.trim();
                            if title.is_empty() {
                                context.meta.resource_title.trim().to_owned()
                            } else {
                                title.to_owned()
                            }
                        })
                        .filter(|title| !title.is_empty())
                        .unwrap_or_else(|| "流媒体播放".to_owned());
                    let resume = self
                        .current
                        .as_ref()
                        .map(|context| context.key())
                        .and_then(|key| self.history.resume_for(&key));
                    let audio_tags =
                        PreferredLanguage::parse(&self.audio_lang.to_string()).audio_tags();
                    let sub_tags = PreferredLanguage::parse(&self.sub_lang.to_string()).tags();
                    let mut settings = embed::SessionSettings::new(
                        self.volume,
                        self.muted,
                        self.speed,
                        subtitle_style(self),
                        audio_tags.mpv_value().unwrap_or_default(),
                        sub_tags.mpv_value().unwrap_or_default(),
                        sub_tags.names,
                    );
                    settings.anime4k = embed::Anime4kMode::from_index(self.anime4k);
                    settings.http_headers = target.headers.clone();
                    let notify = {
                        let events = Arc::clone(&self.events);
                        let generation = self.embed_generation;
                        move |event| push_event(&events, generation, event)
                    };
                    eprintln!("[mocchi] 流媒体直链已解析，准备播放：{title}");
                    match embed::start(
                        &target.url,
                        &title,
                        Arc::new(Cancel::default()),
                        PlaybackExtras {
                            resume,
                            ..PlaybackExtras::default()
                        },
                        settings,
                        notify,
                    ) {
                        Ok(_) => {
                            self.title = QString::from(title.as_str());
                            self.has_video = false;
                            self.preparing = true;
                            self.buffering = true;
                            self.ended = false;
                            self.playback_source = "流媒体".to_owned();
                            self.status = QString::from("正在准备流媒体播放…");
                            self.error = QString::default();
                            if let Some(plan) = self.auto_plan.as_mut() {
                                if plan.phase == AutoPhase::Starting {
                                    plan.stage_deadline =
                                        Some(Instant::now() + STREAM_RESOLVE_TIMEOUT);
                                }
                            }
                        }
                        Err(reason) => {
                            self.record_current_stream_failure();
                            self.has_video = false;
                            self.preparing = false;
                            self.buffering = false;
                            self.current = None;
                            self.error = QString::from(reason.as_str());
                            self.status = QString::from("流媒体播放失败");
                            self.mark_current_stream_failed();
                            if self
                                .auto_plan
                                .as_ref()
                                .is_some_and(|plan| plan.phase == AutoPhase::Starting)
                            {
                                effects.auto_advance = Some(format!("流媒体播放失败：{reason}"));
                            }
                        }
                    }
                }
                Err(reason) => {
                    self.record_current_stream_failure();
                    self.has_video = false;
                    self.preparing = false;
                    self.buffering = false;
                    self.current = None;
                    self.error = QString::from(reason.as_str());
                    self.status = QString::from("流媒体解析失败");
                    self.mark_current_stream_failed();
                    if self
                        .auto_plan
                        .as_ref()
                        .is_some_and(|plan| plan.phase == AutoPhase::Starting)
                    {
                        effects.auto_advance = Some(format!("流媒体解析失败：{reason}"));
                    }
                }
            }
            changed = true;
        }
        changed
    }

    /// 检查 PikPak 取链和自动选源的超时。
    fn check_playback_deadlines(&mut self, effects: &mut TickEffects) -> bool {
        let mut changed = false;
        if self.resolving
            && !self.stream_resolving
            && effects.fallback.is_none()
            && self
                .resolve_deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
        {
            eprintln!("[mocchi] PikPak 看门狗：取链超时，回退 BT");
            self.resolving = false;
            self.resolve_status = QString::default();
            self.resolve_deadline = None;
            self.pikpak_generation = 0;
            if let Some(context) = self.current.clone() {
                let source = context.meta.source.clone();
                self.current = None;
                self.has_video = false;
                self.buffering = false;
                self.status = QString::from("PikPak 取链超时，正在回退 BT…");
                effects.fallback = Some((
                    source,
                    context,
                    Some("PikPak 取链超时，已回退 BT".to_owned()),
                ));
                changed = true;
            }
        }
        if self.stream_resolving
            && effects.fallback.is_none()
            && self
                .stream_deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.stream_resolving = false;
            self.stream_deadline = None;
            self.resolving = false;
            self.resolve_status = QString::default();
            self.resolve_deadline = None;
            self.record_current_stream_failure();
            self.current = None;
            self.has_video = false;
            self.buffering = false;
            self.mark_current_stream_failed();
            let auto_starting = self
                .auto_plan
                .as_ref()
                .is_some_and(|plan| plan.phase == AutoPhase::Starting);
            self.error = QString::from("流媒体解析超时");
            self.status = QString::from("流媒体解析超时");
            if auto_starting {
                effects.auto_advance = Some("流媒体解析超时".to_owned());
            }
            changed = true;
        }

        let mut probe_expired = false;
        let mut stage_expired = false;
        if effects.fallback.is_none() && effects.auto_advance.is_none() {
            if let Some(plan) = self.auto_plan.as_ref() {
                match plan.phase {
                    AutoPhase::Probing
                        if plan
                            .probe_deadline
                            .is_some_and(|deadline| Instant::now() >= deadline) =>
                    {
                        probe_expired = true;
                    }
                    AutoPhase::Starting
                        if !self.has_video
                            && plan
                                .stage_deadline
                                .is_some_and(|deadline| Instant::now() >= deadline) =>
                    {
                        stage_expired = true;
                    }
                    _ => {}
                }
            }
        }
        if probe_expired {
            if let Some(plan) = self.auto_plan.as_mut() {
                plan.phase = AutoPhase::Starting;
                plan.probe_deadline = None;
            }
            self.resolving = false;
            self.resolve_status = QString::default();
            self.status = QString::from("PikPak 缓存探测超时，按排序播放");
            effects.auto_start = Some(0);
            changed = true;
        } else if stage_expired {
            eprintln!("[mocchi] 自动选源：当前资源启动超时，尝试下一个候选");
            let was_preparing = self.preparing;
            worker::service().cancel_playback();
            if let Some(session) = self.bt.take() {
                session.stop();
            }
            if was_preparing {
                embed::stop();
                self.embed_generation = self.embed_generation.wrapping_add(1);
            }
            self.pikpak_generation = 0;
            self.resolving = false;
            self.stream_resolving = false;
            self.stream_deadline = None;
            self.resolve_status = QString::default();
            self.resolve_deadline = None;
            self.bt_active = false;
            self.bt_progress = 0.0;
            self.bt_status = QString::default();
            self.bt_picker_json = QString::default();
            self.bt_picker_hint = 0.0;
            self.bt_picker_visible = false;
            self.record_current_stream_failure();
            self.current = None;
            self.pikpak_proxy.take();
            self.has_video = false;
            self.preparing = false;
            self.buffering = false;
            if let Some(plan) = self.auto_plan.as_mut() {
                plan.stage_deadline = None;
            }
            self.mark_current_stream_failed();
            effects.auto_advance = Some(String::from("当前资源没有数据，可以手动换源"));
            changed = true;
        }

        changed
    }

    /// 刷新缓存条：本地磁盘优先，其次 mpv，最后 PikPak 代理。
    fn update_cache_ranges(&mut self) -> bool {
        let now = Instant::now();
        let mut changed = false;
        // 缓存条优先反映本地磁盘：完整缓存 / 本地文件画满，BT 边下边播画
        // 已经落盘的数据区间；PikPak 与尚未落盘的部分退回 mpv 时间缓冲。
        let disk_scan_active =
            self.bt_active && (self.has_video || self.preparing) && !self.local_cache_complete;
        if disk_scan_active {
            if let Some(ranges) = self.cache_scan.take_result(now) {
                self.local_cache_ranges_json = QString::from(
                    serde_json::to_string(&ranges)
                        .unwrap_or_else(|_| "[]".to_owned())
                        .as_str(),
                );
            }
            let request = self
                .current
                .as_ref()
                .map(|context| (context.meta.source.clone(), playback_episode(&context.meta)));
            if let Some((source, episode)) = request {
                if let Some(job) = self.cache_scan.start_due(now) {
                    if let Err(error) = spawn_cache_range_scan(job, source, episode) {
                        eprintln!("[mocchi] 无法启动缓存区间扫描线程：{error}");
                        self.cache_scan.reset(now);
                    }
                }
            }
        } else if self.cache_scan.cancel(now) {
            self.local_cache_ranges_json = QString::from("[]");
        }

        if !self.has_video {
            let cache_ranges = if self.bt_active && self.local_cache_complete {
                "[[0,1]]".to_owned()
            } else if self.bt_active
                && !self.local_cache_ranges_json.is_empty()
                && self.local_cache_ranges_json.len() > 2
            {
                self.local_cache_ranges_json.to_string()
            } else if let Some(proxy) = self.pikpak_proxy.as_ref() {
                proxy.cached_ranges_json()
            } else {
                "[]".to_owned()
            };
            if self.cache_ranges_json.to_string() != cache_ranges {
                self.cache_ranges_json = QString::from(cache_ranges.as_str());
                changed = true;
            }
            return changed;
        }

        if now < self.next_cache_ranges_at {
            return false;
        }
        self.next_cache_ranges_at = now + CACHE_RANGES_INTERVAL;

        let local_ranges = if self.bt_active && !self.local_cache_complete {
            self.local_cache_ranges_json.to_string()
        } else {
            String::new()
        };
        let cache_ranges = if self.local_cache_complete {
            "[[0,1]]".to_owned()
        } else if local_ranges != "[]" && !local_ranges.is_empty() {
            local_ranges
        } else {
            let mpv_ranges = embed::cache_ranges_json();
            if mpv_ranges != "[]" && !mpv_ranges.is_empty() {
                mpv_ranges
            } else if let Some(proxy) = self.pikpak_proxy.as_ref() {
                proxy.cached_ranges_json()
            } else {
                "[]".to_owned()
            }
        };
        if self.cache_ranges_json.to_string() != cache_ranges {
            self.cache_ranges_json = QString::from(cache_ranges.as_str());
            changed = true;
        }

        changed
    }

    /// 轮询 mpv 的实时状态，并记录自然播完的剧集。
    fn poll_mpv(&mut self, effects: &mut TickEffects) -> TickChange {
        let mut change = TickChange::default();
        // 当前实际档位（自动档位可能被降档）：只在本会话存活期间有效。
        let (effective, reason) = match embed::anime4k_status() {
            Some((tier, reason)) if self.has_video => (tier.index(), reason),
            _ => (-1, String::new()),
        };
        if self.anime4k_effective != effective {
            self.anime4k_effective = effective;
            change.general = true;
        }
        if self.anime4k_reason.to_string() != reason {
            self.anime4k_reason = QString::from(reason.as_str());
            change.general = true;
        }
        if self.has_video {
            let position = embed::position().unwrap_or(0.0);
            let duration = embed::duration().unwrap_or(0.0);
            if self.playing && self.is_short_stream_video(duration) {
                self.reject_short_stream(duration, effects);
                return TickChange::general();
            }
            let paused = embed::is_paused();
            let buffering = embed::buffering();
            let volume = embed::volume();
            let muted = embed::muted();
            let speed = embed::speed();
            let ended = embed::eof_reached()
                && is_finished(
                    position.max(0.0).floor() as u64,
                    duration.max(0.0).floor() as u64,
                );
            if (self.position - position).abs() > 0.001 {
                self.position = position;
                change.progress = true;
            }
            if (self.duration - duration).abs() > 0.001 {
                self.duration = duration;
                change.progress = true;
            }
            if self.paused != paused {
                self.paused = paused;
                change.general = true;
            }
            if self.buffering != buffering {
                self.buffering = buffering;
                change.general = true;
            }
            if self.volume != volume {
                self.volume = volume;
                change.general = true;
            }
            if self.muted != muted {
                self.muted = muted;
                change.general = true;
            }
            if (self.speed - speed).abs() > 0.001 {
                self.speed = speed;
                change.general = true;
            }
            if self.ended != ended {
                self.ended = ended;
                self.status = if ended {
                    QString::from("播放结束")
                } else if self.playback_source.is_empty() {
                    QString::from("播放中")
                } else {
                    QString::from(format!("{} 播放中", self.playback_source).as_str())
                };
                if ended {
                    self.paused = true;
                    if let Some(meta) = self.current.as_ref().map(|context| context.meta.clone()) {
                        effects.watched.push(meta.clone());
                        effects.ended.push(meta);
                    }
                }
                change.general = true;
            }
            self.observe_stream_playback();
        }
        change
    }
}

impl qobject::Player {
    /// 非 tick 的低频状态变更：所有通知都发一遍，保证任何属性绑定都会刷新。
    fn notify(mut self: Pin<&mut Self>) {
        self.as_mut().changed();
        self.as_mut().progress_changed();
        self.as_mut().transfer_changed();
    }

    fn notify_watched(mut self: Pin<&mut Self>, meta: &PlaybackMeta) {
        if meta.subject_id <= 0 || meta.episode_id <= 0 {
            return;
        }
        let key = meta.key();
        {
            let mut rust = self.as_mut().rust_mut();
            if !rust.auto_mark_watched {
                return;
            }
            if rust.watched_key == key {
                return;
            }
            rust.watched_key = key;
        }
        eprintln!(
            "[mocchi] 自动标记已看：subject={} episode={}",
            meta.subject_id, meta.episode_id
        );
        self.as_mut().watched_threshold_reached(
            meta.subject_id,
            meta.episode_id,
            meta.episode_type,
        );
    }

    fn notify_ended(mut self: Pin<&mut Self>, meta: &PlaybackMeta) {
        if meta.subject_id <= 0 || meta.episode_id <= 0 || meta.episode_type != 0 {
            return;
        }
        let key = meta.key();
        {
            let mut rust = self.as_mut().rust_mut();
            if !rust.auto_play_next {
                return;
            }
            if rust.ended_key == key {
                return;
            }
            rust.ended_key = key;
        }
        eprintln!(
            "[mocchi] 播放结束，准备下一集：subject={} ep={}",
            meta.subject_id, meta.episode
        );
        self.as_mut().playback_ended(
            meta.subject_id,
            meta.episode_id,
            meta.episode,
            meta.episode_type,
        );
    }

    fn stop_bt(mut self: Pin<&mut Self>) {
        let mut rust = self.as_mut().rust_mut();
        if let Some(session) = rust.bt.take() {
            session.stop();
        }
        rust.bt_active = false;
        rust.bt_progress = 0.0;
        rust.bt_downloaded_bytes = 0;
        rust.bt_peers = 0;
        rust.bt_last_progress_at = None;
        rust.bt_status = QString::default();
        rust.bt_picker_json = QString::default();
        rust.bt_picker_hint = 0.0;
        rust.bt_picker_visible = false;
        rust.bt_subtitle_slot = None;
        rust.bt_speed = 0;
        rust.bt_upload_speed = 0;
        rust.bt_note.clear();
        rust.local_cache_complete = false;
        rust.local_cache_ranges_json = QString::from("[]");
        rust.cache_scan.reset(Instant::now());
        let events = std::mem::replace(&mut rust.bt_events, Arc::new(Mutex::new(Vec::new())));
        let locked = events.lock();
        if let Ok(mut queue) = locked {
            queue.clear();
        }
        drop(rust);
        self.as_mut().sync_foreground_transfers();
    }

    fn sync_foreground_transfers(mut self: Pin<&mut Self>) {
        let foreground = self.as_ref().rust().foreground_transfers();
        if self.as_ref().rust().foreground_synced == foreground {
            return;
        }
        self.as_mut().rust_mut().foreground_synced = foreground;
        update_foreground_transfers(foreground);
    }

    /// 结束当前会话：先落历史，再停 mpv、PikPak 与 BT。
    fn reset_session(mut self: Pin<&mut Self>) {
        {
            let mut rust = self.as_mut().rust_mut();
            rust.finish_stream_observation();
            rust.flush_progress(false);
            rust.current = None;
            rust.cancel_pikpak();
            rust.pikpak_proxy.take();
        }
        embed::stop();
        self.as_mut().stop_bt();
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
        episode_id: i32,
    ) {
        let path = path.to_string();
        let subtitle = subtitle_path.to_string();
        let context = PlaybackContext::new(
            path.clone(),
            title.to_string(),
            subject_id,
            episode,
            episode_type,
            episode_id,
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

        let file_name = file_title(&path);
        let mut context = context.unwrap_or_else(|| {
            PlaybackContext::new(
                path.clone(),
                file_name.clone(),
                0,
                0.0,
                0,
                0,
                String::new(),
                String::new(),
                String::new(),
                subtitle_path.clone(),
            )
        });
        if context.meta.title.trim().is_empty() {
            context.meta.title = file_name.clone();
        }
        let title = context.meta.title.clone();
        let history_key = context.key();

        self.as_mut().reset_session();
        self.as_mut().rust_mut().clear_auto();

        let resume = self.as_mut().rust_mut().history.resume_for(&history_key);
        let generation = self.as_mut().rust_mut().begin_session(
            context,
            SessionStart {
                status: "正在打开…",
                playback_source: "",
                has_video: true,
                local_cache_complete: true,
                file_name,
            },
        );
        let events = Arc::clone(&self.events);
        let subtitles = if subtitle_path.trim().is_empty() {
            None
        } else {
            Some(SubtitleAssets::from_paths(vec![subtitle_path.into()]))
        };
        let audio_tags = PreferredLanguage::parse(&self.audio_lang.to_string()).audio_tags();
        let sub_tags = PreferredLanguage::parse(&self.sub_lang.to_string()).tags();
        let mut settings = embed::SessionSettings::new(
            self.volume,
            self.muted,
            self.speed,
            subtitle_style(&self),
            audio_tags.mpv_value().unwrap_or_default(),
            sub_tags.mpv_value().unwrap_or_default(),
            sub_tags.names,
        );
        settings.anime4k = embed::Anime4kMode::from_index(self.anime4k);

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
            rust.file_name = QString::default();
            drop(rust);
            self.as_mut().notify();
        }
    }

    pub fn open_initial(mut self: Pin<&mut Self>) {
        let path = crate::media::local_uri_to_path(&self.initial_path);
        if path.is_empty() {
            return;
        }
        if path.starts_with("magnet:") {
            self.as_mut().open_magnet(QString::from(path.as_str()));
            return;
        }
        if path.starts_with("http://") || path.starts_with("https://") {
            self.as_mut().open_torrent(
                QString::from(path.as_str()),
                QString::from("BT 种子"),
                0,
                0.0,
                0,
                QString::default(),
                QString::default(),
                QString::default(),
                0,
            );
            return;
        }
        let subtitle =
            crate::media::local_uri_to_path(&std::env::args().nth(2).unwrap_or_default());
        self.as_mut().open_file(
            QString::from(path.as_str()),
            QString::from(subtitle.as_str()),
        );
    }

    pub fn open_magnet(mut self: Pin<&mut Self>, magnet: QString) {
        self.as_mut().rust_mut().clear_auto();
        let source = magnet.to_string();
        let route = PlaybackRoute::choose(&source, self.as_ref().rust().pikpak_enabled);
        let context = PlaybackContext::new(
            source.clone(),
            "磁力播放".to_owned(),
            0,
            0.0,
            0,
            0,
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        );
        self.as_mut().open_playback_source(source, context, route);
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
        episode_id: i32,
    ) {
        self.as_mut().rust_mut().clear_auto();
        let source = magnet.to_string();
        let route = PlaybackRoute::choose(&source, self.as_ref().rust().pikpak_enabled);
        let context = PlaybackContext::new(
            source.clone(),
            normal_title(title),
            subject_id,
            episode,
            episode_type,
            episode_id,
            subject_title.to_string(),
            episode_label.to_string(),
            cover.to_string(),
            String::new(),
        );
        self.as_mut().open_playback_source(source, context, route);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_release(
        mut self: Pin<&mut Self>,
        infohash: QString,
        torrent_url: QString,
        prefer_pikpak: bool,
        title: QString,
        subject_id: i32,
        episode: f64,
        source_episode: i32,
        episode_type: i32,
        subject_title: QString,
        episode_label: QString,
        cover: QString,
        episode_id: i32,
        resource_title: QString,
    ) {
        self.as_mut().rust_mut().clear_auto();
        let torrent = torrent_url.to_string();
        let source = source_plan::magnet_for_infohash(&infohash.to_string())
            .unwrap_or_else(|| torrent.clone());
        let route = PlaybackRoute::choose(&source, prefer_pikpak)
            .normalized(&source, self.as_ref().rust().pikpak_enabled);
        let mut context = PlaybackContext::new(
            source.clone(),
            normal_title(title),
            subject_id,
            episode,
            episode_type,
            episode_id,
            subject_title.to_string(),
            episode_label.to_string(),
            cover.to_string(),
            String::new(),
        );
        context.meta.source_episode = source_episode_hint(source_episode);
        context.meta.resource_title = resource_title.to_string().trim().to_owned();
        if route == PlaybackRoute::PikPak
            && has_complete_cache(&source, playback_episode(&context.meta))
        {
            self.as_mut().open_bt_with_context_note(
                source,
                context,
                Some(String::from("本地缓存")),
            );
            return;
        }
        self.as_mut().open_playback_source(source, context, route);
    }

    /// 自动选一条资源开播：本地已有完整缓存的候选直接开本地，否则先探测
    /// 前两条 PikPak 缓存，再只启动一条候选。
    #[allow(clippy::too_many_arguments)]
    pub fn play_best(
        mut self: Pin<&mut Self>,
        releases_json: QString,
        title: QString,
        subject_id: i32,
        episode: f64,
        source_episode: i32,
        episode_type: i32,
        subject_title: QString,
        episode_label: QString,
        cover: QString,
        episode_id: i32,
    ) {
        let candidates = source_plan::plan_with_preferences(
            &releases_json.to_string(),
            AUTO_PLAN_LIMIT,
            &PlanPreferences::configured(subject_id),
        );
        if candidates.is_empty() {
            let mut rust = self.as_mut().rust_mut();
            rust.clear_auto();
            rust.auto_exhausted = true;
            rust.error = QString::from("没有可用的资源候选");
            rust.status = QString::from("资源不可用");
            drop(rust);
            self.as_mut().notify();
            return;
        }

        let mut base = PlaybackContext::new(
            candidates[0].source.clone(),
            normal_title(title),
            subject_id,
            episode,
            episode_type,
            episode_id,
            subject_title.to_string(),
            episode_label.to_string(),
            cover.to_string(),
            String::new(),
        );
        base.meta.resource_title = planned_source_title(&candidates[0]);
        base.meta.source_episode = candidates[0]
            .episode
            .or_else(|| source_episode_hint(source_episode));
        // 本地缓存与 PikPak 探测只作用于当前优先来源类型，不能借缓存跳过优先级。
        let leading_is_stream = candidates
            .first()
            .is_some_and(|candidate| mocchi_source::is_stream_uri(&candidate.source));
        let top_group_end = candidates
            .iter()
            .position(|candidate| {
                mocchi_source::is_stream_uri(&candidate.source) != leading_is_stream
            })
            .unwrap_or(candidates.len());
        let top_candidates = &candidates[..top_group_end];
        // 按候选顺序找第一条本地已完整缓存的资源；命中就不必再探测 PikPak，
        // 也不该因为探测结果换成另一条需要重新取链的候选。
        let cached_index = top_candidates.iter().position(|candidate| {
            candidate.prefer_pikpak
                && has_complete_cache(
                    &candidate.source,
                    candidate
                        .episode
                        .or_else(|| source_episode_hint(source_episode)),
                )
        });
        let pikpak_enabled = self.as_ref().rust().pikpak_enabled;
        let probe_indices = if !pikpak_enabled || cached_index.is_some() {
            Vec::new()
        } else {
            top_candidates
                .iter()
                .enumerate()
                .filter(|(_, candidate)| candidate.prefer_pikpak)
                .map(|(index, _)| index)
                .take(2)
                .collect::<Vec<_>>()
        };
        let probing = !probe_indices.is_empty();
        let probes = probe_indices
            .iter()
            .map(|index| {
                let candidate = &candidates[*index];
                (
                    candidate.source.clone(),
                    candidate
                        .episode
                        .or_else(|| source_episode_hint(source_episode)),
                )
            })
            .collect::<Vec<_>>();
        self.as_mut().reset_session();
        {
            let mut rust = self.as_mut().rust_mut();
            rust.clear_auto();
            rust.auto_plan = Some(AutoPlan {
                base: base.clone(),
                candidates,
                probe_indices,
                index: cached_index.unwrap_or(0),
                phase: if probing {
                    AutoPhase::Probing
                } else {
                    AutoPhase::Starting
                },
                probe_deadline: probing.then(|| Instant::now() + AUTO_PROBE_TIMEOUT),
                stage_deadline: None,
                preview: false,
                auto_select: true,
                search_pending: false,
                tried_keys: HashSet::new(),
                failed_keys: HashSet::new(),
                current_key: None,
            });
            rust.refresh_auto_props();
        }

        if !probing {
            self.as_mut()
                .start_auto_candidate(cached_index.unwrap_or(0), None);
            return;
        }

        let generation = worker::service().begin_playback();
        {
            let mut rust = self.as_mut().rust_mut();
            rust.begin_session(
                base,
                SessionStart {
                    status: "正在检查 PikPak 缓存…",
                    playback_source: "PikPak",
                    has_video: false,
                    local_cache_complete: false,
                    file_name: String::new(),
                },
            );
            rust.auto_probe_generation = generation;
            rust.pikpak_generation = 0;
            rust.resolving = true;
            rust.resolve_status = QString::from("正在检查 PikPak 缓存…");
            rust.resolve_deadline = None;
        }

        let command = PikPakCommand::ProbePlayback { generation, probes };
        if worker::service().sender().send(command).is_err() {
            let mut rust = self.as_mut().rust_mut();
            rust.auto_probe_generation = 0;
            if let Some(plan) = rust.auto_plan.as_mut() {
                plan.phase = AutoPhase::Starting;
                plan.probe_deadline = None;
            }
            drop(rust);
            self.as_mut().start_auto_candidate(0, None);
            return;
        }
        self.as_mut().notify();
    }

    /// 只把候选资源装进选源计划供面板展示，不开始播放、不打断当前播放。
    #[allow(clippy::too_many_arguments)]
    pub fn preview_sources(
        mut self: Pin<&mut Self>,
        releases_json: QString,
        title: QString,
        subject_id: i32,
        episode: f64,
        episode_type: i32,
        subject_title: QString,
        episode_label: QString,
        cover: QString,
        episode_id: i32,
    ) {
        let candidates = source_plan::plan_with_preferences(
            &releases_json.to_string(),
            AUTO_PLAN_LIMIT,
            &PlanPreferences::configured(subject_id),
        );
        if candidates.is_empty() {
            self.as_mut().notify();
            return;
        }
        let mut base = PlaybackContext::new(
            candidates[0].source.clone(),
            normal_title(title),
            subject_id,
            episode,
            episode_type,
            episode_id,
            subject_title.to_string(),
            episode_label.to_string(),
            cover.to_string(),
            String::new(),
        );
        base.meta.resource_title = planned_source_title(&candidates[0]);
        {
            let mut rust = self.as_mut().rust_mut();
            let carried_failed = rust
                .auto_plan
                .as_ref()
                .filter(|plan| {
                    plan.base.meta.subject_id == base.meta.subject_id
                        && (plan.base.meta.episode - base.meta.episode).abs() < 0.01
                        && plan.base.meta.episode_type == base.meta.episode_type
                })
                .map(|plan| plan.failed_keys.clone())
                .unwrap_or_default();
            let failed_keys = carried_failed
                .into_iter()
                .filter(|key| {
                    candidates
                        .iter()
                        .any(|candidate| candidate.key.as_str() == key.as_str())
                })
                .collect();
            let playing_key = rust.current.as_ref().and_then(|context| {
                candidates
                    .iter()
                    .find(|candidate| candidate.source == context.meta.source)
                    .map(|candidate| candidate.key.clone())
            });
            rust.auto_plan = Some(AutoPlan {
                base,
                candidates,
                probe_indices: Vec::new(),
                index: 0,
                phase: AutoPhase::Stopped,
                probe_deadline: None,
                stage_deadline: None,
                preview: true,
                auto_select: false,
                search_pending: false,
                tried_keys: HashSet::new(),
                failed_keys,
                current_key: playing_key,
            });
            rust.auto_exhausted = false;
            rust.refresh_auto_props();
        }
        self.as_mut().notify();
    }

    fn start_auto_candidate(mut self: Pin<&mut Self>, index: usize, note: Option<String>) {
        let (source, context, route, resource_name, cached) = {
            let mut rust = self.as_mut().rust_mut();
            let (candidate, context) = {
                let Some(plan) = rust.auto_plan.as_mut() else {
                    return;
                };
                if index >= plan.candidates.len() {
                    return;
                }
                let candidate = plan.candidates[index].clone();
                plan.index = index;
                plan.current_key = Some(candidate.key.clone());
                plan.tried_keys.insert(candidate.key.clone());
                plan.preview = false;
                plan.phase = AutoPhase::Starting;
                plan.probe_deadline = None;
                plan.stage_deadline = Some(Instant::now() + AUTO_PIKPAK_TIMEOUT);
                let mut context = plan.base.clone();
                context.meta.source = candidate.source.clone();
                context.meta.resource_title = planned_source_title(&candidate);
                context.meta.source_episode = candidate
                    .episode
                    .or_else(|| episode_number(context.meta.episode));
                (candidate, context)
            };
            rust.auto_exhausted = false;
            let route = PlaybackRoute::choose(&candidate.source, candidate.prefer_pikpak)
                .normalized(&candidate.source, rust.pikpak_enabled);
            // 完整缓存命中的候选直接走 BT，PikPak 只服务没缓存的资源。
            let cached = candidate.prefer_pikpak
                && has_complete_cache(&candidate.source, playback_episode(&context.meta));
            let resource_name = context.meta.resource_display_name();
            rust.auto_probe_generation = 0;
            rust.refresh_auto_props();
            (
                candidate.source,
                context,
                if cached { PlaybackRoute::Bt } else { route },
                resource_name,
                cached,
            )
        };

        self.as_mut().open_playback_source(source, context, route);

        {
            let mut rust = self.as_mut().rust_mut();
            // BT 可能同步启动失败并已经切到下一条，别再用旧候选的文案覆盖新状态。
            let still_current = rust
                .auto_plan
                .as_ref()
                .is_some_and(|plan| plan.index == index);
            if still_current {
                if rust.resolving && !rust.stream_resolving {
                    rust.resolve_status = QString::from(
                        format!("{resource_name} · 正在通过 PikPak 秒传取链…").as_str(),
                    );
                    rust.status = rust.resolve_status.clone();
                }
                if rust.bt_active {
                    let reason = note.unwrap_or_default();
                    rust.bt_note = match (cached, reason.is_empty()) {
                        (_, false) => format!("{resource_name} · {reason}"),
                        (true, true) => format!("{resource_name} · 本地缓存"),
                        (false, true) => resource_name,
                    };
                    rust.bt_status =
                        QString::from(format!("正在准备 BT… · {}", rust.bt_note).as_str());
                }
                let resolving = rust.resolving;
                let stream_resolving = rust.stream_resolving;
                if let Some(plan) = rust.auto_plan.as_mut() {
                    if plan.phase == AutoPhase::Starting {
                        plan.stage_deadline = Some(
                            Instant::now()
                                + if stream_resolving {
                                    STREAM_RESOLVE_TIMEOUT
                                } else if resolving {
                                    AUTO_PIKPAK_TIMEOUT
                                } else {
                                    AUTO_BT_METADATA_TIMEOUT
                                },
                        );
                    }
                }
                if rust.resolving && !rust.stream_resolving {
                    rust.resolve_deadline = Some(Instant::now() + AUTO_PIKPAK_TIMEOUT);
                }
            }
        }
        self.as_mut().notify();
    }

    fn advance_auto(mut self: Pin<&mut Self>, reason: String) {
        enum Action {
            Start(usize),
            Waiting,
            Stopped(bool),
        }
        let action = {
            let mut rust = self.as_mut().rust_mut();
            let next_action = {
                let Some(plan) = rust.auto_plan.as_mut() else {
                    return;
                };
                if plan.phase != AutoPhase::Starting {
                    return;
                }
                if plan.auto_select {
                    let tried = &plan.tried_keys;
                    let failed = &plan.failed_keys;
                    if let Some(index) = plan.candidates.iter().position(|candidate| {
                        !tried.contains(&candidate.key) && !failed.contains(&candidate.key)
                    }) {
                        plan.stage_deadline = None;
                        Action::Start(index)
                    } else if plan.search_pending {
                        plan.phase = AutoPhase::Stopped;
                        plan.stage_deadline = None;
                        Action::Waiting
                    } else {
                        plan.phase = AutoPhase::Stopped;
                        plan.stage_deadline = None;
                        Action::Stopped(true)
                    }
                } else {
                    plan.phase = AutoPhase::Stopped;
                    plan.stage_deadline = None;
                    Action::Stopped(false)
                }
            };
            match next_action {
                Action::Start(index) => {
                    rust.auto_exhausted = false;
                    rust.error = QString::default();
                    rust.status = QString::from(format!("{reason}，正在尝试下一个资源…").as_str());
                    Action::Start(index)
                }
                Action::Waiting => {
                    rust.auto_exhausted = false;
                    rust.refresh_auto_props();
                    rust.error = QString::from(reason.as_str());
                    rust.resolve_status = QString::from("当前资源不可用，继续检索其他来源…");
                    rust.status = rust.resolve_status.clone();
                    rust.resolving = true;
                    rust.resolve_deadline = None;
                    Action::Waiting
                }
                Action::Stopped(exhausted) => {
                    rust.auto_exhausted = exhausted;
                    rust.refresh_auto_props();
                    rust.error = QString::from(reason.as_str());
                    rust.status = QString::from("当前资源不可用，可以手动换源");
                    rust.resolving = false;
                    rust.resolve_deadline = None;
                    Action::Stopped(exhausted)
                }
            }
        };
        match action {
            Action::Start(index) => {
                self.as_mut().start_auto_candidate(index, Some(reason));
                self.as_mut().notify();
            }
            Action::Waiting | Action::Stopped(_) => self.as_mut().notify(),
        }
    }

    pub fn update_auto_sources(
        mut self: Pin<&mut Self>,
        releases_json: QString,
        search_pending: bool,
    ) {
        let subject_id = self
            .as_ref()
            .rust()
            .auto_plan
            .as_ref()
            .map(|plan| plan.base.meta.subject_id)
            .unwrap_or(0);
        let candidates = source_plan::plan_with_preferences(
            &releases_json.to_string(),
            AUTO_PLAN_LIMIT,
            &PlanPreferences::configured(subject_id),
        );
        let next = {
            let mut rust = self.as_mut().rust_mut();
            let (next, exhausted) = {
                let Some(plan) = rust.auto_plan.as_mut() else {
                    return;
                };
                let current_key = plan.current_key.clone();
                if !candidates.is_empty() {
                    let mut next_candidates = candidates;
                    let mut seen = next_candidates
                        .iter()
                        .map(|candidate| candidate.key.clone())
                        .collect::<HashSet<_>>();
                    for candidate in &plan.candidates {
                        if seen.contains(&candidate.key) {
                            continue;
                        }
                        if current_key.as_deref() == Some(candidate.key.as_str()) {
                            next_candidates.insert(0, candidate.clone());
                            seen.insert(candidate.key.clone());
                        } else if next_candidates.len()
                            < source_plan::max_candidates(AUTO_PLAN_LIMIT)
                        {
                            next_candidates.push(candidate.clone());
                            seen.insert(candidate.key.clone());
                        }
                    }
                    plan.candidates = next_candidates;
                    if let Some(key) = current_key.as_deref() {
                        if let Some(index) = plan
                            .candidates
                            .iter()
                            .position(|candidate| candidate.key.as_str() == key)
                        {
                            plan.index = index;
                        }
                    }
                }
                plan.search_pending = search_pending;
                let next = if plan.auto_select && !plan.preview && plan.phase == AutoPhase::Stopped
                {
                    let tried = &plan.tried_keys;
                    let failed = &plan.failed_keys;
                    plan.candidates.iter().position(|candidate| {
                        !tried.contains(&candidate.key) && !failed.contains(&candidate.key)
                    })
                } else {
                    None
                };
                let exhausted = next.is_none()
                    && plan.auto_select
                    && !plan.preview
                    && plan.phase == AutoPhase::Stopped
                    && !search_pending;
                (next, exhausted)
            };
            if exhausted {
                rust.auto_exhausted = true;
                rust.resolving = false;
                rust.stream_resolving = false;
                rust.resolve_deadline = None;
                rust.stream_deadline = None;
                rust.resolve_status = QString::default();
                rust.status = QString::from("当前资源不可用，可以手动换源");
            } else {
                rust.auto_exhausted = false;
            }
            rust.refresh_auto_props();
            next
        };
        if let Some(index) = next {
            self.as_mut().start_auto_candidate(index, None);
        }
        self.as_mut().notify();
    }

    pub fn play_next_source(mut self: Pin<&mut Self>) {
        let next = {
            let mut rust = self.as_mut().rust_mut();
            let Some(plan) = rust.auto_plan.as_mut() else {
                return;
            };
            let next = plan
                .candidates
                .iter()
                .enumerate()
                .skip(plan.index.saturating_add(1))
                .find(|(_, candidate)| !plan.failed_keys.contains(&candidate.key))
                .map(|(index, _)| index);
            let Some(next) = next else {
                return;
            };
            plan.auto_select = false;
            next
        };
        self.as_mut().start_auto_candidate(next, None);
        self.as_mut().notify();
    }

    pub fn play_source(mut self: Pin<&mut Self>, index: i32) {
        if index < 0 {
            return;
        }
        let index = index as usize;
        {
            let mut rust = self.as_mut().rust_mut();
            let Some(plan) = rust.auto_plan.as_mut() else {
                return;
            };
            let Some(candidate) = plan.candidates.get(index) else {
                return;
            };
            if plan.failed_keys.contains(&candidate.key) {
                return;
            }
            plan.auto_select = false;
        }
        self.as_mut().start_auto_candidate(index, None);
        self.as_mut().notify();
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
        episode_id: i32,
    ) {
        self.as_mut().rust_mut().clear_auto();
        let source = url.to_string();
        let context = PlaybackContext::new(
            source.clone(),
            normal_title(title),
            subject_id,
            episode,
            episode_type,
            episode_id,
            subject_title.to_string(),
            episode_label.to_string(),
            cover.to_string(),
            String::new(),
        );
        self.as_mut()
            .open_playback_source(source, context, PlaybackRoute::Bt);
    }

    fn open_stream_resolve(mut self: Pin<&mut Self>, source: String, context: PlaybackContext) {
        let Some(stream) = mocchi_source::decode_stream_uri(&source) else {
            let auto_starting = {
                let mut rust = self.as_mut().rust_mut();
                rust.error = QString::from("流媒体候选地址无效");
                rust.status = QString::from("流媒体解析失败");
                rust.mark_current_stream_failed();
                rust.auto_plan
                    .as_ref()
                    .is_some_and(|plan| plan.phase == AutoPhase::Starting)
            };
            if auto_starting {
                self.as_mut()
                    .advance_auto(String::from("流媒体候选地址无效"));
            } else {
                self.as_mut().notify();
            }
            return;
        };
        if let Err(reason) = embed::available() {
            let mut rust = self.as_mut().rust_mut();
            rust.error = QString::from(format!("内嵌播放不可用：{reason}").as_str());
            rust.status = QString::from("播放失败");
            drop(rust);
            self.as_mut().notify();
            return;
        }
        self.as_mut().reset_session();
        let generation = {
            let mut rust = self.as_mut().rust_mut();
            let generation = rust.begin_session(
                context,
                SessionStart {
                    status: "正在解析流媒体播放线路…",
                    playback_source: "流媒体",
                    has_video: false,
                    local_cache_complete: false,
                    file_name: String::new(),
                },
            );
            let deadline = Instant::now() + STREAM_RESOLVE_TIMEOUT;
            rust.stream_resolving = true;
            rust.stream_deadline = Some(deadline);
            rust.resolving = true;
            rust.resolve_status = QString::from("正在解析流媒体播放线路…");
            rust.resolve_deadline = None;
            if let Some(plan) = rust.auto_plan.as_mut() {
                if plan.phase == AutoPhase::Starting {
                    plan.stage_deadline = Some(deadline);
                }
            }
            generation
        };
        self.as_mut().notify();
        let events = Arc::clone(&self.stream_events);
        spawn_stream_resolve(generation, stream, &events);
    }

    fn open_playback_source(
        mut self: Pin<&mut Self>,
        source: String,
        mut context: PlaybackContext,
        route: PlaybackRoute,
    ) {
        let source = source.trim().to_owned();
        if source.is_empty() {
            self.as_mut().rust_mut().error = QString::from("没有种子地址");
            self.as_mut().notify();
            return;
        }
        let route = route.normalized(&source, self.as_ref().rust().pikpak_enabled);
        context.meta.source_kind = Some(route.source_kind(&source));
        match route {
            PlaybackRoute::Local => {
                let subtitle = context.meta.subtitle.clone();
                self.as_mut().open_local(source, subtitle, Some(context));
                return;
            }
            PlaybackRoute::Bt => {
                self.as_mut().open_bt_with_context(source, context);
                return;
            }
            PlaybackRoute::Stream => {
                self.as_mut().open_stream_resolve(source, context);
                return;
            }
            PlaybackRoute::PikPak => {}
        }
        if let Err(reason) = embed::available() {
            {
                let mut rust = self.as_mut().rust_mut();
                rust.error = QString::from(format!("内嵌播放不可用：{reason}").as_str());
                rust.status = QString::from("播放失败");
            }
            self.as_mut().notify();
            return;
        }

        self.as_mut().reset_session();

        let source_episode = playback_episode(&context.meta);
        let resource_name = context.meta.resource_display_name();
        let resolve_text = if resource_name.is_empty() {
            "正在通过 PikPak 秒传取链…".to_owned()
        } else {
            format!("{resource_name} · 正在通过 PikPak 秒传取链…")
        };
        let generation = worker::service().begin_playback();
        {
            let mut rust = self.as_mut().rust_mut();
            rust.begin_session(
                context,
                SessionStart {
                    status: "正在通过 PikPak 秒传取链…",
                    playback_source: "PikPak",
                    has_video: false,
                    local_cache_complete: false,
                    file_name: String::new(),
                },
            );
            rust.pikpak_generation = generation;
            rust.resolving = true;
            rust.resolve_status = QString::from(resolve_text.as_str());
            rust.status = rust.resolve_status.clone();
            let auto = rust.auto_plan.is_some();
            rust.resolve_deadline = Some(
                Instant::now()
                    + if auto {
                        AUTO_PIKPAK_TIMEOUT
                    } else {
                        PIKPAK_RESOLVE_TIMEOUT
                    },
            );
            if auto {
                if let Some(plan) = rust.auto_plan.as_mut() {
                    plan.stage_deadline = Some(Instant::now() + AUTO_PIKPAK_TIMEOUT);
                }
            }
        }
        self.as_mut().notify();

        let command = PikPakCommand::ResolvePlayback {
            generation,
            magnet: source,
            episode: source_episode,
        };
        if worker::service().sender().send(command).is_err() {
            let fallback = { self.as_mut().rust_mut().current.take() };
            if let Some(context) = fallback {
                let source = context.meta.source.clone();
                self.as_mut().open_bt_with_context_note(
                    source,
                    context,
                    Some("PikPak 后台服务已停止，已回退 BT".to_owned()),
                );
            }
        }
    }

    fn open_bt_with_context(mut self: Pin<&mut Self>, source: String, context: PlaybackContext) {
        self.as_mut()
            .open_bt_with_context_note(source, context, None);
    }

    fn open_bt_with_context_note(
        mut self: Pin<&mut Self>,
        source: String,
        mut context: PlaybackContext,
        note: Option<String>,
    ) {
        worker::service().cancel_playback();
        let source = source.trim().to_owned();
        if source.is_empty() {
            self.as_mut().rust_mut().error = QString::from("没有种子地址");
            self.as_mut().notify();
            return;
        }
        // PikPak 失败回退 BT 时把实际播放方式写回上下文，续播才会直接复用本地缓存，
        // 而不是再次尝试秒传。磁力仍归入 `Magnet`，历史键保持不变。
        context.meta.source_kind = Some(SourceKind::from_source(&source));
        if let Err(reason) = embed::available() {
            {
                let mut rust = self.as_mut().rust_mut();
                rust.error = QString::from(format!("内嵌播放不可用：{reason}").as_str());
                rust.status = QString::from("BT 播放失败");
            }
            self.as_mut().notify();
            return;
        }

        self.as_mut().reset_session();
        let episode_hint = playback_episode(&context.meta);
        let local_cache_complete =
            local_cache(&BtConfig::from_env(), &source, episode_hint).is_complete();

        let mut config = BtConfig::from_env();
        let preferred = PreferredLanguage::parse(&self.sub_lang.to_string()).tags();
        if !preferred.names.is_empty() {
            config.subtitle_tags = preferred.names;
        }
        let tags = config.subtitle_tags.clone();
        let slot: SubtitleSlot = Arc::new(Mutex::new(None));
        let bt_events = Arc::new(Mutex::new(Vec::new()));
        let events = Arc::clone(&bt_events);
        let session = BtSession::start(&source, config, episode_hint, move |event| {
            push_bt_event(&events, event);
        });
        let resource_name = context.meta.resource_display_name();

        let mut auto_advance = None;
        {
            let mut rust = self.as_mut().rust_mut();
            rust.begin_session(
                context,
                SessionStart {
                    status: "正在准备 BT…",
                    playback_source: "BT",
                    has_video: false,
                    local_cache_complete,
                    file_name: String::new(),
                },
            );
            let note = note.unwrap_or_default();
            rust.bt_note = match (resource_name.is_empty(), note.is_empty()) {
                (false, false) => format!("{resource_name} · {note}"),
                (false, true) => resource_name,
                (true, _) => note,
            };
            rust.bt_status = QString::from(
                if rust.bt_note.is_empty() {
                    "正在准备 BT…".to_owned()
                } else {
                    format!("正在准备 BT… · {}", rust.bt_note)
                }
                .as_str(),
            );
            rust.bt_tags = tags;
            rust.bt_speed = 0;
            rust.bt_upload_speed = 0;
            rust.bt_events = bt_events;
            if let Some(plan) = rust.auto_plan.as_mut() {
                if plan.phase == AutoPhase::Starting {
                    plan.stage_deadline = Some(Instant::now() + AUTO_BT_METADATA_TIMEOUT);
                }
            }
            match session {
                Ok(session) => {
                    rust.bt = Some(session);
                    rust.bt_active = true;
                    rust.bt_subtitle_slot = Some(slot);
                    rust.status = rust.bt_status.clone();
                }
                Err(reason) => {
                    rust.current = None;
                    rust.bt_active = false;
                    rust.buffering = false;
                    rust.status = QString::from("BT 播放失败");
                    rust.error = QString::from(reason.as_str());
                    if rust
                        .auto_plan
                        .as_ref()
                        .is_some_and(|plan| plan.phase == AutoPhase::Starting)
                    {
                        auto_advance = Some(reason);
                    }
                }
            }
        }
        self.as_mut().sync_foreground_transfers();
        self.as_mut().notify();
        if let Some(reason) = auto_advance {
            self.as_mut().advance_auto(reason);
        }
    }

    pub fn toggle_pause(&self) {
        embed::toggle_pause();
    }

    pub fn seek(&self, seconds: f64) {
        embed::seek_absolute(seconds);
    }

    pub fn set_volume(mut self: Pin<&mut Self>, volume: i32) {
        let volume = volume.clamp(0, 100);
        {
            let mut rust = self.as_mut().rust_mut();
            rust.volume = volume;
            rust.prefs_dirty = true;
            if rust.prefs_saved_at.elapsed() >= Duration::from_secs(1) {
                rust.save_prefs();
            }
        }
        embed::set_volume(volume);
        self.as_mut().notify();
    }

    pub fn toggle_mute(mut self: Pin<&mut Self>) {
        let muted;
        {
            let mut rust = self.as_mut().rust_mut();
            muted = !rust.muted;
            rust.muted = muted;
            rust.save_prefs();
        }
        embed::set_muted(muted);
        self.as_mut().notify();
    }

    pub fn set_speed(mut self: Pin<&mut Self>, speed: f64) {
        let speed = if speed.is_finite() {
            speed.clamp(0.5, 3.0)
        } else {
            1.0
        };
        {
            let mut rust = self.as_mut().rust_mut();
            rust.speed = speed;
            rust.save_prefs();
        }
        embed::set_speed(speed);
        self.as_mut().notify();
    }

    pub fn preview_speed(&self, speed: f64) {
        if speed.is_finite() {
            embed::set_speed(speed.clamp(0.5, 3.0));
        }
    }

    pub fn tracks_json(&self) -> QString {
        let tracks: Vec<_> = embed::tracks()
            .into_iter()
            .map(|track| {
                let kind = match track.kind {
                    embed::TrackKind::Audio => "audio",
                    embed::TrackKind::Subtitle => "sub",
                    embed::TrackKind::Video => "video",
                };
                serde_json::json!({
                    "id": track.id,
                    "kind": kind,
                    "label": track.label,
                    "resolution": track.resolution,
                    "lang": track.lang,
                    "selected": track.selected,
                })
            })
            .collect();
        let text = serde_json::to_string(&tracks).unwrap_or_else(|_| "[]".to_owned());
        QString::from(text.as_str())
    }

    pub fn chapters_json(&self) -> QString {
        let chapters: Vec<_> = embed::chapters()
            .into_iter()
            .map(|chapter| {
                serde_json::json!({
                    "time": chapter.time,
                    "title": chapter.title,
                })
            })
            .collect();
        let text = serde_json::to_string(&chapters).unwrap_or_else(|_| "[]".to_owned());
        QString::from(text.as_str())
    }

    pub fn select_track(&self, kind: QString, id: i32) {
        let kind = kind.to_string();
        embed::select_track(&kind, i64::from(id));
    }

    pub fn set_subtitle_font_size(mut self: Pin<&mut Self>, value: i32) {
        let value = value.clamp(
            i32::from(crate::settings::SUB_FONT_SIZE_MIN),
            i32::from(crate::settings::SUB_FONT_SIZE_MAX),
        );
        if self.sub_font_size == value {
            return;
        }
        {
            let mut rust = self.as_mut().rust_mut();
            rust.sub_font_size = value;
            rust.save_prefs();
        }
        embed::set_subtitle_style(subtitle_style(&self));
        self.as_mut().notify();
    }

    pub fn set_subtitle_position(mut self: Pin<&mut Self>, value: i32) {
        let value = value.clamp(0, i32::from(crate::settings::SUB_POS_MAX));
        if self.sub_position == value {
            return;
        }
        {
            let mut rust = self.as_mut().rust_mut();
            rust.sub_position = value;
            rust.save_prefs();
        }
        embed::set_subtitle_style(subtitle_style(&self));
        self.as_mut().notify();
    }

    pub fn set_subtitle_color(mut self: Pin<&mut Self>, value: QString) {
        let value = value.to_string();
        if !crate::settings::valid_color(&value) || self.sub_color.to_string() == value {
            return;
        }
        {
            let mut rust = self.as_mut().rust_mut();
            rust.sub_color = QString::from(value.as_str());
            rust.save_prefs();
        }
        embed::set_subtitle_style(subtitle_style(&self));
        self.as_mut().notify();
    }

    pub fn set_subtitle_outline_size(mut self: Pin<&mut Self>, value: i32) {
        let value = value.clamp(0, i32::from(crate::settings::SUB_OUTLINE_SIZE_MAX));
        if self.sub_outline_size == value {
            return;
        }
        {
            let mut rust = self.as_mut().rust_mut();
            rust.sub_outline_size = value;
            rust.save_prefs();
        }
        embed::set_subtitle_style(subtitle_style(&self));
        self.as_mut().notify();
    }

    pub fn set_subtitle_outline_color(mut self: Pin<&mut Self>, value: QString) {
        let value = value.to_string();
        if !crate::settings::valid_color(&value) || self.sub_outline_color.to_string() == value {
            return;
        }
        {
            let mut rust = self.as_mut().rust_mut();
            rust.sub_outline_color = QString::from(value.as_str());
            rust.save_prefs();
        }
        embed::set_subtitle_style(subtitle_style(&self));
        self.as_mut().notify();
    }

    pub fn set_audio_lang(mut self: Pin<&mut Self>, value: QString) {
        let language = PreferredLanguage::parse(&value.to_string());
        let normalized = language.as_str();
        if self.audio_lang.to_string() == normalized {
            return;
        }
        {
            let mut rust = self.as_mut().rust_mut();
            rust.audio_lang = QString::from(normalized);
            rust.save_prefs();
        }
        self.as_mut().notify();
    }

    pub fn set_sub_lang(mut self: Pin<&mut Self>, value: QString) {
        let language = PreferredLanguage::parse(&value.to_string());
        let normalized = language.as_str();
        if self.sub_lang.to_string() == normalized {
            return;
        }
        {
            let mut rust = self.as_mut().rust_mut();
            rust.sub_lang = QString::from(normalized);
            rust.save_prefs();
        }
        self.as_mut().notify();
    }

    pub fn set_anime4k(mut self: Pin<&mut Self>, mode: i32) {
        let mode = embed::Anime4kMode::from_index(mode);
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.anime4k == mode.index() {
                return;
            }
            rust.anime4k = mode.index();
            rust.save_prefs();
        }
        embed::set_anime4k(mode);
        self.as_mut().notify();
    }

    pub fn set_auto_mark_watched(mut self: Pin<&mut Self>, enabled: bool) {
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.auto_mark_watched == enabled {
                return;
            }
            rust.auto_mark_watched = enabled;
            rust.save_prefs();
        }
        self.as_mut().notify();
    }

    pub fn set_local_watch_uncollected(mut self: Pin<&mut Self>, enabled: bool) {
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.local_watch_uncollected == enabled {
                return;
            }
            rust.local_watch_uncollected = enabled;
            rust.save_prefs();
        }
        self.as_mut().notify();
    }

    pub fn set_auto_play_next(mut self: Pin<&mut Self>, enabled: bool) {
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.auto_play_next == enabled {
                return;
            }
            rust.auto_play_next = enabled;
            rust.save_prefs();
        }
        self.as_mut().notify();
    }

    pub fn set_episode_grid(mut self: Pin<&mut Self>, enabled: bool) {
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.episode_grid == enabled {
                return;
            }
            rust.episode_grid = enabled;
            rust.save_prefs();
        }
        self.as_mut().notify();
    }

    pub fn set_pikpak_enabled(mut self: Pin<&mut Self>, enabled: bool) {
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.pikpak_enabled == enabled {
                return;
            }
            rust.pikpak_enabled = enabled;
            rust.save_prefs();
        }
        self.as_mut().notify();
    }

    pub fn set_show_nsfw(mut self: Pin<&mut Self>, enabled: bool) {
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.show_nsfw == enabled {
                return;
            }
            rust.show_nsfw = enabled;
            crate::settings::set_show_nsfw(enabled);
            rust.save_prefs();
        }
        self.as_mut().notify();
    }

    pub fn set_nsfw_blur(mut self: Pin<&mut Self>, enabled: bool) {
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.nsfw_blur == enabled {
                return;
            }
            rust.nsfw_blur = enabled;
            rust.save_prefs();
        }
        self.as_mut().notify();
    }

    pub fn set_download_limit_kbps(mut self: Pin<&mut Self>, kbps: i32) {
        let kbps = kbps.clamp(0, crate::player_prefs::MAX_BANDWIDTH_LIMIT_KBPS);
        let limit = kbps_to_bps(kbps);
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.download_limit_kbps != kbps {
                rust.download_limit_kbps = kbps;
                rust.save_prefs();
            }
        }
        if let Ok(mut manager) = downloads::service().lock() {
            manager.set_download_limit_bps(limit);
        }
        self.as_mut().sync_foreground_transfers();
        self.as_mut().notify();
    }

    pub fn set_upload_limit_kbps(mut self: Pin<&mut Self>, kbps: i32) {
        let kbps = kbps.clamp(0, crate::player_prefs::MAX_BANDWIDTH_LIMIT_KBPS);
        let limit = kbps_to_bps(kbps);
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.upload_limit_kbps != kbps {
                rust.upload_limit_kbps = kbps;
                rust.save_prefs();
            }
        }
        if let Ok(mut manager) = downloads::service().lock() {
            manager.set_upload_limit_bps(limit);
        }
        self.as_mut().sync_foreground_transfers();
        self.as_mut().notify();
    }

    pub fn set_bt_peer_blacklist(mut self: Pin<&mut Self>, value: QString) {
        let value = crate::settings::sanitize_bt_peer_blacklist(&value.to_string());
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.bt_peer_blacklist.to_string() != value {
                rust.bt_peer_blacklist = QString::from(value.as_str());
                rust.save_prefs();
            }
        }
        mocchi_bt::set_peer_blacklist(&value);
        self.as_mut().notify();
    }

    pub fn stop(mut self: Pin<&mut Self>) {
        let finished = {
            let mut rust = self.as_mut().rust_mut();
            rust.finish_stream_observation();
            let ended = rust.ended;
            let finished = rust.flush_progress(ended);
            rust.current = None;
            rust.cancel_pikpak();
            rust.pikpak_proxy.take();
            rust.clear_auto();
            rust.playback_source.clear();
            rust.playback_stage = QString::default();
            rust.file_name = QString::default();
            finished
        };
        embed::close();
        self.as_mut().stop_bt();
        {
            let mut rust = self.as_mut().rust_mut();
            rust.playing = false;
            rust.paused = false;
            rust.buffering = false;
            rust.has_video = false;
            rust.preparing = false;
            rust.ended = false;
            rust.status = QString::from("已停止");
        }
        if let Some(meta) = finished {
            self.as_mut().notify_watched(&meta);
        }
        self.as_mut().notify();
    }

    pub fn background_download(mut self: Pin<&mut Self>) {
        let transferred = {
            let mut rust = self.as_mut().rust_mut();
            if !rust.bt_active {
                rust.error = QString::from("当前不是 BT 播放，无法转入后台下载");
                None
            } else if let Some(session) = rust.bt.take() {
                if let Some(context) = rust.current.clone() {
                    let events =
                        std::mem::replace(&mut rust.bt_events, Arc::new(Mutex::new(Vec::new())));
                    let mut media = context.meta.clone();
                    media.source_kind = None;
                    let draft = DownloadDraft {
                        media,
                        file_name: rust.file_name.to_string(),
                    };
                    rust.bt_active = false;
                    rust.bt_subtitle_slot = None;
                    rust.bt_speed = 0;
                    rust.bt_upload_speed = 0;
                    rust.bt_note.clear();
                    Some((session, events, draft))
                } else {
                    rust.bt = Some(session);
                    rust.error = QString::from("当前没有可下载的播放上下文");
                    None
                }
            } else {
                rust.error = QString::from("BT 会话已经结束");
                None
            }
        };

        if let Some((session, events, draft)) = transferred {
            let id = {
                let mut manager = downloads::service()
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                manager.transfer(session, events, draft)
            };
            eprintln!("[mocchi] 已转入后台下载：{id}");
            self.as_mut().stop();
        } else {
            self.as_mut().notify();
        }
    }

    pub fn purge_image_cache(self: &Self) {
        unsafe { mocchi_purge_image_cache() };
    }

    pub fn trim_memory(self: &Self) {
        unsafe { mocchi_trim_memory() };
    }

    pub fn stop_keep_downloading(mut self: Pin<&mut Self>) {
        let transferred = self.as_mut().take_bt_for_download(true);
        if let Some(transfer) = transferred {
            let id = {
                let mut manager = downloads::service()
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                manager.transfer(transfer.session, transfer.events, transfer.draft)
            };
            eprintln!("[mocchi] 退出播放器，已转入后台下载：{id}");
        }
        self.as_mut().stop();
    }

    /// 摘下仍在下载的 BT 会话交给后台任务；`require_selected` 为真时不转交
    /// 还没确定文件的会话，避免在选集阶段退出时下错内容。
    fn take_bt_for_download(
        mut self: Pin<&mut Self>,
        require_selected: bool,
    ) -> Option<BtDownloadTransfer> {
        let mut rust = self.as_mut().rust_mut();
        if !rust.bt_active {
            return None;
        }
        if require_selected && rust.file_name.is_empty() {
            return None;
        }
        let session = rust.bt.take()?;
        let Some(context) = rust.current.clone() else {
            rust.bt = Some(session);
            return None;
        };
        let events = std::mem::replace(&mut rust.bt_events, Arc::new(Mutex::new(Vec::new())));
        let mut media = context.meta.clone();
        media.source_kind = None;
        let draft = DownloadDraft {
            media,
            file_name: rust.file_name.to_string(),
        };
        rust.bt_active = false;
        rust.bt_subtitle_slot = None;
        rust.bt_speed = 0;
        rust.bt_upload_speed = 0;
        rust.bt_note.clear();
        Some(BtDownloadTransfer {
            session,
            events,
            draft,
        })
    }

    pub fn play_download(mut self: Pin<&mut Self>, id: QString) {
        let draft = {
            let manager = downloads::service()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            manager.draft(&id.to_string())
        };
        let Some(draft) = draft else {
            let mut rust = self.as_mut().rust_mut();
            rust.error = QString::from("这条下载记录已经不存在");
            drop(rust);
            self.as_mut().notify();
            return;
        };
        let source = draft.media.source.clone();
        let context = PlaybackContext { meta: draft.media };
        self.as_mut().open_bt_with_context(source, context);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn play_cached(
        mut self: Pin<&mut Self>,
        source: QString,
        episode: f64,
        title: QString,
        subject_id: i32,
        subject_title: QString,
        episode_label: QString,
        cover: QString,
    ) {
        let source = source.to_string();
        let context = PlaybackContext::new(
            source.clone(),
            title.to_string(),
            subject_id,
            episode,
            0,
            0,
            subject_title.to_string(),
            episode_label.to_string(),
            cover.to_string(),
            String::new(),
        );
        self.as_mut().open_bt_with_context(source, context);
    }

    pub fn choose_bt_file(mut self: Pin<&mut Self>, index: i32) {
        if index < 0 {
            return;
        }
        {
            let mut rust = self.as_mut().rust_mut();
            let result = rust
                .bt
                .as_ref()
                .ok_or_else(|| "BT 会话已经结束".to_owned())
                .and_then(|session| session.choose_file(index as usize));
            match result {
                Ok(()) => {
                    rust.bt_picker_json = QString::default();
                    rust.bt_picker_hint = 0.0;
                    rust.bt_picker_visible = false;
                    rust.bt_status = QString::from("正在准备所选视频…");
                    rust.bt_note.clear();
                    rust.error = QString::default();
                    if let Some(plan) = rust.auto_plan.as_mut() {
                        if plan.phase == AutoPhase::Starting {
                            plan.stage_deadline = Some(Instant::now() + AUTO_BT_METADATA_TIMEOUT);
                        }
                    }
                }
                Err(reason) => {
                    rust.bt_status = QString::from(reason.as_str());
                    rust.error = QString::from(reason.as_str());
                }
            }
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
            if rust.prefs_dirty {
                rust.save_prefs();
            }
            rust.current = None;
            rust.cancel_pikpak();
            rust.pikpak_proxy.take();
        }
        embed::shutdown_all();
        self.as_mut().stop_bt();
    }

    pub fn resume_history(mut self: Pin<&mut Self>, key: QString) {
        self.as_mut().rust_mut().clear_auto();
        let key = key.to_string();
        let item = self.as_mut().rust_mut().history.get(&key).cloned();
        let Some(item) = item else {
            let mut rust = self.as_mut().rust_mut();
            rust.error = QString::from("这条观看记录已经不存在");
            drop(rust);
            self.as_mut().notify();
            return;
        };
        self.as_mut().open_history_item(item);
    }

    pub fn play_episode_from_history(
        mut self: Pin<&mut Self>,
        subject_id: i32,
        episode: f64,
        episode_type: i32,
        episode_id: i32,
    ) -> bool {
        let key = episode_key(subject_id, episode_type, episode);
        let item = self.as_mut().rust_mut().history.get(&key).cloned();
        let Some(mut item) = item else {
            return false;
        };
        if episode_id > 0 {
            item.media.episode_id = episode_id;
        }
        self.as_mut().rust_mut().clear_auto();
        self.as_mut().open_history_item(item);
        true
    }

    fn open_history_item(mut self: Pin<&mut Self>, item: HistoryItem) {
        let context = PlaybackContext::from_history(&item);
        let source_kind = item.source_kind();
        if source_kind == SourceKind::Local {
            self.as_mut()
                .open_local(item.media.source, item.media.subtitle, Some(context));
        } else if source_kind == SourceKind::Stream {
            self.as_mut()
                .open_playback_source(item.media.source, context, PlaybackRoute::Stream);
        } else if source_kind.resumes_with_pikpak() {
            let local_complete = local_cache(
                &BtConfig::from_env(),
                &item.media.source,
                item.media.source_number(),
            )
            .is_complete();
            if local_complete {
                self.as_mut()
                    .open_bt_with_context(item.media.source, context);
            } else {
                self.as_mut().open_playback_source(
                    item.media.source,
                    context,
                    PlaybackRoute::PikPak,
                );
            }
        } else {
            self.as_mut()
                .open_bt_with_context(item.media.source, context);
        }
    }

    pub fn remove_history(mut self: Pin<&mut Self>, key: QString) {
        let mut rust = self.as_mut().rust_mut();
        if rust.history.remove(&key.to_string()) {
            rust.continue_json = history_json(&rust.history);
            rust.sync_downloads_history();
        }
        drop(rust);
        self.as_mut().notify();
    }

    /// 首页「移除」：只记本机隐藏时间。有新集或重新播放时，
    /// 首页按时间比较自动把它放回来，不需要后台回调。
    pub fn hide_home_subject(mut self: Pin<&mut Self>, subject_id: i32) {
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.home_hidden.hide(subject_id) {
                rust.home_hidden_json = QString::from(rust.home_hidden.json().as_str());
            }
        }
        self.as_mut().notify();
    }

    pub fn unhide_home_subject(mut self: Pin<&mut Self>, subject_id: i32) {
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.home_hidden.unhide(subject_id) {
                rust.home_hidden_json = QString::from(rust.home_hidden.json().as_str());
            }
        }
        self.as_mut().notify();
    }

    pub fn tick(mut self: Pin<&mut Self>) {
        {
            let mut rust = self.as_mut().rust_mut();
            if rust.prefs_dirty && rust.prefs_saved_at.elapsed() >= Duration::from_secs(1) {
                rust.save_prefs();
            }
        }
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
        let pikpak_events = {
            let mut queue = self
                .pikpak_events
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *queue)
        };
        let stream_events = {
            let mut queue = self
                .stream_events
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *queue)
        };
        let mut effects = TickEffects::default();
        let mut change = self
            .as_mut()
            .rust_mut()
            .apply_bt_events(bt_events, &mut effects);
        if self
            .as_mut()
            .rust_mut()
            .apply_pikpak_events(pikpak_events, &mut effects)
        {
            change.general = true;
        }
        if self
            .as_mut()
            .rust_mut()
            .apply_stream_events(stream_events, &mut effects)
        {
            change.general = true;
        }
        if self
            .as_mut()
            .rust_mut()
            .apply_embed_events(events, &mut effects)
        {
            change.general = true;
        }
        if self
            .as_mut()
            .rust_mut()
            .check_playback_deadlines(&mut effects)
        {
            change.general = true;
        }
        if self.as_mut().rust_mut().update_cache_ranges() {
            change.transfer = true;
        }
        change.merge(self.as_mut().rust_mut().poll_mpv(&mut effects));
        for meta in effects.watched {
            self.as_mut().notify_watched(&meta);
        }
        for meta in effects.ended {
            self.as_mut().notify_ended(&meta);
        }
        let had_fallback = effects.fallback.is_some();
        if let Some((source, context, note)) = effects.fallback {
            self.as_mut()
                .open_bt_with_context_note(source, context, note);
        }
        if !had_fallback {
            if let Some(reason) = effects.auto_advance {
                self.as_mut().advance_auto(reason);
            } else if let Some(index) = effects.auto_start {
                self.as_mut().start_auto_candidate(index, None);
            }
        }
        self.as_mut().sync_foreground_transfers();
        if change.general {
            self.as_mut().notify();
        } else {
            if change.progress {
                self.as_mut().progress_changed();
            }
            if change.transfer {
                self.as_mut().transfer_changed();
            }
        }
    }
}
