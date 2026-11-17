//! PikPak 本地多连接 Range 代理。
//!
//! PikPak CDN 只协商 HTTP/1.1，单连接吞吐有限；而 mpv 自己只会开一条连接。
//! 这里在 `127.0.0.1` 起一个只读服务，按 256 KiB 分块并发拉取，mpv 只读本地。
//!
//! 边界：
//! - 只服务当前播放的一个文件，不缓存到下次启动；
//! - 临时文件创建后立即 unlink，进程退出时由内核回收；
//! - 上游链接失效后不重新取链，交给播放器报错并由上层决定是否换源。

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tiny_http::{Header, Response, Server, StatusCode};

const BLOCK_SIZE: u64 = 256 * 1024;
/// 最多提前拉 16 MiB；mpv 自己还有 demuxer cache，这里只补网络抖动。
const READ_AHEAD_BLOCKS: u64 = 64;
const WORKERS: usize = 8;
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);
const FETCH_RETRIES: usize = 3;
/// 分块租约要长于 PikPak CDN 的正常响应时间；太短会把同一个块重复拉取。
const BLOCK_LEASE: Duration = Duration::from_secs(10);
const WORKER_WAKE: Duration = Duration::from_millis(250);
/// 小于这个长度的 Range 视为探测请求（例如 mpv 读文件尾的 cues），
/// 只按需取它覆盖的块，不移动主播放的预取窗口。
const PRIMARY_RANGE_MIN: usize = 1024 * 1024;

/// 一个播放会话的本地串流服务。
pub struct RangeProxy {
    url: String,
    content_type: &'static str,
    server: Arc<Server>,
    shared: Arc<Shared>,
    accept: Option<JoinHandle<()>>,
    workers: Vec<JoinHandle<()>>,
    _temp: TempPath,
}

struct Shared {
    upstream: String,
    token: String,
    size: u64,
    file: File,
    state: Mutex<State>,
    cond: Condvar,
    shutdown: AtomicBool,
    agent: ureq::Agent,
}

struct State {
    playhead: u64,
    /// 0 = 未取，1 = 取件中，2 = 已就绪，3 = 失败。
    blocks: Vec<u8>,
    claims: Vec<u64>,
    claimed_at: Vec<Instant>,
    next_claim: u64,
    /// 探测请求点名要的块，优先于播放头窗口领取。
    urgent: Vec<u64>,
    error: Option<String>,
}

struct TempPath(PathBuf);

impl Drop for TempPath {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl RangeProxy {
    /// `size` 来自 PikPak 文件详情；未知大小时不要启动代理。
    pub fn start(upstream: &str, size: u64, file_name: &str) -> Result<Self, String> {
        if upstream.trim().is_empty() {
            return Err("PikPak 播放链接为空".to_owned());
        }
        if size == 0 {
            return Err("PikPak 文件大小为 0，无法本地串流".to_owned());
        }
        if size > usize::MAX as u64 {
            return Err("文件太大，当前平台无法本地串流".to_owned());
        }

        let token = random_token()?;
        let name = format!("ani-qt-pikpak-{token}.part");
        let primary = stream_cache_dir().join(&name);
        let fallback = std::env::temp_dir().join(&name);
        let (file, path) = match prepare_file(&primary, size) {
            Ok(prepared) => prepared,
            Err(primary_error) => prepare_file(&fallback, size).map_err(|fallback_error| {
                format!(
                    "无法创建 PikPak 串流缓存：{primary_error}；临时目录也失败：{fallback_error}"
                )
            })?,
        };
        // Linux 允许打开后 unlink；后续读写都通过句柄，退出时自动回收空间。
        let _ = std::fs::remove_file(&path);
        let temp = TempPath(path);

        let agent = ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                .timeout_global(Some(FETCH_TIMEOUT))
                .timeout_connect(Some(Duration::from_secs(15)))
                .http_status_as_error(false)
                .max_idle_connections(16)
                .max_idle_connections_per_host(WORKERS)
                .build(),
        );
        let block_count = size.div_ceil(BLOCK_SIZE);
        let shared = Arc::new(Shared {
            upstream: upstream.to_owned(),
            token: token.clone(),
            size,
            file,
            state: Mutex::new(State {
                playhead: 0,
                blocks: vec![0; block_count as usize],
                claims: vec![0; block_count as usize],
                claimed_at: vec![Instant::now(); block_count as usize],
                next_claim: 0,
                urgent: Vec::new(),
                error: None,
            }),
            cond: Condvar::new(),
            shutdown: AtomicBool::new(false),
            agent,
        });
        let server = Arc::new(
            Server::http("127.0.0.1:0")
                .map_err(|error| format!("无法启动 PikPak 本地串流：{error}"))?,
        );
        let addr = server
            .server_addr()
            .to_ip()
            .ok_or_else(|| "PikPak 本地串流没有绑定到 IP 端口".to_owned())?;
        let content_type = content_type(file_name);
        let workers = spawn_workers(Arc::clone(&shared))?;
        let accept = {
            let accept_shared = Arc::clone(&shared);
            let accept_server = Arc::clone(&server);
            match thread::Builder::new()
                .name("ani-pikpak-range-server".to_owned())
                .spawn(move || serve(accept_shared, accept_server, content_type))
            {
                Ok(handle) => handle,
                Err(error) => {
                    shared_shutdown(&shared);
                    return Err(format!("无法启动 PikPak 本地串流线程：{error}"));
                }
            }
        };

