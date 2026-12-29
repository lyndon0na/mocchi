//! 内嵌链路运行期自检（默认 ignored）。
//!
//! `cargo test embed::tests -- --ignored --nocapture`
//!
//! 需要当前会话有 `WAYLAND_DISPLAY` 与 ffmpeg。mpv 连的是进程内代理，
//! 不会在桌面上开窗口；资源无音轨，不会出声。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use super::{
    available, cache_ranges_to_json, engine_creations, frame_pending, is_active, set_anime4k,
    set_paused, set_viewport, start, stop, take_frame, Anime4kMode, SessionSettings, SubtitleStyle,
    TrackKind,
};
use crate::player::subtitles::SubtitleAssets;
use crate::player::{EndReason, PlaybackExtras, PlaybackProgress, StartEvent};
use crate::session::download::Cancel;

#[test]
fn cache_ranges_are_normalized_by_duration() {
    let ranges = vec![(0.0, 30.0), (90.0, 100.0)];
    assert_eq!(
        cache_ranges_to_json(&ranges, 100.0),
        "[[0.000000,0.300000],[0.900000,1.000000]]"
    );
}

#[test]
fn cache_ranges_skip_invalid_without_dangling_commas() {
    // 中间区间无效被跳过时，不能留下多余的逗号导致 QML 端 JSON.parse 失败。
    let ranges = vec![(0.0, 10.0), (10.0, 10.0), (20.0, 20.0), (40.0, 50.0)];
    assert_eq!(
        cache_ranges_to_json(&ranges, 100.0),
        "[[0.000000,0.100000],[0.400000,0.500000]]"
    );
}

#[test]
fn cache_ranges_clamp_to_track_and_handle_empty() {
    let ranges = vec![(-10.0, 5.0), (95.0, 200.0)];
    assert_eq!(
        cache_ranges_to_json(&ranges, 100.0),
        "[[0.000000,0.050000],[0.950000,1.000000]]"
    );
    assert_eq!(cache_ranges_to_json(&[], 100.0), "[]");
}

#[test]
fn buffering_covers_cache_seek_and_startup_but_not_user_pause() {
    let session = super::Session::new(Arc::new(Cancel::default()));
    assert!(!session.buffering());

    // 起播前核心空闲算加载；用户手动暂停不算。
    session.set_core_idle(true);
    assert!(session.buffering());
    session.set_paused(true);
    assert!(!session.buffering());

    // 等缓存是 mpv 自己因缓冲不足暂停，和用户暂停无关。
    session.set_paused_for_cache(true);
    assert!(session.buffering());
    session.set_paused(false);
    session.set_paused_for_cache(false);
    assert!(session.buffering());

    // 跳转中也显示加载环。
    session.set_core_idle(false);
    session.set_seeking(true);
    assert!(session.buffering());
    session.set_seeking(false);
    assert!(!session.buffering());
}

