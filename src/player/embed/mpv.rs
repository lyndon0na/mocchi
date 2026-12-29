//! libmpv 生命周期与事件循环（运行在独立的 `ani-qt-embed-mpv` 线程）。
//!
//! 只把 URL 通过 `loadfile` 命令交给 mpv：不进 argv、不落盘，日志只打脱敏后的主机名。

use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

use libmpv2::events::{Event, PropertyData};
use libmpv2::{mpv_error, Error, Format, Mpv};
use libmpv2_sys::{
    mpv_format_MPV_FORMAT_DOUBLE, mpv_format_MPV_FORMAT_NODE, mpv_format_MPV_FORMAT_NODE_ARRAY,
    mpv_format_MPV_FORMAT_NODE_MAP, mpv_free_node_contents, mpv_get_property, mpv_node,
    mpv_node_list,
};
use std::ffi::CStr;
use std::mem::MaybeUninit;
use std::ptr;

use super::{
    anime4k, color, conf, Anime4kMode, ChapterInfo, Control, Session, SessionSettings,
    SubtitleStyle, TrackInfo, TrackKind, WaylandSocketGuard,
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

// 启动参数共同描述一次会话，拆结构只会让调用点来回打包。
#[allow(clippy::too_many_arguments)]
pub(super) fn run(
    session: Arc<Session>,
    url: &str,
    title: &str,
    extras: PlaybackExtras,
    settings: SessionSettings,
    notify: impl Fn(StartEvent),
    control_rx: Receiver<Control>,
    guard: WaylandSocketGuard,
) {
    ensure_c_locale();
    let PlaybackExtras {
        subtitles,
        late,
        resume,
    } = extras;
    let load_args = [url, "replace"];
    // 续播交给 mpv 的 start 选项，在加载阶段定位，缩短首帧闪回。
    let resume_seconds = resume
        .filter(|progress| progress.seconds >= 2)
        .map(|progress| progress.seconds);
    let mut resume_fallback = None;

    let (gpu_context, gpu_api) = gpu_backend(settings.vulkan);
    let backend = if gpu_api == "vulkan" {
        anime4k::RenderBackend::Vulkan
    } else {
        anime4k::RenderBackend::OpenGL
    };
    let software_reason = anime4k::runtime_software_reason(backend);
    if let Some(reason) = &software_reason {
        eprintln!("[ani-qt] 检测到软件渲染：{reason}");
    }
    let mut anime4k_requested = settings.anime4k;
    let mut anime4k_ctx = anime4k_context(&session, backend, software_reason.is_some());
    let decision = anime4k::resolve(anime4k_requested, &anime4k_ctx);
    let mut anime4k_tier = decision.tier;
    if anime4k_requested == Anime4kMode::Auto {
        eprintln!(
            "[ani-qt] 自动超分 → {}（{}）",
            anime4k_tier.label(),
            decision.reason
        );
    }
    session.set_anime4k_status(decision.tier, decision.reason);

    let (mpv, mut current_target, start_applied) = match create_mpv(
        title,
        url,
        &settings,
        (gpu_context, gpu_api),
        anime4k_tier,
        resume_seconds,
    ) {
        Ok(created) => created,
        Err(err) => {
            let reason = describe_error(&err);
            eprintln!("[ani-qt] 内嵌播放器初始化失败：{reason}");
            notify(StartEvent::Failed(format!(
                "内嵌播放器初始化失败：{reason}"
            )));
            return;
        }
    };
    if !start_applied {
        resume_fallback = resume_seconds;
    }
    if let Err(err) = mpv.command("loadfile", &load_args) {
        eprintln!("[ani-qt] 内嵌播放器加载失败：{}", describe_error(&err));
        notify(StartEvent::Failed(failure_message(
            title,
            &describe_error(&err),
        )));
        terminate(mpv);
        return;
    }
    let inhibitor = ScreenInhibitor::new();

    let fallback_duration = resume.map(|progress| progress.duration);
    let mut tracker = ProgressTracker::new(
        resume.map(|progress| progress.seconds as f64),
        None,
        fallback_duration,
        Instant::now(),
    );
    let mut guard = Some(guard);
    let mut ready = false;
    let mut last_cache_ranges_poll = Instant::now();
    let mut failure: Option<String> = None;
    let mut reached_eof = false;
    let mut next_sub_id = 0u64;
    let mut selected = false;
    let mut late_held: Vec<SubtitleAssets> = Vec::new();
    let mut load_attempts = 0usize;
    let mut http_error: Option<String> = None;
    // mpv 的错误日志是「为什么打不开」最直接的证据；失败提示会带上它。
    let mut log_hint: Option<String> = None;

    loop {
        if session.cancel().is_cancelled() || session.proxy_stop.load(Ordering::Acquire) {
            break;
        }
        while let Ok(control) = control_rx.try_recv() {
            match control {
                Control::TogglePause => {
                    let paused = session.is_paused();
                    if let Err(err) = mpv.set_property("pause", !paused) {
                        eprintln!("[ani-qt] 内嵌播放器切换暂停失败：{err}");
                    }
                }
                Control::SetPaused(paused) => {
                    if let Err(err) = mpv.set_property("pause", paused) {
                        eprintln!("[ani-qt] 内嵌播放器设置暂停失败：{err}");
                    }
                    session.set_paused(paused);
                }
                Control::SeekAbsolute(seconds) => {
                    let target = format!("{seconds:.3}");
                    if let Err(err) = mpv.command("seek", &[&target, "absolute"]) {
                        eprintln!("[ani-qt] 内嵌播放器跳转失败：{err}");
                    }
                }
                Control::SetVolume(volume) => {
                    if let Err(err) = mpv.set_property("volume", volume) {
                        eprintln!("[ani-qt] 内嵌播放器调音量失败：{err}");
                    }
                }
                Control::SetMuted(muted) => {
                    if let Err(err) = mpv.set_property("mute", muted) {
                        eprintln!("[ani-qt] 内嵌播放器切换静音失败：{err}");
                    }
                }
                Control::SetSpeed(speed) => {
                    if let Err(err) = mpv.set_property("speed", speed) {
                        eprintln!("[ani-qt] 内嵌播放器改倍速失败：{err}");
                    }
                    session.set_speed(speed);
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
                        eprintln!("[ani-qt] 内嵌播放器切换轨道失败（{name}={id}）：{err}");
                    }
                    session.set_tracks(track_snapshot(&mpv));
                }
                Control::SubtitleStyle(style) => apply_subtitle_style(&mpv, &style),
                Control::SetAnime4k(mode) => {
                    anime4k_requested = mode;
                    let decision = anime4k::resolve(mode, &anime4k_ctx);
                    if decision.tier != anime4k_tier {
                        apply_anime4k(&mpv, decision.tier);
                        anime4k_tier = decision.tier;
                    }
                    session.set_anime4k_status(decision.tier, decision.reason);
                }
                Control::SetColorTarget(target) => {
                    if let Some(target) = color::target_update(current_target, target) {
                        apply_color_target(&mpv, target);
                        current_target = Some(target);
                    }
                }
                Control::Quit => {
                    let _ = mpv.command("quit", &[]);
                }
            }
        }
        // 视口 / 窗口尺寸变化（含换屏）后重新评估自动档位；手动档位不受影响。
        let ctx = anime4k_context(&session, backend, software_reason.is_some());
        if ctx != anime4k_ctx {
            anime4k_ctx = ctx;
            if anime4k_requested == Anime4kMode::Auto {
                let decision = anime4k::resolve(anime4k_requested, &ctx);
                if decision.tier != anime4k_tier {
                    eprintln!(
                        "[ani-qt] 自动超分 → {}（{}）",
                        decision.tier.label(),
                        decision.reason
                    );
                    apply_anime4k(&mpv, decision.tier);
                    anime4k_tier = decision.tier;
                }
                session.set_anime4k_status(decision.tier, decision.reason);
            }
        }
        // 只有 mpv 的客户端真的连上代理（发来第一个请求），WAYLAND_SOCKET
        // 才能安全恢复。不能按时间到期：慢网络下 mpv 可能几十秒才建连，
        // 提前恢复会让它连上真实合成器，弹出第二个播放器窗口。
        if guard.is_some() && session.wayland_connected() {
            eprintln!("[ani-qt] 内嵌播放器已连上 Wayland 代理，恢复 WAYLAND_SOCKET");
            guard.take();
        }
        if ready {
            if let Some(late) = &late {
                if let Some(assets) = take_slot(&late.slot) {
                    if !assets.is_empty() {
                        match attach_subtitles(
                            &mpv,
                            &assets,
                            &mut next_sub_id,
                            &settings.sub_name_tags,
                            &mut selected,
                        ) {
                            None => {
                                eprintln!("[ani-qt] 字幕：播放中补挂 {} 条", assets.tracks().len())
                            }
                            Some(note) => eprintln!("[ani-qt] 字幕：播放中补挂失败：{note}"),
                        }
                        session.set_tracks(track_snapshot(&mpv));
                    }
                    late_held.push(assets);
                }
            }
        }
        if ready && last_cache_ranges_poll.elapsed() >= CACHE_RANGES_POLL {
            last_cache_ranges_poll = Instant::now();
            session.set_cache_ranges(read_cache_ranges(&mpv));
        }
        match mpv.wait_event(EVENT_TIMEOUT) {
            None => {}
            Some(Ok(Event::FileLoaded)) => {
                if ready {
                    continue;
                }
                let note = subtitles.as_ref().and_then(|assets| {
                    attach_subtitles(
                        &mpv,
                        assets,
                        &mut next_sub_id,
                        &settings.sub_name_tags,
                        &mut selected,
                    )
                });
                if let Some(seconds) = resume_fallback.take() {
                    let target = format!("{seconds}.000");
                    if let Err(err) = mpv.command("seek", &[&target, "absolute"]) {
                        eprintln!("[ani-qt] 恢复播放进度失败（只记日志）：{err}");
                    }
                }
                session.set_tracks(track_snapshot(&mpv));
                session.set_chapters(chapter_snapshot(&mpv));
                set_video_bitrate(&mpv, &session);
                ready = true;
                inhibitor.set_active(!session.is_paused());
                notify(StartEvent::Ready {
                    subtitle_note: note,
                });
            }
            Some(Ok(Event::PropertyChange { name, change, .. })) => match (name, change) {
                ("time-pos", PropertyData::Double(position)) => {
                    session.set_position(valid_seconds(position));
                    tracker.update_values(valid_seconds(position), None);
                }
                ("duration", PropertyData::Double(duration)) => {
                    session.set_duration(valid_seconds(duration));
                    tracker.update_values(None, valid_seconds(duration));
                }
                ("pause", PropertyData::Flag(paused)) => {
                    session.set_paused(paused);
                    // 和外部 mpv 的 stop-screensaver=yes 一致：暂停即放开抑制。
                    if ready {
                        inhibitor.set_active(!paused);
                    }
                }
                // mpv 原生键位（↑↓ / m / `[` `]`）也能调音量、静音、倍速：
                // 同步回会话，界面据此显示（键位交给 mpv 时尤其重要）。
                ("volume", PropertyData::Double(volume)) => {
                    session.set_volume(volume.round().clamp(0.0, 100.0) as i32);
                }
                ("mute", PropertyData::Flag(muted)) => session.set_muted(muted),
                ("speed", PropertyData::Double(speed)) => session.set_speed(speed),
                ("video-bitrate", PropertyData::Double(bits_per_second)) => {
                    session.set_video_bitrate_bps(bits_per_second);
                }
                ("video-bitrate", PropertyData::Int64(bits_per_second)) => {
                    session.set_video_bitrate_bps(bits_per_second as f64);
                }
                // 缓冲 / 跳转 / 起播前核心空闲：界面据此显示加载环，而不是停在旧画面。
                ("paused-for-cache", PropertyData::Flag(buffering)) => {
                    session.set_paused_for_cache(buffering);
                }
                ("seeking", PropertyData::Flag(seeking)) => session.set_seeking(seeking),
                ("core-idle", PropertyData::Flag(idle)) => session.set_core_idle(idle),
                ("eof-reached", PropertyData::Flag(reached)) => session.set_eof_reached(reached),
                ("vo-configured", PropertyData::Flag(true)) => {
                    if !session.wayland_connected() {
                        // VO 配置成功却没走过内嵌代理：mpv 连到了别的地方，
                        // 画面不可能进 ani-qt 窗口。中止，绝不留黑浮层。
                        failure = Some(failure_message(
                            title,
                            "播放器没有接管内嵌画面（渲染器异常）",
                        ));
                        break;
                    }
                    guard.take();
                }
                _ => {}
            },
            Some(Ok(Event::LogMessage { prefix, text, .. })) => {
                // HTTP 状态码只出现在日志里；只留状态码，不碰后面的 URL。
                if let Some(reason) = crate::player::ipc::http_failure_from_text(text) {
                    http_error = Some(reason);
                }
                // 起播前的错误日志才归因于这一次加载；就绪后的日志（字幕 /
                // 音频设备等）与「为什么打不开」无关。着色器编译失败例外：
                // 它只出现在 VO 日志里，起播后也要留证据。
                if !ready || text.contains("shader") || text.contains("glsl") {
                    eprintln!("[ani-qt] mpv {prefix}: {}", sanitize_log_line(text));
                    if !ready {
                        if let Some(hint) = hint_from_log(text) {
                            log_hint = Some(hint);
                        }
                    }
                }
            }
            Some(Ok(Event::EndFile(reason))) => {
                if reason == libmpv2_sys::mpv_end_file_reason_MPV_END_FILE_REASON_EOF {
                    reached_eof = true;
                    break;
                }
                // 首次打不开多半是 CDN 还没准备好签名直链（403），
                // 同一个链接立刻重来通常就能播（见 ADR 0007）。
                if reason == libmpv2_sys::mpv_end_file_reason_MPV_END_FILE_REASON_ERROR
                    && !ready
                    && load_attempts < crate::player::ipc::LOAD_RETRIES
                {
                    let delay = crate::player::ipc::retry_delay(load_attempts);
                    load_attempts += 1;
                    eprintln!(
                        "[ani-qt] 内嵌播放加载失败（第 {load_attempts} 次），{delay:?} 后用同一链接重试"
                    );
                    http_error = None;
                    log_hint = None;
                    if !crate::session::download::sleep_cancellable(session.cancel(), delay) {
                        break;
                    }
                    if let Err(err) = mpv.command("loadfile", &load_args) {
                        failure = Some(failure_message(
                            title,
                            &format!("无法重新加载：{}", describe_error(&err)),
                        ));
                        break;
                    }
                    continue;
                }
                if !ready && reason == libmpv2_sys::mpv_end_file_reason_MPV_END_FILE_REASON_ERROR {
                    let reason = match http_error.take() {
                        Some(detail) => format!("链接加载失败（HTTP {detail}）"),
                        None => "链接加载失败".to_string(),
                    };
                    failure = Some(failure_message(title, &reason));
                }
                break;
            }
            Some(Ok(Event::Shutdown)) => break,
            Some(Ok(_)) => {}
            Some(Err(err)) => {
                // libmpv2 的 wait_event 会把 `END_FILE(reason=error)` 的非零
                // error 直接转成 Err（见该 crate 的实现），所以真正的「打不开
                // 链接」都落在这一支，而不是上面的 EndFile 分支。
                if !ready
                    && is_retryable_load_error(&err)
                    && load_attempts < crate::player::ipc::LOAD_RETRIES
                {
                    let delay = crate::player::ipc::retry_delay(load_attempts);
                    load_attempts += 1;
                    eprintln!(
                        "[ani-qt] 内嵌播放加载失败（{}，第 {load_attempts} 次），{delay:?} 后用同一链接重试",
                        describe_error(&err)
                    );
                    http_error = None;
                    log_hint = None;
                    if !crate::session::download::sleep_cancellable(session.cancel(), delay) {
                        break;
                    }
                    if let Err(err) = mpv.command("loadfile", &load_args) {
                        failure = Some(failure_message(
                            title,
                            &format!("无法重新加载：{}", describe_error(&err)),
                        ));
                        break;
                    }
                    continue;
                }
                if !ready {
                    let reason = failure_reason(&err, http_error.take(), log_hint.take());
                    // 界面上给人话，stderr 保留原始错误码，方便对照 mpv 文档排查。
                    eprintln!("[ani-qt] 内嵌播放失败原因：{reason}（mpv: {err:?}）");
                    failure = Some(failure_message(title, &reason));
                }
                break;
            }
        }

        if let Some(progress) = tracker.maybe_emit(Instant::now()) {
            notify(StartEvent::Progress { progress });
        }
    }

    if let Some(progress) = tracker.maybe_emit(Instant::now()) {
        notify(StartEvent::Progress { progress });
    }
    if ready {
        notify(StartEvent::Stopped {
            progress: tracker.final_progress(),
            end: if reached_eof {
                crate::player::EndReason::Eof
            } else if session.cancel().is_cancelled() {
                crate::player::EndReason::Stopped
            } else {
                crate::player::EndReason::Unknown
            },
        });
    } else if let Some(failure) = failure {
        notify(StartEvent::Failed(failure));
    } else if session.cancel().is_cancelled() {
        notify(StartEvent::Cancelled);
    } else if let Some(reason) = session.proxy_error() {
        notify(StartEvent::Failed(failure_message(title, &reason)));
    } else {
        notify(StartEvent::Failed(failure_message(title, "播放提前结束")));
    }

    drop(late_held);
    drop(late);
    drop(subtitles);
    terminate(mpv);
}