        Ok(Self {
            url: format!("http://{addr}/{token}"),
            content_type,
            server,
            shared,
            accept: Some(accept),
            workers,
            _temp: temp,
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// 已就绪分块覆盖的播放进度区间（0..=1）；相邻块会合并成一段。
    pub fn cached_ranges(&self) -> Vec<(f64, f64)> {
        let state = lock(&self.shared);
        ready_ranges(&state.blocks, self.shared.size)
    }

    /// 已缓存区间的 JSON 形式，供 QML 进度条直接使用。
    pub fn cached_ranges_json(&self) -> String {
        let ranges = self.cached_ranges();
        let mut json = String::with_capacity(2 + ranges.len() * 20);
        json.push('[');
        for (index, (start, end)) in ranges.iter().enumerate() {
            if index > 0 {
                json.push(',');
            }
            json.push_str(&format!("[{start:.6},{end:.6}]"));
        }
        json.push(']');
        json
    }

    /// 停止本地服务。worker 可能还在一次 HTTP 请求里，不 join，请求返回后自行退出。
    pub fn stop(&mut self) {
        if self.accept.is_none() {
            return;
        }
        self.shared.shutdown.store(true, Ordering::Release);
        self.shared.cond.notify_all();
        self.server.unblock();
        if let Some(handle) = self.accept.take() {
            let _ = handle.join();
        }
        self.workers.clear();
        eprintln!("[ani-qt] PikPak 本地串流已停止（{}）", self.content_type);
    }
}

fn stream_cache_dir() -> PathBuf {
    let root = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|home| home.join(".cache"))
        })
        .unwrap_or_else(std::env::temp_dir);
    root.join("ani-qt").join("stream")
}

fn prepare_file(path: &Path, size: u64) -> Result<(File, PathBuf), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("创建串流缓存目录失败：{error}"))?;
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .map_err(|error| format!("打开串流缓存失败：{error}"))?;
    if let Err(error) = file.set_len(size) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(format!("预分配串流缓存失败：{error}"));
    }
    Ok((file, path.to_path_buf()))
}

impl Drop for RangeProxy {
    fn drop(&mut self) {
        self.stop();
    }
}

fn spawn_workers(shared: Arc<Shared>) -> Result<Vec<JoinHandle<()>>, String> {
    let mut handles = Vec::with_capacity(WORKERS);
    for index in 0..WORKERS {
        let worker_shared = Arc::clone(&shared);
        match thread::Builder::new()
            .name(format!("ani-pikpak-range-{index}"))
            .spawn(move || worker(worker_shared))
        {
            Ok(handle) => handles.push(handle),
            Err(error) => {
                shared_shutdown(&shared);
                return Err(format!("无法启动 PikPak 分块下载线程：{error}"));
            }
        }
    }
    Ok(handles)
}