#[test]
#[ignore = "需要 Wayland 会话与 ffmpeg；手动运行，验证 HDR 资源能出 10bit 帧"]
fn embedded_pipeline_delivers_hdr_frame() {
    if let Err(reason) = available() {
        eprintln!("跳过：{reason}");
        return;
    }

    let dir = std::env::temp_dir().join(format!("mocchi-embed-hdr-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("创建测试目录失败");
    let clip = dir.join("hdr.mkv");
    let status = std::process::Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=30:duration=2",
            "-c:v",
            "libx265",
            "-pix_fmt",
            "yuv420p10le",
            "-color_primaries",
            "bt2020",
            "-color_trc",
            "smpte2084",
            "-colorspace",
            "bt2020nc",
            "-x265-params",
            "log-level=error:colorprim=bt2020:transfer=smpte2084:\
             colormatrix=bt2020nc:\
             master-display=G(13250,34500)B(7500,3000)R(34000,16000)\
             WP(15635,16450)L(10000000,1):max-cll=1000,400",
            "-an",
        ])
        .arg(&clip)
        .status()
        .expect("无法运行 ffmpeg");
    assert!(status.success(), "生成 HDR 测试片失败");

    let cancel = Arc::new(Cancel::default());
    let (tx, rx) = mpsc::channel();
    let url = format!("file://{}", clip.display());
    start(
        &url,
        "embed-hdr-test",
        cancel.clone(),
        PlaybackExtras::default(),
        SessionSettings::new(
            0,
            true,
            1.0,
            SubtitleStyle::default(),
            String::new(),
            String::new(),
            Vec::new(),
        ),
        move |event| {
            let _ = tx.send(event);
        },
    )
    .expect("内嵌会话启动失败");
    set_viewport(640, 360, 1.0);

    let deadline = Instant::now() + Duration::from_secs(30);
    let mut ready = false;
    let mut frame = None;
    while Instant::now() < deadline {
        while let Ok(event) = rx.try_recv() {
            match event {
                StartEvent::Ready { .. } => ready = true,
                StartEvent::Failed(reason) => panic!("播放失败：{reason}"),
                StartEvent::Cancelled => panic!("会话被意外取消"),
                StartEvent::Progress { .. } | StartEvent::Stopped { .. } => {}
            }
        }
        if ready {
            if let Some(actual) = take_frame() {
                frame = Some(actual);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    let frame = frame.expect("30 秒内没有收到 HDR 画面帧");
    eprintln!(
        "[embed-test] hdr frame {}x{} fourcc=0x{:08x} modifier=0x{:x} planes={} shm={}",
        frame.width,
        frame.height,
        frame.fourcc,
        frame.modifier,
        frame.planes.len(),
        frame.pixels.is_some()
    );

    stop();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if !is_active() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!is_active(), "停止后会话仍留在登记表");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "需要 Wayland 会话与 ffmpeg；手动运行"]
fn embedded_pipeline_delivers_a_frame() {
    if let Err(reason) = available() {
        eprintln!("跳过：{reason}");
        return;
    }

    let dir = std::env::temp_dir().join(format!("mocchi-embed-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("创建测试目录失败");
    let clip = dir.join("clip.mp4");
    let status = std::process::Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=blue:s=320x180:d=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-an",
        ])
        .arg(&clip)
        .status()
        .expect("无法运行 ffmpeg");
    assert!(status.success(), "生成测试片失败");

    let cancel = Arc::new(Cancel::default());
    let (tx, rx) = mpsc::channel();
    let url = format!("file://{}", clip.display());
    start(
        &url,
        "embed-test",
        cancel.clone(),
        PlaybackExtras::default(),
        SessionSettings::new(
            0,
            true,
            1.0,
            SubtitleStyle::default(),
            String::new(),
            String::new(),
            Vec::new(),
        ),
        move |event| {
            let _ = tx.send(event);
        },
    )
    .expect("内嵌会话启动失败");
    // 没有界面时手动给一个视口，代理才知道该让 mpv 画多大。
    set_viewport(640, 360, 1.0);

    let deadline = Instant::now() + Duration::from_secs(20);
    let mut ready = false;
    let mut frame = None;
    while Instant::now() < deadline {
        while let Ok(event) = rx.try_recv() {
            match event {
                StartEvent::Ready { .. } => ready = true,
                StartEvent::Failed(reason) => panic!("播放失败：{reason}"),
                StartEvent::Cancelled => panic!("会话被意外取消"),
                StartEvent::Progress { .. } | StartEvent::Stopped { .. } => {}
            }
        }
        if ready && frame_pending() {
            frame = take_frame();
            if frame.is_some() {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    let mut frame = frame.expect("20 秒内没有收到画面帧");
    eprintln!(
        "[embed-test] frame {}x{} fourcc=0x{:08x} modifier=0x{:x} planes={} shm={}",
        frame.width,
        frame.height,
        frame.fourcc,
        frame.modifier,
        frame.planes.len(),
        frame.pixels.is_some()
    );
    assert!(frame.width > 0 && frame.height > 0, "画面尺寸为 0");
    assert!(
        frame.pixels.is_some() || !frame.planes.is_empty(),
        "帧既没有像素也没有 dmabuf"
    );
    frame.mark_displayed();
    drop(frame);

    stop();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if !is_active() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!is_active(), "停止后会话仍留在登记表");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "需要 Wayland 会话与 ffmpeg；手动运行，验证内置 Anime4K 链路能出画面"]
fn embedded_pipeline_with_anime4k_delivers_frame() {
    if let Err(reason) = available() {
        eprintln!("跳过：{reason}");
        return;
    }

    let dir = std::env::temp_dir().join(format!("mocchi-anime4k-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("创建测试目录失败");
    let clip = dir.join("clip.mp4");
    let status = std::process::Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=30:duration=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-an",
        ])
        .arg(&clip)
        .status()
        .expect("无法运行 ffmpeg");
    assert!(status.success(), "生成测试片失败");

    let cancel = Arc::new(Cancel::default());
    let (tx, rx) = mpsc::channel();
    let url = format!("file://{}", clip.display());
    let mut settings = SessionSettings::new(
        0,
        true,
        1.0,
        SubtitleStyle::default(),
        String::new(),
        String::new(),
        Vec::new(),
    );
    settings.anime4k = Anime4kMode::A;
    start(
        &url,
        "anime4k-test",
        cancel.clone(),
        PlaybackExtras::default(),
        settings,
        move |event| {
            let _ = tx.send(event);
        },
    )
    .expect("内嵌会话启动失败");
    // 320x180 → 640x360，确保 Anime4K 的 x2 放大链路真的执行。
    set_viewport(640, 360, 1.0);

    let deadline = Instant::now() + Duration::from_secs(30);
    let mut ready = false;
    let mut frame = None;
    while Instant::now() < deadline {
        while let Ok(event) = rx.try_recv() {
            match event {
                StartEvent::Ready { .. } => ready = true,
                StartEvent::Failed(reason) => panic!("播放失败：{reason}"),
                StartEvent::Cancelled => panic!("会话被意外取消"),
                StartEvent::Progress { .. } | StartEvent::Stopped { .. } => {}
            }
        }
        if ready {
            if let Some(actual) = take_frame() {
                frame = Some(actual);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    let mut frame = frame.expect("30 秒内没有收到 Anime4K 画面帧");
    eprintln!(
        "[embed-test] anime4k frame {}x{} fourcc=0x{:08x} planes={}",
        frame.width,
        frame.height,
        frame.fourcc,
        frame.planes.len()
    );
    frame.mark_displayed();
    drop(frame);

    // 播放中切档：先关掉，再换到 C，确认滤镜链能重建且继续出帧。
    set_anime4k(Anime4kMode::Off);
    std::thread::sleep(Duration::from_millis(200));
    while take_frame().is_some() {}
    set_anime4k(Anime4kMode::C);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut switched = None;
    while Instant::now() < deadline {
        if let Some(actual) = take_frame() {
            switched = Some(actual);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut switched = switched.expect("切换 Anime4K 后 10 秒内没有新画面");
    eprintln!(
        "[embed-test] anime4k switched frame {}x{} planes={}",
        switched.width,
        switched.height,
        switched.planes.len()
    );
    switched.mark_displayed();
    drop(switched);

    stop();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if !is_active() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!is_active(), "停止后会话仍留在登记表");
    let _ = std::fs::remove_dir_all(&dir);
}

fn make_clip(
    dir: &std::path::Path,
    name: &str,
    color: &str,
    size: &str,
    seconds: u8,
) -> std::path::PathBuf {
    let clip = dir.join(name);
    let video = format!("color=c={color}:s={size}:r=25:d={seconds}");
    let tone_a = format!("sine=frequency=440:sample_rate=44100:duration={seconds}");
    let tone_b = format!("sine=frequency=880:sample_rate=44100:duration={seconds}");
    let status = std::process::Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            &video,
            "-f",
            "lavfi",
            "-i",
            &tone_a,
            "-f",
            "lavfi",
            "-i",
            &tone_b,
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-map",
            "2:a:0",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "64k",
            "-metadata:s:a:0",
            "language=eng",
            "-metadata:s:a:1",
            "language=jpn",
            "-shortest",
        ])
        .arg(&clip)
        .status()
        .expect("无法运行 ffmpeg");
    assert!(status.success(), "生成测试片失败：{name}");
    clip
}

fn wait_ready(rx: &mpsc::Receiver<StartEvent>, timeout: Duration, label: &str) {
    let deadline = Instant::now() + timeout;
    let mut ready = false;
    while Instant::now() < deadline {
        while let Ok(event) = rx.try_recv() {
            match event {
                StartEvent::Ready { .. } => ready = true,
                StartEvent::Failed(reason) => panic!("{label} 播放失败：{reason}"),
                StartEvent::Cancelled => panic!("{label} 会话被意外取消"),
                StartEvent::Progress { .. } | StartEvent::Stopped { .. } => {}
            }
        }
        if ready {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("{label} 在 {timeout:?} 内未就绪");
}

fn wait_frame(timeout: Duration, label: &str) -> super::Frame {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(frame) = take_frame() {
            return frame;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("{label} 在 {timeout:?} 内没有画面帧");
}

fn wait_inactive(timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if !is_active() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!is_active(), "停止后会话仍留在登记表");
}

#[cfg(target_os = "linux")]
fn wait_engine_threads_gone(timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        let (mpv, proxy, _) = thread_snapshot();
        if mpv == 0 && proxy == 0 {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "退出播放器后引擎线程没有结束：mpv={mpv}, proxy={proxy}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_paused(expected: bool, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if super::is_paused() == expected {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(super::is_paused(), expected);
}

fn start_session(
    url: &str,
    title: &str,
    settings: SessionSettings,
    extras: PlaybackExtras,
) -> mpsc::Receiver<StartEvent> {
    let (tx, rx) = mpsc::channel();
    start(
        url,
        title,
        Arc::new(Cancel::default()),
        extras,
        settings,
        move |event| {
            let _ = tx.send(event);
        },
    )
    .expect("内嵌会话启动失败");
    rx
}

#[cfg(target_os = "linux")]
fn thread_snapshot() -> (usize, usize, usize) {
    let mut mpv_threads = 0;
    let mut proxy_threads = 0;
    let mut total = 0;
    if let Ok(entries) = std::fs::read_dir("/proc/self/task") {
        for entry in entries.flatten() {
            total += 1;
            if let Ok(name) = std::fs::read_to_string(entry.path().join("comm")) {
                match name.trim() {
                    "mocchi-embed-mp" => mpv_threads += 1,
                    "mocchi-wl-proxy" => proxy_threads += 1,
                    _ => {}
                }
            }
        }
    }
    (mpv_threads, proxy_threads, total)
}

#[cfg(target_os = "linux")]
fn rss_kb() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    status
        .lines()
        .find_map(|line| {
            line.strip_prefix("VmRSS:").and_then(|rest| {
                rest.split_whitespace()
                    .next()
                    .and_then(|value| value.parse::<u64>().ok())
            })
        })
        .unwrap_or(0)
}

struct RecordedHttpRequest {
    path: String,
    headers: Vec<(String, String)>,
}

impl RecordedHttpRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

struct LoopbackHttpServer {
    base: String,
    stop: Arc<AtomicBool>,
    requests: Arc<Mutex<Vec<RecordedHttpRequest>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl LoopbackHttpServer {
    fn start(dir: &std::path::Path) -> Self {
        let server = tiny_http::Server::http(("127.0.0.1", 0)).expect("启动本地 HTTP 测试服务失败");
        let port = server
            .server_addr()
            .to_ip()
            .expect("本地 HTTP 测试服务没有 IP 地址")
            .port();
        let stop = Arc::new(AtomicBool::new(false));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let thread_stop = Arc::clone(&stop);
        let thread_requests = Arc::clone(&requests);
        let dir = dir.to_path_buf();
        let handle = std::thread::Builder::new()
            .name("mocchi-test-http".into())
            .spawn(move || {
                while !thread_stop.load(Ordering::Acquire) {
                    let request = match server.recv_timeout(Duration::from_millis(20)) {
                        Ok(Some(request)) => request,
                        Ok(None) => continue,
                        Err(_) => break,
                    };
                    serve_http_request(request, &dir, &thread_requests);
                }
            })
            .expect("启动本地 HTTP 测试线程失败");
        Self {
            base: format!("http://127.0.0.1:{port}"),
            stop,
            requests,
            handle: Some(handle),
        }
    }

    fn requests_for(&self, path: &str) -> Vec<RecordedHttpRequest> {
        self.requests
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .filter(|request| request.path == path)
            .map(|request| RecordedHttpRequest {
                path: request.path.clone(),
                headers: request.headers.clone(),
            })
            .collect()
    }

    fn wait_for_user_agent(
        &self,
        path: &str,
        user_agent: &str,
        timeout: Duration,
    ) -> RecordedHttpRequest {
        let deadline = Instant::now() + timeout;
        loop {
            for request in self.requests_for(path) {
                if request.header("user-agent") == Some(user_agent) {
                    return request;
                }
            }
            assert!(
                Instant::now() < deadline,
                "等待 {path} 的 User-Agent={user_agent} 请求超时"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for LoopbackHttpServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn serve_http_request(
    request: tiny_http::Request,
    dir: &std::path::Path,
    requests: &Mutex<Vec<RecordedHttpRequest>>,
) {
    let path = request.url().split('?').next().unwrap_or("").to_owned();
    let headers: Vec<(String, String)> = request
        .headers()
        .iter()
        .map(|header| {
            (
                header.field.as_str().as_str().to_ascii_lowercase(),
                header.value.as_str().to_owned(),
            )
        })
        .collect();
    let range_header = headers
        .iter()
        .find(|(name, _)| name == "range")
        .map(|(_, value)| value.clone());
    requests
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(RecordedHttpRequest {
            path: path.clone(),
            headers,
        });

    let name = path.trim_start_matches('/');
    let file_path = dir.join(name);
    if name.is_empty() || name.contains("..") || !file_path.is_file() {
        let _ = request.respond(tiny_http::Response::empty(404));
        return;
    }
    let bytes = match std::fs::read(&file_path) {
        Ok(bytes) => bytes,
        Err(_) => {
            let _ = request.respond(tiny_http::Response::empty(404));
            return;
        }
    };
    let len = bytes.len() as u64;
    let range =
        range_header.and_then(|value| mocchi_bt::range::parse_range(&value, len).ok().flatten());
    let (data, status, content_range) = match range {
        Some((start, end)) => (
            bytes[start as usize..=end as usize].to_vec(),
            206,
            Some(format!("bytes {start}-{end}/{len}")),
        ),
        None => (bytes, 200, None),
    };
    let mut response = tiny_http::Response::from_data(data)
        .with_status_code(status)
        .with_header(
            tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"video/mp4"[..])
                .expect("构造 Content-Type 失败"),
        )
        .with_header(
            tiny_http::Header::from_bytes(&b"Accept-Ranges"[..], &b"bytes"[..])
                .expect("构造 Accept-Ranges 失败"),
        );
    if let Some(content_range) = content_range {
        response.add_header(
            tiny_http::Header::from_bytes(&b"Content-Range"[..], content_range.as_bytes())
                .expect("构造 Content-Range 失败"),
        );
    }
    let _ = request.respond(response);
}

fn test_settings(
    conf: &std::path::Path,
    volume: i32,
    muted: bool,
    speed: f64,
    anime4k: Anime4kMode,
    audio_lang: &str,
) -> SessionSettings {
    let mut settings = SessionSettings::new(
        volume,
        muted,
        speed,
        SubtitleStyle::default(),
        audio_lang.to_owned(),
        String::new(),
        Vec::new(),
    );
    settings.conf = Some(conf.to_path_buf());
    settings.anime4k = anime4k;
    settings
}

fn selected_audio_lang() -> Option<String> {
    super::tracks()
        .into_iter()
        .find(|track| track.kind == TrackKind::Audio && track.selected)
        .and_then(|track| (!track.lang.is_empty()).then_some(track.lang))
}

fn selected_video_resolution() -> Option<String> {
    super::tracks()
        .into_iter()
        .find(|track| track.kind == TrackKind::Video && track.selected)
        .and_then(|track| track.resolution)
}

#[test]
#[ignore = "需要 Wayland 会话与 ffmpeg；手动运行，验证连续切集复用同一 mpv / 代理线程"]
fn embedded_pipeline_reuses_mpv_across_sessions() {
    if let Err(reason) = available() {
        eprintln!("跳过：{reason}");
        return;
    }

    let dir = std::env::temp_dir().join(format!("mocchi-reuse-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("创建测试目录失败");
    let clip_a = make_clip(&dir, "clip-a.mp4", "blue", "320x180", 8);
    let clip_b = make_clip(&dir, "clip-b.mp4", "red", "480x270", 8);
    let subtitle = dir.join("sample.srt");
    std::fs::write(
        &subtitle,
        "1\n00:00:00,200 --> 00:00:04,000\ninternal test subtitle\n",
    )
    .expect("写入测试字幕失败");
    let conf = dir.join("embed-mpv.conf");
    std::fs::write(&conf, "ao=null\n").expect("写入测试配置失败");
    set_viewport(640, 360, 1.0);

    let settings_a = test_settings(&conf, 24, true, 1.25, Anime4kMode::C, "jpn");
    let extras_a = PlaybackExtras {
        subtitles: Some(SubtitleAssets::from_paths(vec![subtitle])),
        resume: Some(PlaybackProgress {
            seconds: 4,
            duration: 8,
        }),
        ..PlaybackExtras::default()
    };
    let rx_a = start_session(
        &format!("file://{}", clip_a.display()),
        "reuse-a",
        settings_a,
        extras_a,
    );
    wait_ready(&rx_a, Duration::from_secs(30), "reuse-a");
    let mut frame = wait_frame(Duration::from_secs(20), "reuse-a");
    assert!(frame.width > 0 && frame.height > 0);
    frame.mark_displayed();
    drop(frame);

    let start_deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < start_deadline && super::position().unwrap_or(0.0) < 3.0 {
        std::thread::sleep(Duration::from_millis(20));
    }
    let position_a = super::position().unwrap_or(0.0);
    assert!(
        position_a >= 3.0,
        "续播 start 未生效：position={position_a}"
    );
    assert_eq!(selected_video_resolution().as_deref(), Some("320×180"));
    assert_eq!(selected_audio_lang().as_deref(), Some("jpn"));
    assert!(super::tracks()
        .iter()
        .any(|track| track.kind == TrackKind::Subtitle));
    assert_eq!(super::volume(), 24);
    assert!(super::muted());
    assert!((super::speed() - 1.25).abs() < 0.001);
    assert!(!super::is_paused());
    assert_eq!(
        super::anime4k_status().map(|status| status.0),
        Some(Anime4kMode::C)
    );

    #[cfg(target_os = "linux")]
    let (mpv_before, proxy_before, total_before, rss_before) = {
        let (mpv, proxy, total) = thread_snapshot();
        (mpv, proxy, total, rss_kb())
    };

    set_paused(true);
    wait_paused(true, Duration::from_secs(5));

    stop();
    let settings_b = test_settings(&conf, 63, false, 0.75, Anime4kMode::Off, "");
    let rx_b = start_session(
        &format!("file://{}", clip_b.display()),
        "reuse-b",
        settings_b,
        PlaybackExtras::default(),
    );
    wait_ready(&rx_b, Duration::from_secs(30), "reuse-b");
    let mut frame = wait_frame(Duration::from_secs(20), "reuse-b");
    assert!(frame.width > 0 && frame.height > 0);
    frame.mark_displayed();
    drop(frame);

    let mut old_stopped = false;
    while let Ok(event) = rx_a.try_recv() {
        if matches!(
            event,
            StartEvent::Stopped {
                end: EndReason::Stopped,
                ..
            }
        ) {
            old_stopped = true;
        }
    }
    assert!(old_stopped, "旧会话停止时应回投 Stopped");
    let mut new_stopped = false;
    while let Ok(event) = rx_b.try_recv() {
        if matches!(event, StartEvent::Stopped { .. }) {
            new_stopped = true;
        }
    }
    assert!(!new_stopped, "旧会话事件不能串到新会话通道");

    assert!(!super::is_paused(), "新一集必须从未暂停状态开始");
    assert_eq!(super::volume(), 63);
    assert!(!super::muted());
    assert!((super::speed() - 0.75).abs() < 0.001);
    assert_eq!(
        super::anime4k_status().map(|status| status.0),
        Some(Anime4kMode::Off)
    );
    assert_eq!(selected_video_resolution().as_deref(), Some("480×270"));
    assert_eq!(selected_audio_lang().as_deref(), Some("eng"));
    assert!(
        !super::tracks()
            .iter()
            .any(|track| track.kind == TrackKind::Subtitle),
        "新一集不应残留上一集外挂字幕"
    );
    let position_b = super::position().unwrap_or(0.0);
    assert!(
        position_b < 2.0,
        "新一集不应继承上一集续播位置：{position_b}"
    );

    let creations_after_first_switch = engine_creations();

    // 再连续切多轮本地文件，检查 mpv / 代理线程不随切集增长、RSS 不持续抬升。
    for index in 0..8 {
        let (clip, size) = if index % 2 == 0 {
            (&clip_a, "320×180")
        } else {
            (&clip_b, "480×270")
        };
        stop();
        let settings = test_settings(
            &conf,
            40 + index as i32,
            index % 2 == 0,
            1.0 + index as f64 * 0.1,
            Anime4kMode::Off,
            "",
        );
        let rx = start_session(
            &format!("file://{}", clip.display()),
            &format!("reuse-loop-{index}"),
            settings,
            PlaybackExtras::default(),
        );
        wait_ready(&rx, Duration::from_secs(30), "reuse-loop");
        let mut frame = wait_frame(Duration::from_secs(20), "reuse-loop");
        assert!(frame.width > 0 && frame.height > 0);
        frame.mark_displayed();
        drop(frame);
        assert_eq!(selected_video_resolution().as_deref(), Some(size));
        #[cfg(target_os = "linux")]
        eprintln!("[embed-test] switch cycle {index}: rss={} KiB", rss_kb());
    }

    assert_eq!(
        engine_creations(),
        creations_after_first_switch,
        "连续切集不应重建 mpv 引擎"
    );
    #[cfg(target_os = "linux")]
    {
        std::thread::sleep(Duration::from_millis(200));
        let (mpv_after, proxy_after, total_after) = thread_snapshot();
        let rss_after = rss_kb();
        eprintln!(
            "[embed-test] reuse threads: mpv {mpv_before}->{mpv_after}, proxy {proxy_before}->{proxy_after}, total {total_before}->{total_after}, rss {}->{} KiB",
            rss_before, rss_after
        );
        assert_eq!(mpv_before, 1, "首集应只有一个 mpv 线程");
        assert_eq!(proxy_before, 1, "首集应只有一个 Wayland 代理线程");
        assert_eq!(mpv_after, 1, "切集后 mpv 线程数不应增长");
        assert_eq!(proxy_after, 1, "切集后代理线程数不应增长");
        assert!(
            total_after <= total_before + 6,
            "总线程数疑似随切集增长：{total_before}->{total_after}"
        );
        assert!(
            rss_after <= rss_before + 96 * 1024,
            "RSS 疑似随切集增长：{rss_before}->{rss_after} KiB"
        );
    }

    stop();
    wait_inactive(Duration::from_secs(10));
    let creations_before_close = engine_creations();
    super::close();
    #[cfg(target_os = "linux")]
    wait_engine_threads_gone(Duration::from_secs(5));
    let rx = start_session(
        &format!("file://{}", clip_a.display()),
        "reuse-reenter",
        test_settings(&conf, 50, false, 1.0, Anime4kMode::Off, ""),
        PlaybackExtras::default(),
    );
    wait_ready(&rx, Duration::from_secs(30), "reuse-reenter");
    drop(wait_frame(Duration::from_secs(20), "reuse-reenter"));
    assert_eq!(
        engine_creations(),
        creations_before_close + 1,
        "退出播放器后再次进入应重新创建引擎"
    );
    stop();
    wait_inactive(Duration::from_secs(10));
    super::close();
    #[cfg(target_os = "linux")]
    wait_engine_threads_gone(Duration::from_secs(5));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "需要 Wayland 会话与 ffmpeg；手动运行，验证坏链接失败后仍复用同一 mpv 引擎"]
fn embedded_pipeline_reuses_engine_after_load_failure() {
    if let Err(reason) = available() {
        eprintln!("跳过：{reason}");
        return;
    }

    let dir = std::env::temp_dir().join(format!("mocchi-fail-reuse-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("创建测试目录失败");
    let clip = make_clip(&dir, "clip.mp4", "green", "320x180", 4);
    let conf = dir.join("embed-mpv.conf");
    std::fs::write(&conf, "ao=null\n").expect("写入测试配置失败");
    set_viewport(640, 360, 1.0);

    let settings = test_settings(&conf, 10, true, 1.0, Anime4kMode::Off, "");
    let rx = start_session(
        &format!("file://{}", clip.display()),
        "failure-reuse-ok",
        settings.clone(),
        PlaybackExtras::default(),
    );
    wait_ready(&rx, Duration::from_secs(30), "failure-reuse-ok");
    drop(wait_frame(Duration::from_secs(20), "failure-reuse-ok"));
    let creations = engine_creations();

    stop();
    let missing = dir.join("does-not-exist.mp4");
    let rx_fail = start_session(
        &format!("file://{}", missing.display()),
        "failure-reuse-bad",
        settings.clone(),
        PlaybackExtras::default(),
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut failure = None;
    while Instant::now() < deadline && failure.is_none() {
        while let Ok(event) = rx_fail.try_recv() {
            if let StartEvent::Failed(reason) = event {
                failure = Some(reason);
                break;
            }
        }
        if failure.is_none() {
            std::thread::sleep(Duration::from_millis(30));
        }
    }
    let failure = failure.expect("坏链接应在重试后回投 Failed");
    assert!(failure.contains("内嵌播放器播放失败"), "{failure}");
    assert!(!is_active(), "失败后当前会话应结束");
    assert_eq!(
        engine_creations(),
        creations,
        "文件级加载失败不应重建 mpv 引擎"
    );

    let rx_ok = start_session(
        &format!("file://{}", clip.display()),
        "failure-reuse-after",
        settings,
        PlaybackExtras::default(),
    );
    wait_ready(&rx_ok, Duration::from_secs(30), "failure-reuse-after");
    drop(wait_frame(Duration::from_secs(20), "failure-reuse-after"));
    assert_eq!(
        engine_creations(),
        creations,
        "失败后改播正常链接仍应复用同一引擎"
    );
    stop();
    wait_inactive(Duration::from_secs(10));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "需要 Wayland 会话与 ffmpeg；手动运行，验证快速切集丢弃旧文件的 StartFile/FileLoaded"]
fn embedded_pipeline_ignores_stale_start_events() {
    if let Err(reason) = available() {
        eprintln!("跳过：{reason}");
        return;
    }

    let dir = std::env::temp_dir().join(format!("mocchi-stale-events-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("创建测试目录失败");
    let clip_a = make_clip(&dir, "stale-a.mp4", "blue", "320x180", 6);
    let clip_b = make_clip(&dir, "stale-b.mp4", "red", "480x270", 6);
    let conf = dir.join("embed-mpv.conf");
    std::fs::write(&conf, "ao=null\n").expect("写入测试配置失败");
    set_viewport(640, 360, 1.0);

    let settings = test_settings(&conf, 30, false, 1.0, Anime4kMode::Off, "");
    let rx_a = start_session(
        &format!("file://{}", clip_a.display()),
        "stale-a",
        settings.clone(),
        PlaybackExtras::default(),
    );
    let creations = engine_creations();
    let rx_b = start_session(
        &format!("file://{}", clip_b.display()),
        "stale-b",
        settings,
        PlaybackExtras::default(),
    );

    wait_ready(&rx_b, Duration::from_secs(30), "stale-b");
    let mut frame = wait_frame(Duration::from_secs(20), "stale-b");
    assert!(frame.width > 0 && frame.height > 0);
    frame.mark_displayed();
    drop(frame);
    assert_eq!(engine_creations(), creations, "快速切集不应重建 mpv 引擎");
    assert_eq!(selected_video_resolution().as_deref(), Some("480×270"));
    std::thread::sleep(Duration::from_millis(200));
    let mut saw_ready = false;
    let mut saw_failed = false;
    while let Ok(event) = rx_a.try_recv() {
        match event {
            StartEvent::Ready { .. } => saw_ready = true,
            StartEvent::Failed(_) => saw_failed = true,
            _ => {}
        }
    }
    assert!(!saw_ready, "旧会话不应收到 Ready");
    assert!(!saw_failed, "旧会话不应收到新文件的失败事件");
    assert!(!super::is_paused());

    stop();
    wait_inactive(Duration::from_secs(10));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "需要 Wayland 会话与 ffmpeg；手动运行，验证 HTTP 直链切集复用引擎并切换请求头"]
fn embedded_pipeline_reuses_engine_for_http_sessions() {
    if let Err(reason) = available() {
        eprintln!("跳过：{reason}");
        return;
    }

    let dir = std::env::temp_dir().join(format!("mocchi-http-reuse-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("创建测试目录失败");
    let clip_a = make_clip(&dir, "http-a.mp4", "blue", "320x180", 6);
    make_clip(&dir, "http-b.mp4", "red", "480x270", 6);
    let conf = dir.join("embed-mpv.conf");
    std::fs::write(&conf, "ao=null\n").expect("写入测试配置失败");
    set_viewport(640, 360, 1.0);
    let server = LoopbackHttpServer::start(&dir);

    let mut settings_a = test_settings(&conf, 35, false, 1.0, Anime4kMode::Off, "");
    settings_a.http_headers = vec![
        ("User-Agent".to_owned(), "mocchi-http-a".to_owned()),
        (
            "Referer".to_owned(),
            "https://a.example/watch/episode".to_owned(),
        ),
        ("X-Session".to_owned(), "session-a".to_owned()),
    ];
    let rx_a = start_session(
        &format!("{}/http-a.mp4", server.base),
        "http-a",
        settings_a,
        PlaybackExtras::default(),
    );
    wait_ready(&rx_a, Duration::from_secs(30), "http-a");
    let mut frame = wait_frame(Duration::from_secs(20), "http-a");
    assert!(frame.width > 0 && frame.height > 0);
    frame.mark_displayed();
    drop(frame);
    assert_eq!(selected_video_resolution().as_deref(), Some("320×180"));
    let request_a =
        server.wait_for_user_agent("/http-a.mp4", "mocchi-http-a", Duration::from_secs(5));
    assert_eq!(
        request_a.header("referer"),
        Some("https://a.example/watch/episode")
    );
    assert_eq!(request_a.header("x-session"), Some("session-a"));
    let creations = engine_creations();

    // 切到本地文件：上一集的 HTTP 头不能残留。
    stop();
    let settings_local = test_settings(&conf, 36, true, 1.1, Anime4kMode::Off, "");
    let rx_local = start_session(
        &format!("file://{}", clip_a.display()),
        "http-reuse-local",
        settings_local,
        PlaybackExtras::default(),
    );
    wait_ready(&rx_local, Duration::from_secs(30), "http-reuse-local");
    drop(wait_frame(Duration::from_secs(20), "http-reuse-local"));
    assert_eq!(selected_video_resolution().as_deref(), Some("320×180"));
    assert_eq!(engine_creations(), creations);

    // 再切回 HTTP 的另一集，确认新请求头生效且旧自定义头没有串过去。
    stop();
    let mut settings_b = test_settings(&conf, 37, false, 1.2, Anime4kMode::Off, "");
    settings_b.http_headers = vec![("User-Agent".to_owned(), "mocchi-http-b".to_owned())];
    let rx_b = start_session(
        &format!("{}/http-b.mp4", server.base),
        "http-b",
        settings_b,
        PlaybackExtras::default(),
    );
    wait_ready(&rx_b, Duration::from_secs(30), "http-b");
    let mut frame = wait_frame(Duration::from_secs(20), "http-b");
    assert!(frame.width > 0 && frame.height > 0);
    frame.mark_displayed();
    drop(frame);
    assert_eq!(selected_video_resolution().as_deref(), Some("480×270"));
    assert_eq!(engine_creations(), creations);
    let requests_b = server.requests_for("/http-b.mp4");
    assert!(!requests_b.is_empty(), "新一集没有向本地 HTTP 服务发请求");
    assert!(requests_b
        .iter()
        .all(|request| request.header("user-agent") == Some("mocchi-http-b")));
    assert!(requests_b
        .iter()
        .all(|request| request.header("x-session") != Some("session-a")));
    assert!(requests_b.iter().all(|request| {
        request
            .header("referer")
            .is_none_or(|value| value.is_empty())
    }));

    stop();
    wait_inactive(Duration::from_secs(10));
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
}