/// 失败提示条文案：原因在前，文件名在后。
///
/// 提示条单行显示、右侧截断；文件名往往很长，放后面才不会把真正的原因挤掉。
fn failure_message(title: &str, reason: &str) -> String {
    format!("内嵌播放器播放失败：{reason}（「{title}」）")
}

/// 一次失败的原因：HTTP 状态最具体，其次是 mpv 的日志，最后按错误码兜底。
fn failure_reason(err: &Error, http: Option<String>, hint: Option<String>) -> String {
    if let Some(status) = http {
        return format!("链接加载失败（HTTP {status}）");
    }
    hint.unwrap_or_else(|| describe_error(err))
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
fn create_mpv(
    title: &str,
    url: &str,
    settings: &SessionSettings,
    gpu: (&str, &str),
    anime4k_tier: Anime4kMode,
    start_at: Option<u64>,
) -> Result<(Mpv, Option<color::ColorTarget>, bool), libmpv2::Error> {
    let user_conf = settings.conf.as_deref().map(conf::Parsed::load);
    let (demuxer_max_bytes, demuxer_max_back_bytes) = resolve_demuxer_limits(
        url,
        settings.demuxer_max_bytes,
        settings.demuxer_max_back_bytes,
        |name| {
            user_conf.as_ref().is_some_and(|parsed| {
                parsed
                    .options
                    .iter()
                    .any(|(key, _)| key.eq_ignore_ascii_case(name))
            })
        },
    );
    let hwdec = std::env::var("ANI_HWDEC").unwrap_or_else(|_| "auto-safe".to_owned());
    // 合成器首选色彩；播放窗口出现在另一个 output 后由 C++ presenter 更新。
    let preferred = color::preferred_target();
    let mut start_applied = false;
    let mpv = Mpv::with_initializer(|init| {
        // 先应用用户配置，再写内嵌固定项：固定的 vo / gpu / 输入配置永远赢。
        if let Some(parsed) = &user_conf {
            for (name, value) in &parsed.options {
                // 单条写错（未知选项 / 非法值）只跳过，不阻断播放。
                if let Err(err) = init.set_option(name.as_str(), value.as_str()) {
                    eprintln!("[ani-qt] embed-mpv.conf 忽略选项「{name}」：{err}");
                }
            }
        }
        let (gpu_context, gpu_api) = gpu;
        for (name, value) in [
            ("vo", "gpu-next"),
            ("gpu-context", gpu_context),
            ("gpu-api", gpu_api),
            // mpv 的 surface 是代理造的，image description 由 ani-qt 设到真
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
            // 保留 mpv 默认键位；ani-qt 自己的 embed-input.conf 叠加在上面。
            // 不读用户 input.conf / 脚本。
            ("input-default-bindings", "yes"),
            // 键盘事件不由 mpv 自己的 VO 接收。
            ("input-vo-keyboard", "no"),
            ("osd-level", "0"),
            ("config", "no"),
            ("idle", "yes"),
            ("force-window", "yes"),
            // 屏幕抑制由 ani-qt 自己持有：内嵌 mpv 的 surface 不交给合成器，
            // 它的 idle-inhibit 建立不起来（见 player/screensaver.rs）。
            ("stop-screensaver", "no"),
            ("audio-display", "no"),
            ("sub-auto", "no"),
            // 播放窗口由 ani-qt 决定尺寸：mpv 必须按 configure 的整窗出帧，
            // 由它在 buffer 内部留黑边；否则 mpv 会为保持视频比例自行改变
            // 窗口尺寸（如 640x360 被改成 640x1138），C++ 再按整窗拉伸 viewport
            // 就会把画面压扁 / 拉长。
            ("keepaspect-window", "no"),
            // 播完停在最后一帧，不卸载文件：播放页据此显示「播放结束 / 重播」，
            // 而不是把原生 surface 拆掉、露出透明窗口。
            ("keep-open", "yes"),
        ] {
            if let Err(err) = init.set_option(name, value) {
                eprintln!("[ani-qt] 内嵌播放器固定选项「{name}={value}」设置失败：{err}");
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
                    eprintln!("[ani-qt] 内嵌播放器固定选项「{name}={value}」设置失败：{err}");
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
            if user_conf
                .as_ref()
                .is_some_and(|parsed| parsed.options.iter().any(|(key, _)| key == name))
            {
                continue;
            }
            if let Err(err) = init.set_option(name, value) {
                eprintln!("[ani-qt] 内嵌播放器弱网选项「{name}」设置失败：{err}");
            }
        }
        if let Some(wait) = settings.cache_pause_wait {
            if let Err(err) = init.set_option("cache-pause-wait", wait.to_string().as_str()) {
                eprintln!("[ani-qt] 内嵌播放器 cache-pause-wait 设置失败：{err}");
            }
        }
        for (name, bytes) in [
            ("demuxer-max-bytes", demuxer_max_bytes),
            ("demuxer-max-back-bytes", demuxer_max_back_bytes),
        ] {
            if let Some(bytes) = bytes {
                if let Err(err) = init.set_option(name, bytes.to_string().as_str()) {
                    eprintln!("[ani-qt] 内嵌播放器 {name} 设置失败：{err}");
                }
            }
        }
        for (name, value) in http_header_options(&settings.http_headers) {
            if let Err(err) = init.set_option(name, value.as_str()) {
                eprintln!("[ani-qt] 内嵌播放器请求头「{name}」设置失败：{err}");
            }
        }
        // 内置预设开启时覆盖 embed-mpv.conf 的 glsl-shaders；关闭时保留用户配置。
        match anime4k::option_value(anime4k_tier) {
            Ok(Some(value)) => {
                // 着色器坏掉只应「没有效果」，不能连带把视频也拦下来。
                match init.set_option("glsl-shaders", value.as_str()) {
                    Ok(()) => eprintln!("[ani-qt] 内置 {} 已启用", anime4k_tier.label()),
                    Err(err) => eprintln!("[ani-qt] 内置 Anime4K 设置失败：{err}"),
                }
            }
            Ok(None) => {}
            Err(err) => eprintln!("[ani-qt] 内置 Anime4K 不可用：{err}"),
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
        if let Some(input_conf) = &settings.input_conf {
            if input_conf.is_file() {
                let path = input_conf.to_string_lossy();
                init.set_option("input-conf", path.as_ref())?;
            }
        }
        // 首选语言交给 mpv，加载文件时自动选轨；空串表示不指定，保持 mpv 默认。
        if !settings.audio_lang.is_empty() {
            init.set_option("alang", settings.audio_lang.as_str())?;
        }
        if !settings.sub_lang.is_empty() {
            init.set_option("slang", settings.sub_lang.as_str())?;
        }
        // 续播在加载阶段定位；容器头仍会从 0 读取。
        if let Some(seconds) = start_at {
            // mpv 的 start 选项只接受字符串格式，传 double 会报 OPTION_NOT_FOUND。
            match init.set_option("start", seconds.to_string().as_str()) {
                Ok(()) => start_applied = true,
                Err(err) => eprintln!("[ani-qt] 设置续播起点失败，改用加载后 seek：{err}"),
            }
        }
        Ok(())
    })?;
    if let Some(parsed) = &user_conf {
        eprintln!(
            "[ani-qt] embed-mpv.conf 已读取 {} 项（忽略内嵌必需项 {} 项）",
            parsed.options.len(),
            parsed.ignored
        );
        for warning in &parsed.warnings {
            eprintln!("[ani-qt] embed-mpv.conf：{warning}");
        }
    }
    mpv.set_property("force-media-title", title)?;
    // 音量 / 静音 / 倍速 / 字幕样式在建 mpv 时一次设好，避免首帧先按默认值闪一下。
    mpv.set_property("volume", i64::from(settings.volume))?;
    mpv.set_property("mute", settings.muted)?;
    mpv.set_property("speed", settings.speed)?;
    apply_subtitle_style(&mpv, &settings.subtitles);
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
    Ok((mpv, preferred, start_applied))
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
fn apply_anime4k(mpv: &Mpv, mode: Anime4kMode) {
    let result = match anime4k::option_value(mode) {
        Ok(Some(value)) => mpv.command("change-list", &["glsl-shaders", "set", &value]),
        Ok(None) => mpv.command("change-list", &["glsl-shaders", "clr", ""]),
        Err(err) => {
            eprintln!("[ani-qt] 内置 Anime4K 不可用：{err}");
            return;
        }
    };
    if let Err(err) = result {
        eprintln!("[ani-qt] 切换 {} 失败：{err}", mode.label());
    }
}

/// 把首选 target 写进 mpv；单项失败只记日志，不中断播放。
fn apply_color_target(mpv: &Mpv, target: color::ColorTarget) {
    let set = |name: &str, result: Result<(), libmpv2::Error>| {
        if let Err(err) = result {
            eprintln!("[ani-qt] 内嵌播放器设置 {name} 失败：{err}");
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
        "[ani-qt] 内嵌播放器色彩 target 更新：primaries={} transfer={} peak={}",
        color::primaries_name(target.primaries).unwrap_or("unknown"),
        color::transfer_name(target.transfer).unwrap_or("unknown"),
        target.max_luminance
    );
}

/// 内嵌渲染后端（`gpu-context` + `gpu-api`）。
///
/// 默认跟随设置（Vulkan）；`KICHI_EMBED_GPU` 可强制覆盖，方便对比与排查。
fn gpu_backend(use_vulkan: bool) -> (&'static str, &'static str) {
    let override_value = std::env::var("ANI_EMBED_GPU")
        .ok()
        .or_else(|| std::env::var("KICHI_EMBED_GPU").ok());
    let backend = parse_gpu_backend(override_value.as_deref(), use_vulkan);
    if let Some(value) = override_value {
        if !value.eq_ignore_ascii_case("vulkan") && !value.eq_ignore_ascii_case("opengl") {
            eprintln!(
                "[ani-qt] 无法识别 KICHI_EMBED_GPU={value}，按设置使用 {}",
                backend.1
            );
        }
    }
    eprintln!("[ani-qt] 内嵌播放渲染后端：{}", backend.1);
    backend
}

/// 自动选档所需的当前输出尺寸：视口逻辑尺寸 × devicePixelRatio。
///
/// 视口尚未到达时宽高为 0，由 [`anime4k::resolve`] 按 1080p 默认处理，
/// 视口到达后 mpv 事件循环会再算一次。
fn anime4k_context(
    session: &Session,
    backend: anime4k::RenderBackend,
    software: bool,
) -> anime4k::AutoContext {
    let viewport = *session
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
            eprintln!("[ani-qt] 内嵌播放器设置字幕 {name} 失败：{err}");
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
            eprintln!("[ani-qt] 字幕：sub-add 失败：{err}");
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
        eprintln!("[ani-qt] 字幕：已挂载 {} 条", assets.tracks().len());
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
        describe_error, failure_message, failure_reason, hint_from_log, http_header_options,
        is_retryable_load_error, merge_ranges, parse_gpu_backend, resolve_demuxer_limits,
        sanitize_log_line, video_resolution, STREAM_DEMUXER_MAX_BACK_BYTES,
        STREAM_DEMUXER_MAX_BYTES,
    };
    use libmpv2::{mpv_error, Error};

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