fn shared_shutdown(shared: &Shared) {
    shared.shutdown.store(true, Ordering::Release);
    shared.cond.notify_all();
}

fn worker(shared: Arc<Shared>) {
    loop {
        let (block, claim) = {
            let mut state = lock(&shared);
            loop {
                if shared.shutdown.load(Ordering::Acquire) {
                    return;
                }
                if let Some(claimed) = claim_block(&mut state, Instant::now()) {
                    break claimed;
                }
                state = shared
                    .cond
                    .wait_timeout(state, WORKER_WAKE)
                    .unwrap_or_else(|error| error.into_inner())
                    .0;
            }
        };

        let result = fetch_block(&shared, block);
        let mut state = lock(&shared);
        let current = state.claims.get(block as usize).copied() == Some(claim);
        match result {
            Ok(()) => {
                // 即使租约已经被别的 worker 接手，已经写进临时文件的数据仍然有效。
                state.blocks[block as usize] = 2;
                if block == 0 {
                    eprintln!("[ani-qt] PikPak 首块已就绪");
                }
            }
            Err(_) if !current => {
                // 旧租约的失败不应污染新租约。
                continue;
            }
            Err(error) => {
                if state.blocks[block as usize] != 2 {
                    if state.error.is_none() {
                        eprintln!("[ani-qt] PikPak 分块下载失败：{error}");
                    }
                    state.blocks[block as usize] = 3;
                    state.error = Some(error);
                }
            }
        }
        shared.cond.notify_all();
    }
}

/// 只从最新播放位置往后取；旧连接已经被播放器放弃时，不再为它抢带宽。
fn claim_block(state: &mut State, now: Instant) -> Option<(u64, u64)> {
    let total = state.blocks.len() as u64;
    if total == 0 {
        return None;
    }
    // 先处理探测请求点名的块，避免为了 70 KiB 的 cues 把整个预取窗口搬到文件尾。
    // 列表保留到块就绪或失败，租约过期后还能在这里重新领取。
    let mut index = 0;
    while index < state.urgent.len() {
        let block = state.urgent[index];
        if block >= total || matches!(state.blocks[block as usize], 2 | 3) {
            state.urgent.swap_remove(index);
            continue;
        }
        if let Some(claim) = claim_one(state, block, now) {
            return Some((block, claim));
        }
        index += 1;
    }
    let start = state.playhead.min(total - 1);
    let end = (start + READ_AHEAD_BLOCKS).min(total);
    for block in start..end {
        if let Some(claim) = claim_one(state, block, now) {
            return Some((block, claim));
        }
    }
    None
}

fn claim_one(state: &mut State, block: u64, now: Instant) -> Option<u64> {
    let index = block as usize;
    let stale = state.blocks[index] == 1
        && now.saturating_duration_since(state.claimed_at[index]) >= BLOCK_LEASE;
    if state.blocks[index] != 0 && !stale {
        return None;
    }
    state.blocks[index] = 1;
    state.next_claim = state.next_claim.wrapping_add(1);
    let claim = state.next_claim;
    state.claims[index] = claim;
    state.claimed_at[index] = now;
    if stale {
        eprintln!("[ani-qt] PikPak 分块 {block} 租约超时，重新领取");
    }
    Some(claim)
}

fn fetch_block(shared: &Shared, block: u64) -> Result<(), String> {
    let start = block * BLOCK_SIZE;
    let end_exclusive = (start + BLOCK_SIZE).min(shared.size);
    let end = end_exclusive - 1;
    let expected = (end_exclusive - start) as usize;
    let mut last_error = String::new();
    for attempt in 0..FETCH_RETRIES {
        if shared.shutdown.load(Ordering::Acquire) {
            return Err("PikPak 本地串流已停止".to_owned());
        }
        match fetch_range(&shared.agent, &shared.upstream, start, end, expected) {
            Ok(bytes) => {
                shared
                    .file
                    .write_all_at(&bytes, start)
                    .map_err(|error| format!("写入 PikPak 临时文件失败：{error}"))?;
                return Ok(());
            }
            Err(error) => {
                last_error = error;
                if attempt + 1 < FETCH_RETRIES {
                    thread::sleep(Duration::from_millis(200 * (attempt as u64 + 1)));
                }
            }
        }
    }
    Err(format!(
        "PikPak 分块读取失败（{} 字节 @ {start}）：{last_error}",
        expected
    ))
}

fn fetch_range(
    agent: &ureq::Agent,
    url: &str,
    start: u64,
    end: u64,
    expected: usize,
) -> Result<Vec<u8>, String> {
    let range = format!("bytes={start}-{end}");
    let mut response = agent
        .get(url)
        .header("Range", range.as_str())
        .call()
        .map_err(|error| error.to_string())?;
    let status = response.status().as_u16();
    if status != 206 {
        return Err(format!("CDN 返回 HTTP {status}，不是 206"));
    }
    let bytes = response
        .body_mut()
        .read_to_vec()
        .map_err(|error| error.to_string())?;
    if bytes.len() != expected {
        return Err(format!("CDN 返回 {} 字节，期望 {expected}", bytes.len()));
    }
    Ok(bytes)
}

fn serve(shared: Arc<Shared>, server: Arc<Server>, content_type: &'static str) {
    for request in server.incoming_requests() {
        if shared.shutdown.load(Ordering::Acquire) {
            break;
        }
        let shared = Arc::clone(&shared);
        let _ = thread::Builder::new()
            .name("ani-pikpak-range-request".to_owned())
            .spawn(move || respond(request, shared, content_type));
    }
}

fn respond(request: tiny_http::Request, shared: Arc<Shared>, content_type: &'static str) {
    let path = request.url().split('?').next().unwrap_or_default();
    if path.trim_matches('/') != shared.token {
        let _ = request.respond(Response::empty(StatusCode(404)));
        return;
    }
    let method = request.method();
    let method = method.as_str();
    if method != "GET" && method != "HEAD" {
        let _ = request.respond(Response::empty(StatusCode(405)));
        return;
    }
    if method == "HEAD" {
        let headers = vec![
            header("Content-Type", content_type),
            header("Accept-Ranges", "bytes"),
        ];
        let _ = request.respond(
            Response::new(
                StatusCode(200),
                headers,
                io::empty(),
                Some(shared.size as usize),
                None,
            )
            .with_chunked_threshold(usize::MAX),
        );
        return;
    }

    let range = request
        .headers()
        .iter()
        .find(|header| header.field.equiv("Range"))
        .map(|header| header.value.as_str().to_owned());
    let (status, start, end, partial) = match range {
        Some(range) => match ani_bt::range::parse_range(&range, shared.size) {
            Ok(Some((start, end))) => (206, start, end, true),
            Ok(None) => (200, 0, shared.size - 1, false),
            Err(_) => {
                let mut response = Response::empty(StatusCode(416));
                response.add_header(header("Content-Range", &format!("bytes */{}", shared.size)));
                let _ = request.respond(response);
                return;
            }
        },
        None => (200, 0, shared.size - 1, false),
    };

    let length = (end - start + 1) as usize;
    let primary = is_primary_range(length);
    {
        let mut state = lock(&shared);
        if primary {
            state.playhead = start / BLOCK_SIZE;
        } else {
            let first = start / BLOCK_SIZE;
            let last = end / BLOCK_SIZE;
            for block in first..=last {
                if state.blocks[block as usize] != 2 && !state.urgent.contains(&block) {
                    state.urgent.push(block);
                }
            }
        }
        reset_failures(&mut state);
        shared.cond.notify_all();
    }
    eprintln!(
        "[ani-qt] PikPak 本地串流请求：bytes {start}-{end}/{}（{} 字节）",
        shared.size, length
    );
    let reader = match RangeReader::new(Arc::clone(&shared), start, end + 1, primary) {
        Ok(reader) => reader,
        Err(error) => {
            eprintln!("[ani-qt] PikPak 本地串流打开失败：{error}");
            let _ = request.respond(Response::empty(StatusCode(500)));
            return;
        }
    };

    let mut headers = vec![
        header("Content-Type", content_type),
        header("Accept-Ranges", "bytes"),
    ];
    if partial {
        headers.push(header(
            "Content-Range",
            &format!("bytes {start}-{end}/{}", shared.size),
        ));
    }
    // 媒体播放器需要明确的 Content-Length；tiny_http 默认超过 32 KiB 就改用
    // chunked，mpv/ffmpeg 会一直等连接结束，表现为一直加载。
    let response = Response::new(StatusCode(status), headers, reader, Some(length), None)
        .with_chunked_threshold(usize::MAX);
    if let Err(error) = request.respond(response) {
        eprintln!("[ani-qt] PikPak 本地串流响应失败：{error}");
    }
}

fn is_primary_range(length: usize) -> bool {
    length >= PRIMARY_RANGE_MIN
}

struct RangeReader {
    shared: Arc<Shared>,
    position: u64,
    end: u64,
    file: File,
    primary: bool,
}

impl RangeReader {
    fn new(shared: Arc<Shared>, start: u64, end: u64, primary: bool) -> io::Result<Self> {
        let file = shared.file.try_clone()?;
        Ok(Self {
            shared,
            position: start,
            end,
            file,
            primary,
        })
    }
}

impl Read for RangeReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() || self.position >= self.end {
            return Ok(0);
        }
        let block = self.position / BLOCK_SIZE;
        {
            let mut state = lock(&self.shared);
            if self.primary && state.playhead != block {
                state.playhead = block;
                self.shared.cond.notify_all();
            }
            loop {
                if self.shared.shutdown.load(Ordering::Acquire) {
                    return Ok(0);
                }
                match state.blocks.get(block as usize).copied().unwrap_or(3) {
                    2 => break,
                    3 => {
                        let message = state
                            .error
                            .clone()
                            .unwrap_or_else(|| "PikPak 分块读取失败".to_owned());
                        return Err(io::Error::other(message));
                    }
                    _ => {
                        state = self
                            .shared
                            .cond
                            .wait(state)
                            .unwrap_or_else(|error| error.into_inner());
                    }
                }
            }
        }

        let block_end = ((block + 1) * BLOCK_SIZE).min(self.end);
        let available = (block_end - self.position) as usize;
        let length = available.min(buffer.len());
        let read = self.file.read_at(&mut buffer[..length], self.position)?;
        self.position += read as u64;
        Ok(read)
    }
}

fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared
        .state
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

fn reset_failures(state: &mut State) {
    let mut reset = false;
    for block in &mut state.blocks {
        if *block == 3 {
            *block = 0;
            reset = true;
        }
    }
    if reset || state.error.is_some() {
        state.error = None;
    }
}

fn ready_ranges(blocks: &[u8], size: u64) -> Vec<(f64, f64)> {
    if size == 0 || blocks.is_empty() {
        return Vec::new();
    }
    let total = size as f64;
    let mut ranges = Vec::new();
    let mut start: Option<usize> = None;
    for (index, status) in blocks.iter().enumerate() {
        if *status == 2 {
            start.get_or_insert(index);
        } else if let Some(first) = start.take() {
            ranges.push((first, index));
        }
    }
    if let Some(first) = start {
        ranges.push((first, blocks.len()));
    }
    ranges
        .into_iter()
        .map(|(first, last)| {
            let start = (first as u64 * BLOCK_SIZE) as f64 / total;
            let end = ((last as u64 * BLOCK_SIZE).min(size)) as f64 / total;
            (start, end)
        })
        .collect()
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("固定的本地串流响应头")
}

fn content_type(file_name: &str) -> &'static str {
    match file_name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .as_deref()
    {
        Some("mkv") => "video/x-matroska",
        Some("mp4") | Some("m4v") => "video/mp4",
        Some("webm") => "video/webm",
        Some("ts") | Some("m2ts") => "video/mp2t",
        Some("avi") => "video/x-msvideo",
        Some("mov") => "video/quicktime",
        Some("flv") => "video/x-flv",
        Some("wmv") => "video/x-ms-wmv",
        _ => "application/octet-stream",
    }
}

fn random_token() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| format!("无法生成本地串流令牌：{error}"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct Upstream {
        url: String,
        server: Arc<Server>,
        handle: Option<JoinHandle<()>>,
    }

    impl Upstream {
        fn start(data: Vec<u8>) -> Self {
            let server = Arc::new(Server::http("127.0.0.1:0").expect("upstream bind"));
            let addr = server.server_addr().to_ip().expect("upstream addr");
            let url = format!("http://{addr}/file");
            let data = Arc::new(data);
            let accept = Arc::clone(&server);
            let handle = thread::spawn(move || {
                for request in accept.incoming_requests() {
                    let range = request
                        .headers()
                        .iter()
                        .find(|header| header.field.equiv("Range"))
                        .map(|header| header.value.as_str().to_owned());
                    let total = data.len() as u64;
                    let (start, end) = range
                        .as_deref()
                        .and_then(|range| ani_bt::range::parse_range(range, total).ok().flatten())
                        .unwrap_or((0, total - 1));
                    let body = data[start as usize..=end as usize].to_vec();
                    let length = body.len();
                    let headers = vec![
                        header("Content-Type", "video/x-matroska"),
                        header("Content-Range", &format!("bytes {start}-{end}/{total}")),
                    ];
                    let _ = request.respond(Response::new(
                        StatusCode(206),
                        headers,
                        Cursor::new(body),
                        Some(length),
                        None,
                    ));
                }
            });
            Self {
                url,
                server,
                handle: Some(handle),
            }
        }

        fn stop(&mut self) {
            self.server.unblock();
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    impl Drop for Upstream {
        fn drop(&mut self) {
            self.stop();
        }
    }

    #[test]
    fn content_types_follow_the_container() {
        assert_eq!(content_type("a.mkv"), "video/x-matroska");
        assert_eq!(content_type("a.MP4"), "video/mp4");
        assert_eq!(content_type("a.unknown"), "application/octet-stream");
    }

    fn test_state(playhead: u64, blocks: Vec<u8>) -> State {
        let len = blocks.len();
        State {
            playhead,
            blocks,
            claims: vec![0; len],
            claimed_at: vec![Instant::now(); len],
            next_claim: 0,
            urgent: Vec::new(),
            error: None,
        }
    }

    #[test]
    fn claim_skips_ready_and_fetching_blocks() {
        let mut state = test_state(2, vec![2, 1, 0, 0, 3]);
        assert_eq!(claim_block(&mut state, Instant::now()), Some((2, 1)));
        assert_eq!(state.blocks[2], 1);
        assert_eq!(claim_block(&mut state, Instant::now()), Some((3, 2)));
        assert_eq!(claim_block(&mut state, Instant::now()), None);
    }

    #[test]
    fn a_stale_fetching_block_can_be_reclaimed() {
        let mut state = test_state(0, vec![1, 0]);
        state.claimed_at[0] = Instant::now().checked_sub(BLOCK_LEASE * 2).expect("clock");
        assert_eq!(claim_block(&mut state, Instant::now()), Some((0, 1)));
        assert_eq!(state.claims[0], 1);
    }

    #[test]
    fn a_new_request_retries_failed_blocks() {
        let mut state = test_state(0, vec![2, 3, 0]);
        state.error = Some("temporary".to_owned());
        reset_failures(&mut state);
        assert_eq!(state.blocks, vec![2, 0, 0]);
        assert!(state.error.is_none());
    }

    #[test]
    fn urgent_blocks_are_claimed_before_the_playhead_window() {
        let mut state = test_state(0, vec![0; 8]);
        state.urgent.push(7);
        assert_eq!(claim_block(&mut state, Instant::now()), Some((7, 1)));
        assert_eq!(state.blocks[7], 1);
        assert_eq!(claim_block(&mut state, Instant::now()), Some((0, 2)));
    }

    #[test]
    fn stale_urgent_blocks_are_reclaimed_outside_the_playhead_window() {
        let now = Instant::now();
        let mut state = test_state(100, vec![0; 8]);
        state.blocks[2] = 1;
        state.claimed_at[2] = now.checked_sub(BLOCK_LEASE * 2).expect("clock");
        state.urgent.push(2);
        assert_eq!(claim_block(&mut state, now), Some((2, 1)));
    }

    #[test]
    fn tiny_range_requests_do_not_move_the_playhead_window() {
        assert!(!is_primary_range(70_149));
        assert!(!is_primary_range(PRIMARY_RANGE_MIN - 1));
        assert!(is_primary_range(PRIMARY_RANGE_MIN));
        assert!(is_primary_range(2 * 1024 * 1024));
    }

    #[test]
    fn ready_ranges_merge_adjacent_blocks() {
        let size = BLOCK_SIZE * 4 + 100;
        let ranges = ready_ranges(&[2, 2, 0, 2, 2], size);
        assert_eq!(ranges.len(), 2);
        assert_eq!(ranges[0], (0.0, (BLOCK_SIZE * 2) as f64 / size as f64));
        assert_eq!(ranges[1], ((BLOCK_SIZE * 3) as f64 / size as f64, 1.0));
        assert!(ready_ranges(&[0, 0, 0], size).is_empty());
    }

    #[test]
    fn reader_serves_a_ready_block() {
        let path = std::env::temp_dir().join(format!(
            "ani-qt-range-test-{}",
            random_token().expect("token")
        ));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)
            .expect("create");
        file.set_len(1024).expect("len");
        file.write_all_at(b"hello", 0).expect("write");
        let shared = Arc::new(Shared {
            upstream: String::new(),
            token: String::new(),
            size: 1024,
            file: file.try_clone().expect("clone"),
            state: Mutex::new(test_state(0, vec![2])),
            cond: Condvar::new(),
            shutdown: AtomicBool::new(false),
            agent: ureq::Agent::new_with_defaults(),
        });
        let mut reader = RangeReader::new(Arc::clone(&shared), 0, 5, true).expect("reader");
        let mut buffer = [0u8; 8];
        assert_eq!(reader.read(&mut buffer).expect("read"), 5);
        assert_eq!(&buffer[..5], b"hello");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn proxy_serves_ranges_from_parallel_upstream_requests() {
        let data = (0..BLOCK_SIZE * 2 + 123)
            .map(|index| (index % 251) as u8)
            .collect::<Vec<_>>();
        let mut upstream = Upstream::start(data.clone());
        let mut proxy =
            RangeProxy::start(&upstream.url, data.len() as u64, "episode.mkv").expect("proxy");
        let agent = ureq::Agent::new_with_defaults();

        let mut response = agent
            .get(proxy.url())
            .header("Range", "bytes=300000-300999")
            .call()
            .expect("range request");
        assert_eq!(response.status().as_u16(), 206);
        assert_eq!(
            response
                .headers()
                .get("content-length")
                .and_then(|value| value.to_str().ok()),
            Some("1000")
        );
        assert!(response.headers().get("transfer-encoding").is_none());
        let first = response.body_mut().read_to_vec().expect("range body");
        assert_eq!(first, data[300_000..=300_999]);

        let second = agent
            .get(proxy.url())
            .header("Range", "bytes=0-511")
            .call()
            .expect("second range request")
            .body_mut()
            .read_to_vec()
            .expect("second range body");
        assert_eq!(second, data[..512]);

        let head = agent.head(proxy.url()).call().expect("head request");
        assert_eq!(head.status().as_u16(), 200);
        assert_eq!(
            head.headers()
                .get("content-length")
                .and_then(|value| value.to_str().ok()),
            Some(data.len().to_string().as_str())
        );
        assert!(head.headers().get("transfer-encoding").is_none());

        proxy.stop();
        upstream.stop();
    }
}
