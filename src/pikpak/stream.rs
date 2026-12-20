//! PikPak 本地多连接 Range 代理。
//!
//! PikPak CDN 只协商 HTTP/1.1，单连接吞吐有限；而 mpv 自己只会开一条连接。
//! 这里在 `127.0.0.1` 起一个只读服务，按 256 KiB 分块并发拉取，mpv 只读本地。
//!
//! 边界：
//! - 只服务当前播放的一个文件，不缓存到下次启动；
//! - 临时文件创建后立即 unlink，进程退出时由内核回收；
//! - 上游链接失效后不重新取链，交给播放器报错并由上层决定是否换源。

use std::collections::{HashSet, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tiny_http::{Header, Response, Server, StatusCode};

#[cfg(test)]
use std::sync::atomic::AtomicUsize;

const BLOCK_SIZE: u64 = 256 * 1024;
/// 最多提前拉 16 MiB；mpv 自己还有 demuxer cache，这里只补网络抖动。
const READ_AHEAD_BLOCKS: u64 = 64;
const WORKERS: usize = 8;
/// 起播只开 4 路：8 条冷连接同时握手会互相抢带宽，首块就绪后再扩到 8 路。
const STARTUP_WORKERS: usize = 4;
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
/// 响应头 watchdog：节点接了连接却不回字节时，3 秒就换兄弟节点。
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(3);
/// 响应体两块数据之间的最长静默；持续慢速但不断流不会被误杀。
const READ_TIMEOUT: Duration = Duration::from_secs(5);
const FETCH_RETRIES: usize = 3;
/// 本地 HTTP 请求处理线程数固定，避免重连/探测风暴无限建线程。
const REQUEST_WORKERS: usize = 16;
/// 请求队列同样有界；队列满时接受线程会等待，而不是继续堆积请求。
const REQUEST_QUEUE_CAPACITY: usize = 32;
/// 分块租约要长于 PikPak CDN 的正常响应时间；太短会把同一个块重复拉取。
const BLOCK_LEASE: Duration = Duration::from_secs(10);
/// 一个节点失败后先冷却一段时间，别让所有 worker 同时撞上去。
const HOST_COOLDOWN: Duration = Duration::from_secs(20);
const WORKER_WAKE: Duration = Duration::from_millis(250);
/// 小于这个长度的 Range 视为探测请求（例如 mpv 读文件尾的 cues），
/// 只按需取它覆盖的块，不移动主播放的预取窗口。
const PRIMARY_RANGE_MIN: usize = 1024 * 1024;
/// 播放中换链的最短间隔：多个 worker 同时失败时只打一次 PikPak 接口。
const RELINK_INTERVAL: Duration = Duration::from_secs(10);
/// 限速等待期间定期醒来，便于立即响应停止或取消限速。
const LIMIT_POLL: Duration = Duration::from_millis(100);

/// 播放中刷新直链的回调；返回新的候选地址，失败返回 `None`。
type RelinkFn = Arc<dyn Fn() -> Option<Vec<String>> + Send + Sync>;

/// 一个播放会话的本地串流服务。
pub struct RangeProxy {
    url: String,
    content_type: &'static str,
    server: Arc<Server>,
    shared: Arc<Shared>,
    accept: Option<JoinHandle<()>>,
    request_queue: Arc<RequestQueue>,
    request_workers: Vec<JoinHandle<()>>,
    workers: Vec<JoinHandle<()>>,
    hedge: Option<JoinHandle<()>>,
    _temp: TempPath,
}

struct Shared {
    /// 播放中刷新直链；只在所有节点冷却后调用。
    relink: Option<RelinkFn>,
    /// `false` = 续播，等播放器先发 Range 再预取，避免白拉 0 附近。
    prime: bool,
    token: String,
    size: u64,
    file: File,
    state: Mutex<State>,
    cond: Condvar,
    shutdown: AtomicBool,
    agent: ureq::Agent,
    limiter: RateLimiter,
    #[cfg(test)]
    request_workers_running: AtomicUsize,
}

struct RateLimiter {
    bytes_per_second: AtomicU32,
    schedule: Mutex<RateSchedule>,
}

struct RateSchedule {
    next_free: Instant,
}

impl RateLimiter {
    fn new(bytes_per_second: Option<u32>) -> Self {
        Self {
            bytes_per_second: AtomicU32::new(bytes_per_second.unwrap_or(0)),
            schedule: Mutex::new(RateSchedule {
                next_free: Instant::now(),
            }),
        }
    }

    fn set(&self, bytes_per_second: Option<u32>) {
        let bytes_per_second = bytes_per_second.unwrap_or(0);
        if self
            .bytes_per_second
            .swap(bytes_per_second, Ordering::AcqRel)
            == bytes_per_second
        {
            return;
        }
        let mut schedule = self
            .schedule
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        schedule.next_free = Instant::now();
    }

    fn reserve_at(&self, bytes: u64, now: Instant) -> Duration {
        let bytes_per_second = self.bytes_per_second.load(Ordering::Acquire);
        if bytes_per_second == 0 {
            return Duration::ZERO;
        }
        let mut schedule = self
            .schedule
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let ready_at = schedule.next_free.max(now);
        let duration = Duration::from_secs_f64(bytes.max(1) as f64 / bytes_per_second as f64);
        schedule.next_free = ready_at.checked_add(duration).unwrap_or(ready_at);
        ready_at.saturating_duration_since(now)
    }

    fn wait(&self, bytes: u64, shutdown: &AtomicBool) -> bool {
        if self.bytes_per_second.load(Ordering::Acquire) == 0 {
            return !shutdown.load(Ordering::Acquire);
        }
        let mut remaining = self.reserve_at(bytes, Instant::now());
        while !remaining.is_zero() {
            thread::sleep(remaining.min(LIMIT_POLL));
            if shutdown.load(Ordering::Acquire) {
                return false;
            }
            if self.bytes_per_second.load(Ordering::Acquire) == 0 {
                return true;
            }
            remaining = remaining.saturating_sub(LIMIT_POLL);
        }
        true
    }
}

struct State {
    /// 同对象、仅 Host 不同的候选地址；第一个是主地址。换链时整体替换。
    upstreams: Vec<String>,
    /// 每次换链加一；旧地址的在途结果不能再去改新节点的冷却状态。
    url_epoch: u64,
    /// 上一次换链的时间，用于节流。
    last_relink: Option<Instant>,
    playhead: u64,
    /// 每次新的主播放请求加一；旧 reader 不能把播放头拖回旧位置。
    epoch: u64,
    /// 是否已经收到第一个 Range 请求。
    started: bool,
    /// 起播块；通常是 0，续播/探测时是播放器第一个请求的块。
    startup_anchor: u64,
    /// 起播块就绪前只让一个 worker 探路，避免把块分给死节点。
    probe_done: bool,
    /// 起播 1 MiB 窗口就绪后放开剩余 worker。
    startup_done: bool,
    /// 已证明可用的节点；后续预取优先用它，失败才重新探索。
    preferred_host: Option<usize>,
    /// 0 = 未取，1 = 取件中，2 = 已就绪，3 = 失败。
    blocks: Vec<u8>,
    claims: Vec<u64>,
    claimed_at: Vec<Instant>,
    /// 每个块当前由哪个候选节点在拉，首块对冲要避开它。
    block_host: Vec<Option<usize>>,
    next_claim: u64,
    /// 探测请求点名要的块，优先于播放头窗口领取。
    urgent: Vec<u64>,
    /// 轮转选节点，避免所有块都挤在第一个 Host。
    next_host: usize,
    /// 节点失败后的冷却截止时间。
    host_avoid_until: Vec<Option<Instant>>,
    /// 首块对冲只做一次。
    hedge_started: bool,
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
    ///
    /// `upstreams` 是同一对象、仅 Host 不同的候选地址；`prime` 为 false 时
    /// 等播放器先发 Range 再预取，续播不会白拉文件开头。
    #[cfg(test)]
    pub fn start(
        upstreams: &[String],
        size: u64,
        file_name: &str,
        prime: bool,
    ) -> Result<Self, String> {
        Self::start_with_relink(upstreams, size, file_name, prime, None, None)
    }

    /// 同 [`RangeProxy::start`]，但允许播放中换链。
    ///
    /// `relink` 在「所有候选节点都冷却」后被调用一次；返回新地址就原地替换，
    /// 已下载的分块和播放器连接都保留。
    pub fn start_with_relink(
        upstreams: &[String],
        size: u64,
        file_name: &str,
        prime: bool,
        relink: Option<RelinkFn>,
        download_limit_bps: Option<u32>,
    ) -> Result<Self, String> {
        let mut seen = HashSet::new();
        let upstreams: Vec<String> = upstreams
            .iter()
            .map(|url| url.trim())
            .filter(|url| !url.is_empty())
            .filter(|url| seen.insert((*url).to_owned()))
            .map(str::to_owned)
            .collect();
        if upstreams.is_empty() {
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
                .timeout_connect(Some(CONNECT_TIMEOUT))
                .timeout_recv_response(Some(RESPONSE_TIMEOUT))
                .timeout_per_read(Some(READ_TIMEOUT))
                .timeout_recv_body(Some(FETCH_TIMEOUT))
                .http_status_as_error(false)
                .max_idle_connections(16)
                .max_idle_connections_per_host(WORKERS)
                .build(),
        );
        let block_count = size.div_ceil(BLOCK_SIZE);
        let host_count = upstreams.len();
        let shared = Arc::new(Shared {
            relink,
            prime,
            token: token.clone(),
            size,
            file,
            state: Mutex::new(State {
                upstreams,
                url_epoch: 0,
                last_relink: None,
                playhead: 0,
                epoch: 0,
                started: false,
                startup_anchor: 0,
                probe_done: false,
                startup_done: false,
                preferred_host: None,
                blocks: vec![0; block_count as usize],
                claims: vec![0; block_count as usize],
                claimed_at: vec![Instant::now(); block_count as usize],
                block_host: vec![None; block_count as usize],
                next_claim: 0,
                urgent: Vec::new(),
                next_host: 0,
                host_avoid_until: vec![None; host_count],
                hedge_started: false,
                error: None,
            }),
            cond: Condvar::new(),
            shutdown: AtomicBool::new(false),
            agent,
            limiter: RateLimiter::new(download_limit_bps),
            #[cfg(test)]
            request_workers_running: AtomicUsize::new(0),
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
        let request_queue = Arc::new(RequestQueue::new(REQUEST_QUEUE_CAPACITY));
        let request_workers = spawn_request_workers(
            Arc::clone(&shared),
            Arc::clone(&request_queue),
            content_type,
        )?;
        let accept = {
            let accept_shared = Arc::clone(&shared);
            let accept_server = Arc::clone(&server);
            let accept_queue = Arc::clone(&request_queue);
            match thread::Builder::new()
                .name("ani-pikpak-range-server".to_owned())
                .spawn(move || serve(accept_shared, accept_server, accept_queue))
            {
                Ok(handle) => handle,
                Err(error) => {
                    shared_shutdown(&shared);
                    request_queue.close();
                    for worker in request_workers {
                        let _ = worker.join();
                    }
                    return Err(format!("无法启动 PikPak 本地串流线程：{error}"));
                }
            }
        };
        let hedge = {
            let hedge_shared = Arc::clone(&shared);
            thread::Builder::new()
                .name("ani-pikpak-range-hedge".to_owned())
                .spawn(move || hedge_first_block(hedge_shared))
                .ok()
        };

        Ok(Self {
            url: format!("http://{addr}/{token}"),
            content_type,
            server,
            shared,
            accept: Some(accept),
            request_queue,
            request_workers,
            workers,
            hedge,
            _temp: temp,
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// 动态调整上游下载限速；`None` 表示不限速。
    pub fn set_download_limit_bps(&self, limit: Option<u32>) {
        self.shared.limiter.set(limit);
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

    /// 停止本地服务。
    ///
    /// 请求 worker 会先收到关闭通知并 join；块下载线程可能仍在上游 HTTP 请求里，
    /// 由于 ureq 无法中途取消，只发停止信号，让它们返回后自行退出。
    pub fn stop(&mut self) {
        if self.accept.is_none() {
            return;
        }
        self.shared.shutdown.store(true, Ordering::Release);
        self.shared.cond.notify_all();
        self.request_queue.close();
        self.server.unblock();
        if let Some(handle) = self.accept.take() {
            let _ = handle.join();
        }
        for worker in self.request_workers.drain(..) {
            let _ = worker.join();
        }
        self.hedge.take();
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
            .spawn(move || worker(worker_shared, index))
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

struct RequestQueue {
    capacity: usize,
    state: Mutex<RequestQueueState>,
    cond: Condvar,
}

struct RequestQueueState {
    pending: VecDeque<tiny_http::Request>,
    closed: bool,
}

impl RequestQueue {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            state: Mutex::new(RequestQueueState {
                pending: VecDeque::with_capacity(capacity),
                closed: false,
            }),
            cond: Condvar::new(),
        }
    }

    fn push(&self, request: tiny_http::Request, shutdown: &AtomicBool) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        while state.pending.len() >= self.capacity {
            if state.closed || shutdown.load(Ordering::Acquire) {
                return false;
            }
            state = self
                .cond
                .wait(state)
                .unwrap_or_else(|error| error.into_inner());
        }
        if state.closed || shutdown.load(Ordering::Acquire) {
            return false;
        }
        state.pending.push_back(request);
        self.cond.notify_one();
        true
    }

    fn pop(&self) -> Option<tiny_http::Request> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        loop {
            if let Some(request) = state.pending.pop_front() {
                return Some(request);
            }
            if state.closed {
                return None;
            }
            state = self
                .cond
                .wait(state)
                .unwrap_or_else(|error| error.into_inner());
        }
    }

    fn close(&self) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.closed = true;
        state.pending.clear();
        self.cond.notify_all();
    }
}

#[cfg(test)]
struct RunningRequestWorker<'a>(&'a AtomicUsize);

#[cfg(test)]
impl<'a> RunningRequestWorker<'a> {
    fn enter(counter: &'a AtomicUsize) -> Self {
        counter.fetch_add(1, Ordering::AcqRel);
        Self(counter)
    }
}

#[cfg(test)]
impl Drop for RunningRequestWorker<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn spawn_request_workers(
    shared: Arc<Shared>,
    queue: Arc<RequestQueue>,
    content_type: &'static str,
) -> Result<Vec<JoinHandle<()>>, String> {
    let mut handles = Vec::with_capacity(REQUEST_WORKERS);
    for index in 0..REQUEST_WORKERS {
        let worker_shared = Arc::clone(&shared);
        let worker_queue = Arc::clone(&queue);
        match thread::Builder::new()
            .name(format!("ani-pikpak-range-http-{index}"))
            .spawn(move || {
                #[cfg(test)]
                let counter_shared = Arc::clone(&worker_shared);
                #[cfg(test)]
                let _running = RunningRequestWorker::enter(&counter_shared.request_workers_running);
                request_worker(worker_shared, worker_queue, content_type);
            }) {
            Ok(handle) => handles.push(handle),
            Err(error) => {
                shared_shutdown(&shared);
                queue.close();
                for worker in handles {
                    let _ = worker.join();
                }
                return Err(format!("无法启动 PikPak 本地请求线程：{error}"));
            }
        }
    }
    Ok(handles)
}

fn request_worker(shared: Arc<Shared>, queue: Arc<RequestQueue>, content_type: &'static str) {
    while let Some(request) = queue.pop() {
        if shared.shutdown.load(Ordering::Acquire) {
            return;
        }
        respond(request, Arc::clone(&shared), content_type);
    }
}

fn worker(shared: Arc<Shared>, index: usize) {
    loop {
        let (block, claim) = {
            let mut state = lock(&shared);
            loop {
                if shared.shutdown.load(Ordering::Acquire) {
                    return;
                }
                if !shared.prime && !state.started {
                    state = shared
                        .cond
                        .wait_timeout(state, WORKER_WAKE)
                        .unwrap_or_else(|error| error.into_inner())
                        .0;
                    continue;
                }
                if index > 0 && !state.probe_done {
                    // 起播块确认前只让 0 号 worker 探路，避免把块分给死节点。
                    state = shared
                        .cond
                        .wait_timeout(state, WORKER_WAKE)
                        .unwrap_or_else(|error| error.into_inner())
                        .0;
                    continue;
                }
                if index >= STARTUP_WORKERS && !state.startup_done {
                    state = shared
                        .cond
                        .wait_timeout(state, WORKER_WAKE)
                        .unwrap_or_else(|error| error.into_inner())
                        .0;
                    continue;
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
        if index == 0 {
            // 探路失败也要放行其余 worker，否则一个坏块会卡死整个预取。
            state.probe_done = true;
        }
        let current = state.claims.get(block as usize).copied() == Some(claim);
        match result {
            Ok(()) => {
                // 即使租约已经被别的 worker 接手，已经写进临时文件的数据仍然有效。
                let already_ready = state.blocks[block as usize] == 2;
                state.blocks[block as usize] = 2;
                if !state.startup_done && startup_window_ready(&state) {
                    state.startup_done = true;
                    eprintln!("[ani-qt] PikPak 起播 1 MiB 窗口已就绪，扩到 {WORKERS} 路");
                }
                if block == 0 && !already_ready {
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

/// 轮转挑一个没在冷却的节点；全在冷却时挑最早解冻的那个。
fn pick_host(state: &mut State, now: Instant, exclude: Option<usize>) -> usize {
    let count = state.host_avoid_until.len();
    if count == 0 {
        return 0;
    }
    if let Some(preferred) = state.preferred_host {
        if preferred < count
            && Some(preferred) != exclude
            && state.host_avoid_until[preferred].is_none_or(|until| until <= now)
        {
            return preferred;
        }
    }
    let start = state.next_host % count;
    for offset in 0..count {
        let index = (start + offset) % count;
        if Some(index) == exclude {
            continue;
        }
        if state.host_avoid_until[index].is_none_or(|until| until <= now) {
            state.next_host = (index + 1) % count;
            return index;
        }
    }
    let mut best: Option<(usize, Instant)> = None;
    for (index, until) in state.host_avoid_until.iter().enumerate() {
        if Some(index) == exclude {
            continue;
        }
        let until = until.unwrap_or(now);
        if best.is_none_or(|(_, best_until)| until < best_until) {
            best = Some((index, until));
        }
    }
    let (index, _) = best.unwrap_or((start, now));
    state.next_host = (index + 1) % count;
    index
}

/// 起播窗口 = anchor 起连续 `STARTUP_WORKERS` 块（通常 1 MiB）；全部就绪才放开 8 路。
fn startup_window_ready(state: &State) -> bool {
    let total = state.blocks.len() as u64;
    if total == 0 {
        return true;
    }
    let start = state.startup_anchor.min(total - 1);
    let end = (start + STARTUP_WORKERS as u64).min(total);
    state.blocks[start as usize..end as usize]
        .iter()
        .all(|status| *status == 2)
}

/// 只有当前 epoch 的 reader 能移动播放头；旧连接不能把预取拽回旧位置。
fn move_playhead(state: &mut State, epoch: u64, block: u64) -> bool {
    if state.epoch != epoch || state.playhead == block {
        return false;
    }
    state.playhead = block;
    true
}

fn fetch_block(shared: &Shared, block: u64) -> Result<(), String> {
    let start = block * BLOCK_SIZE;
    let end_exclusive = (start + BLOCK_SIZE).min(shared.size);
    let end = end_exclusive - 1;
    let expected = (end_exclusive - start) as usize;
    let mut last_error = String::new();
    let mut relinked = false;
    for attempt in 0..FETCH_RETRIES {
        if shared.shutdown.load(Ordering::Acquire) {
            return Err("PikPak 本地串流已停止".to_owned());
        }
        if !shared.limiter.wait(expected as u64, &shared.shutdown) {
            return Err("PikPak 本地串流已停止".to_owned());
        }
        let (host, url, url_epoch) = {
            let mut state = lock(shared);
            let host = pick_host(&mut state, Instant::now(), None);
            state.block_host[block as usize] = Some(host);
            (host, state.upstreams[host].clone(), state.url_epoch)
        };
        match fetch_range(&shared.agent, &url, start, end, expected) {
            Ok(bytes) => {
                shared
                    .file
                    .write_all_at(&bytes, start)
                    .map_err(|error| format!("写入 PikPak 临时文件失败：{error}"))?;
                let mut state = lock(shared);
                state.probe_done = true;
                // 换链之后旧地址的成功结果仍然有效，但不能再按旧索引改新节点状态。
                if state.url_epoch == url_epoch {
                    if let Some(until) = state.host_avoid_until.get_mut(host) {
                        *until = None;
                    }
                    if state.preferred_host.is_none() {
                        state.preferred_host = Some(host);
                        eprintln!("[ani-qt] PikPak 锁定节点 {}", host_label(&url));
                    }
                }
                return Ok(());
            }
            Err(error) => {
                eprintln!(
                    "[ani-qt] PikPak 节点 {} 分块 {block} 失败：{error}；冷却 {}s",
                    host_label(&url),
                    HOST_COOLDOWN.as_secs()
                );
                let already_ready = {
                    let mut state = lock(shared);
                    if state.url_epoch == url_epoch {
                        if let Some(until) = state.host_avoid_until.get_mut(host) {
                            *until = Some(Instant::now() + HOST_COOLDOWN);
                        }
                        if state.preferred_host == Some(host) {
                            state.preferred_host = None;
                        }
                    }
                    state.blocks[block as usize] == 2
                };
                if already_ready {
                    // 对冲/其他 worker 已经补齐这个块，不必再重试。
                    return Ok(());
                }
                last_error = error;
                if attempt + 1 < FETCH_RETRIES {
                    // 所有候选节点都冷却过一轮后先换一次直链；换到了就立刻
                    // 用新节点重取同一块，不额外等待冷却。
                    if !relinked && try_relink(shared) {
                        relinked = true;
                        continue;
                    }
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

/// 所有候选节点都冷却后刷新一次直链；返回是否换到了新地址。
///
/// 节流检查与「是否全冷却」都在同一把锁里完成，只有一个 worker 会真正发
/// 请求，其余 worker 继续退避重试现有节点。
fn try_relink(shared: &Shared) -> bool {
    let Some(relink) = shared.relink.as_ref() else {
        return false;
    };
    let now = Instant::now();
    {
        let mut state = lock(shared);
        let all_cooling = !state.upstreams.is_empty()
            && state
                .host_avoid_until
                .iter()
                .all(|until| until.is_some_and(|until| until > now));
        if !all_cooling {
            return false;
        }
        if state
            .last_relink
            .is_some_and(|at| now.saturating_duration_since(at) < RELINK_INTERVAL)
        {
            return false;
        }
        state.last_relink = Some(now);
    }
    let Some(urls) = relink() else {
        eprintln!("[ani-qt] PikPak 刷新直链没有拿到新地址，继续重试现有节点");
        return false;
    };
    let mut unique = Vec::with_capacity(urls.len());
    let mut seen = HashSet::new();
    for url in urls {
        let url = url.trim().to_owned();
        if !url.is_empty() && seen.insert(url.clone()) {
            unique.push(url);
        }
    }
    if unique.is_empty() {
        eprintln!("[ani-qt] PikPak 刷新直链返回的地址都是空的");
        return false;
    }
    let mut state = lock(shared);
    let count = unique.len();
    state.upstreams = unique;
    state.host_avoid_until = vec![None; count];
    state.block_host = vec![None; state.blocks.len()];
    state.preferred_host = None;
    state.next_host = 0;
    state.url_epoch = state.url_epoch.wrapping_add(1);
    eprintln!("[ani-qt] PikPak 已换新直链：{count} 个候选节点，继续预取");
    true
}

/// 首块同时向两个节点要，谁先给字节用谁；只对起播块做一次。
fn hedge_first_block(shared: Arc<Shared>) {
    let (block, exclude) = {
        let mut state = lock(&shared);
        loop {
            if shared.shutdown.load(Ordering::Acquire) {
                return;
            }
            if !shared.prime && !state.started {
                state = shared
                    .cond
                    .wait_timeout(state, WORKER_WAKE)
                    .unwrap_or_else(|error| error.into_inner())
                    .0;
                continue;
            }
            if state.hedge_started || state.upstreams.len() < 2 {
                return;
            }
            let block = if state.started {
                state.startup_anchor
            } else {
                0
            };
            if block >= state.blocks.len() as u64 || matches!(state.blocks[block as usize], 2 | 3) {
                return;
            }
            let Some(exclude) = state.block_host[block as usize] else {
                state = shared
                    .cond
                    .wait_timeout(state, WORKER_WAKE)
                    .unwrap_or_else(|error| error.into_inner())
                    .0;
                continue;
            };
            state.hedge_started = true;
            break (block, Some(exclude));
        }
    };

    let (host, url, url_epoch) = {
        let mut state = lock(&shared);
        if state.blocks[block as usize] == 2 {
            return;
        }
        let host = pick_host(&mut state, Instant::now(), exclude);
        (host, state.upstreams[host].clone(), state.url_epoch)
    };
    let start = block * BLOCK_SIZE;
    let end_exclusive = (start + BLOCK_SIZE).min(shared.size);
    let expected = (end_exclusive - start) as usize;
    let began = Instant::now();
    if !shared.limiter.wait(expected as u64, &shared.shutdown) {
        return;
    }
    match fetch_range(&shared.agent, &url, start, end_exclusive - 1, expected) {
        Ok(bytes) => {
            if shared.file.write_all_at(&bytes, start).is_err() {
                return;
            }
            let mut state = lock(&shared);
            let hit = state.blocks[block as usize] != 2;
            if hit {
                state.blocks[block as usize] = 2;
                state.probe_done = true;
                if state.url_epoch == url_epoch {
                    if state.preferred_host.is_none() {
                        state.preferred_host = Some(host);
                    }
                }
                if !state.startup_done && startup_window_ready(&state) {
                    state.startup_done = true;
                }
                shared.cond.notify_all();
            }
            drop(state);
            if hit {
                eprintln!(
                    "[ani-qt] PikPak 首块对冲命中 {}（{} ms）",
                    host_label(&url),
                    began.elapsed().as_millis()
                );
            }
        }
        Err(error) => {
            eprintln!("[ani-qt] PikPak 首块对冲失败 {}：{error}", host_label(&url));
            let mut state = lock(&shared);
            if state.url_epoch == url_epoch {
                if let Some(until) = state.host_avoid_until.get_mut(host) {
                    *until = Some(Instant::now() + HOST_COOLDOWN);
                }
                if state.preferred_host == Some(host) {
                    state.preferred_host = None;
                }
            }
        }
    }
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

fn serve(shared: Arc<Shared>, server: Arc<Server>, queue: Arc<RequestQueue>) {
    for request in server.incoming_requests() {
        if shared.shutdown.load(Ordering::Acquire) {
            break;
        }
        if !queue.push(request, &shared.shutdown) {
            break;
        }
    }
    queue.close();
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
    let epoch = {
        let mut state = lock(&shared);
        if primary {
            state.epoch = state.epoch.wrapping_add(1);
            state.playhead = start / BLOCK_SIZE;
            state.startup_anchor = state.playhead;
            state.startup_done |= startup_window_ready(&state);
            state.probe_done |= state.startup_done;
            // 旧位置的探测块随 seek 一起作废，避免它们跟新位置抢连接。
            state.urgent.clear();
        } else {
            let first = start / BLOCK_SIZE;
            let last = end / BLOCK_SIZE;
            for block in first..=last {
                if state.blocks[block as usize] != 2 && !state.urgent.contains(&block) {
                    state.urgent.push(block);
                }
            }
            if !state.started {
                state.startup_anchor = first;
                state.startup_done |= startup_window_ready(&state);
                state.probe_done |= state.startup_done;
            }
        }
        state.started = true;
        reset_failures(&mut state);
        shared.cond.notify_all();
        state.epoch
    };
    eprintln!(
        "[ani-qt] PikPak 本地串流请求：bytes {start}-{end}/{}（{} 字节）",
        shared.size, length
    );
    let reader = match RangeReader::new(Arc::clone(&shared), start, end + 1, primary, epoch) {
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
    epoch: u64,
}

impl RangeReader {
    fn new(
        shared: Arc<Shared>,
        start: u64,
        end: u64,
        primary: bool,
        epoch: u64,
    ) -> io::Result<Self> {
        let file = shared.file.try_clone()?;
        Ok(Self {
            shared,
            position: start,
            end,
            file,
            primary,
            epoch,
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
            if self.primary && move_playhead(&mut state, self.epoch, block) {
                self.shared.cond.notify_all();
            }
            loop {
                let stale = self.epoch != state.epoch;
                if self.shared.shutdown.load(Ordering::Acquire) {
                    return Ok(0);
                }
                match state.blocks.get(block as usize).copied().unwrap_or(3) {
                    2 => break,
                    3 if stale => return Ok(0),
                    3 => {
                        let message = state
                            .error
                            .clone()
                            .unwrap_or_else(|| "PikPak 分块读取失败".to_owned());
                        return Err(io::Error::other(message));
                    }
                    _ => {
                        if stale && state.blocks[block as usize] == 0 {
                            // 新位置已经接管；旧连接不再为旧位置领新块。
                            return Ok(0);
                        }
                        if stale {
                            let (next, timeout) = self
                                .shared
                                .cond
                                .wait_timeout(state, Duration::from_secs(2))
                                .unwrap_or_else(|error| error.into_inner());
                            state = next;
                            if timeout.timed_out() && state.blocks[block as usize] != 2 {
                                return Ok(0);
                            }
                        } else {
                            state = self
                                .shared
                                .cond
                                .wait(state)
                                .unwrap_or_else(|error| error.into_inner());
                        }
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

/// 日志里只打主机名，不把带签名的完整 URL 写出去。
fn host_label(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?']).next().unwrap_or(rest)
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
            Self::start_with_status(data, 206)
        }

        fn start_failing() -> Self {
            Self::start_with_status(vec![0; BLOCK_SIZE as usize], 500)
        }

        fn start_with_status(data: Vec<u8>, status: u16) -> Self {
            let server = Arc::new(Server::http("127.0.0.1:0").expect("upstream bind"));
            let addr = server.server_addr().to_ip().expect("upstream addr");
            let url = format!("http://{addr}/file");
            let data = Arc::new(data);
            let accept = Arc::clone(&server);
            let handle = thread::spawn(move || {
                for request in accept.incoming_requests() {
                    if status != 206 {
                        let _ = request.respond(Response::empty(StatusCode(status)));
                        continue;
                    }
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
                        StatusCode(status),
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

    #[test]
    fn rate_limiter_spaces_blocks_by_the_configured_bandwidth() {
        let limiter = RateLimiter::new(Some(1024));
        let now = Instant::now();
        assert_eq!(limiter.reserve_at(512, now), Duration::ZERO);
        let wait = limiter.reserve_at(512, now);
        assert!(
            wait >= Duration::from_millis(450) && wait <= Duration::from_millis(550),
            "unexpected wait: {wait:?}"
        );
    }

    #[test]
    fn rate_limiter_can_be_disabled_and_reconfigured() {
        let limiter = RateLimiter::new(Some(1024));
        let now = Instant::now();
        assert_eq!(limiter.reserve_at(256, now), Duration::ZERO);
        limiter.set(Some(2048));
        let now = Instant::now();
        assert_eq!(limiter.reserve_at(512, now), Duration::ZERO);
        let wait = limiter.reserve_at(512, now);
        assert!(
            wait >= Duration::from_millis(230) && wait <= Duration::from_millis(270),
            "unexpected wait: {wait:?}"
        );
        limiter.set(None);
        assert_eq!(
            limiter.reserve_at(8 * 1024 * 1024, Instant::now()),
            Duration::ZERO
        );
    }

    #[test]
    fn reapplying_the_same_rate_keeps_the_existing_schedule() {
        let limiter = RateLimiter::new(Some(1024));
        let now = Instant::now();
        assert_eq!(limiter.reserve_at(512, now), Duration::ZERO);
        limiter.set(Some(1024));
        let wait = limiter.reserve_at(512, now);
        assert!(
            wait >= Duration::from_millis(450) && wait <= Duration::from_millis(550),
            "unexpected wait: {wait:?}"
        );
    }

    fn test_client() -> ureq::Agent {
        ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                .http_status_as_error(false)
                .build(),
        )
    }

    fn test_state(playhead: u64, blocks: Vec<u8>) -> State {
        let len = blocks.len();
        State {
            upstreams: vec!["http://127.0.0.1:1/episode.mkv".to_owned()],
            url_epoch: 0,
            last_relink: None,
            playhead,
            epoch: 0,
            started: true,
            startup_anchor: playhead,
            probe_done: true,
            startup_done: true,
            preferred_host: None,
            blocks,
            claims: vec![0; len],
            claimed_at: vec![Instant::now(); len],
            block_host: vec![None; len],
            next_claim: 0,
            urgent: Vec::new(),
            next_host: 0,
            host_avoid_until: vec![None; 1],
            hedge_started: false,
            error: None,
        }
    }

    #[test]
    fn pick_host_skips_nodes_in_cooldown() {
        let now = Instant::now();
        let mut state = test_state(0, vec![0]);
        state.host_avoid_until = vec![Some(now + HOST_COOLDOWN), None, None];
        assert_eq!(pick_host(&mut state, now, None), 1);
        assert_eq!(pick_host(&mut state, now, Some(1)), 2);
        state.host_avoid_until = vec![Some(now + HOST_COOLDOWN); 3];
        state.host_avoid_until[2] = Some(now + Duration::from_secs(1));
        assert_eq!(pick_host(&mut state, now, None), 2);
    }

    #[test]
    fn preferred_host_is_reused_until_it_cools_down() {
        let now = Instant::now();
        let mut state = test_state(0, vec![0]);
        state.host_avoid_until = vec![None; 3];
        state.preferred_host = Some(2);
        assert_eq!(pick_host(&mut state, now, None), 2);
        assert_eq!(pick_host(&mut state, now, Some(2)), 0);
        state.host_avoid_until[2] = Some(now + HOST_COOLDOWN);
        assert_eq!(pick_host(&mut state, now, None), 1);
    }

    #[test]
    fn startup_window_needs_the_whole_first_mib() {
        let mut state = test_state(4, vec![0; 12]);
        state.blocks[4] = 2;
        state.blocks[5] = 2;
        state.blocks[6] = 2;
        assert!(!startup_window_ready(&state));
        state.blocks[7] = 2;
        assert!(startup_window_ready(&state));

        let tail = test_state(10, vec![2; 11]);
        assert!(startup_window_ready(&tail));
    }

    #[test]
    fn only_the_current_epoch_moves_the_playhead() {
        let mut state = test_state(0, vec![0; 4]);
        state.epoch = 2;
        assert!(!move_playhead(&mut state, 1, 3));
        assert_eq!(state.playhead, 0);
        assert!(move_playhead(&mut state, 2, 3));
        assert_eq!(state.playhead, 3);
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
            relink: None,
            prime: true,
            token: String::new(),
            size: 1024,
            file: file.try_clone().expect("clone"),
            state: Mutex::new(test_state(0, vec![2])),
            cond: Condvar::new(),
            shutdown: AtomicBool::new(false),
            agent: ureq::Agent::new_with_defaults(),
            limiter: RateLimiter::new(None),
            request_workers_running: AtomicUsize::new(0),
        });
        let mut reader = RangeReader::new(Arc::clone(&shared), 0, 5, true, 0).expect("reader");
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
        let mut proxy = RangeProxy::start(
            &[upstream.url.clone()],
            data.len() as u64,
            "episode.mkv",
            true,
        )
        .expect("proxy");
        let agent = test_client();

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

        let unsatisfiable = agent
            .get(proxy.url())
            .header("Range", "bytes=999999999-")
            .call()
            .expect("unsatisfiable range request");
        assert_eq!(unsatisfiable.status().as_u16(), 416);
        assert_eq!(
            unsatisfiable
                .headers()
                .get("content-range")
                .and_then(|value| value.to_str().ok()),
            Some(format!("bytes */{}", data.len()).as_str())
        );

        let mut full = agent.get(proxy.url()).call().expect("full request");
        assert_eq!(full.status().as_u16(), 200);
        assert_eq!(
            full.headers()
                .get("content-length")
                .and_then(|value| value.to_str().ok()),
            Some(data.len().to_string().as_str())
        );
        assert_eq!(
            full.body_mut().read_to_vec().expect("full body"),
            data.as_slice()
        );

        proxy.stop();
        upstream.stop();
    }

    #[test]
    fn proxy_serves_concurrent_ranges_with_a_fixed_request_pool() {
        let data = Arc::new(
            (0..BLOCK_SIZE * 2 + 123)
                .map(|index| (index % 251) as u8)
                .collect::<Vec<_>>(),
        );
        let mut upstream = Upstream::start((*data).clone());
        let mut proxy = RangeProxy::start(
            &[upstream.url.clone()],
            data.len() as u64,
            "episode.mkv",
            true,
        )
        .expect("proxy");
        let url = proxy.url().to_owned();

        let requests = (0..REQUEST_WORKERS + 8)
            .map(|index| {
                let url = url.clone();
                let data = Arc::clone(&data);
                thread::spawn(move || {
                    let start = (index * 7_919) % (data.len() - 1_024);
                    let end = start + 1_023;
                    let range = format!("bytes={start}-{end}");
                    let body = test_client()
                        .get(&url)
                        .header("Range", range.as_str())
                        .call()
                        .expect("concurrent range request")
                        .body_mut()
                        .read_to_vec()
                        .expect("concurrent range body");
                    assert_eq!(body, data[start..=end]);
                })
            })
            .collect::<Vec<_>>();
        for request in requests {
            request.join().expect("request thread");
        }
        assert!(proxy.shared.request_workers_running.load(Ordering::Acquire) <= REQUEST_WORKERS);

        proxy.stop();
        upstream.stop();
    }

    #[test]
    fn stopping_proxy_joins_every_request_worker() {
        let data = vec![0; BLOCK_SIZE as usize + 1];
        let mut upstream = Upstream::start(data.clone());
        let mut proxy = RangeProxy::start(
            &[upstream.url.clone()],
            data.len() as u64,
            "episode.mkv",
            true,
        )
        .expect("proxy");

        let deadline = Instant::now() + Duration::from_secs(2);
        while proxy.shared.request_workers_running.load(Ordering::Acquire) < REQUEST_WORKERS
            && Instant::now() < deadline
        {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            proxy.shared.request_workers_running.load(Ordering::Acquire),
            REQUEST_WORKERS
        );

        proxy.stop();
        assert_eq!(
            proxy.shared.request_workers_running.load(Ordering::Acquire),
            0
        );
        assert!(proxy.request_workers.is_empty());
        upstream.stop();
    }

    #[test]
    fn invalid_token_does_not_break_the_proxy() {
        let data = (0..BLOCK_SIZE + 123)
            .map(|index| (index % 251) as u8)
            .collect::<Vec<_>>();
        let mut upstream = Upstream::start(data.clone());
        let mut proxy = RangeProxy::start(
            &[upstream.url.clone()],
            data.len() as u64,
            "episode.mkv",
            true,
        )
        .expect("proxy");
        let agent = test_client();
        let base = proxy
            .url()
            .rsplit_once('/')
            .map(|(base, _)| base)
            .expect("proxy URL");

        let invalid = agent
            .get(format!("{base}/not-the-token"))
            .call()
            .expect("invalid token request");
        assert_eq!(invalid.status().as_u16(), 404);

        let body = agent
            .get(proxy.url())
            .header("Range", "bytes=1024-2047")
            .call()
            .expect("valid request after invalid token")
            .body_mut()
            .read_to_vec()
            .expect("valid body");
        assert_eq!(body, data[1024..2048]);

        proxy.stop();
        upstream.stop();
    }

    #[test]
    fn proxy_fails_over_to_a_sibling_host() {
        let data = (0..BLOCK_SIZE * 2 + 123)
            .map(|index| (index % 251) as u8)
            .collect::<Vec<_>>();
        let mut bad = Upstream::start_failing();
        let mut good = Upstream::start(data.clone());
        let mut proxy = RangeProxy::start(
            &[bad.url.clone(), good.url.clone()],
            data.len() as u64,
            "episode.mkv",
            true,
        )
        .expect("proxy");
        let agent = test_client();

        let body = agent
            .get(proxy.url())
            .header("Range", "bytes=0-1023")
            .call()
            .expect("range request")
            .body_mut()
            .read_to_vec()
            .expect("range body");
        assert_eq!(body, data[..1024]);

        proxy.stop();
        bad.stop();
        good.stop();
    }

    fn test_shared(state: State, relink: Option<RelinkFn>) -> Arc<Shared> {
        use std::time::{SystemTime, UNIX_EPOCH};

        let size = state.blocks.len() as u64 * BLOCK_SIZE;
        let path = std::env::temp_dir().join(format!(
            "ani-qt-stream-{}-{}.part",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)
            .expect("create");
        file.set_len(size).expect("len");
        let _ = std::fs::remove_file(&path);
        Arc::new(Shared {
            relink,
            prime: true,
            token: String::new(),
            size,
            file,
            state: Mutex::new(state),
            cond: Condvar::new(),
            shutdown: AtomicBool::new(false),
            agent: ureq::Agent::new_with_defaults(),
            limiter: RateLimiter::new(None),
            request_workers_running: AtomicUsize::new(0),
        })
    }

    #[test]
    fn relink_waits_until_every_node_fails() {
        let now = Instant::now();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let relink: RelinkFn = Arc::new(move || {
            counter.fetch_add(1, Ordering::Relaxed);
            Some(vec!["https://new.invalid/a.mkv".to_owned()])
        });
        let mut state = test_state(0, vec![0; 4]);
        state.upstreams = vec![
            "https://old-1.invalid/a.mkv".to_owned(),
            "https://old-2.invalid/a.mkv".to_owned(),
        ];
        state.host_avoid_until = vec![Some(now + HOST_COOLDOWN), None];
        let shared = test_shared(state, Some(relink));

        assert!(!try_relink(&shared));
        assert_eq!(calls.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn relink_replaces_every_node_once_all_are_cooling() {
        let now = Instant::now();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let relink: RelinkFn = Arc::new(move || {
            counter.fetch_add(1, Ordering::Relaxed);
            Some(vec![
                "https://new-1.invalid/a.mkv".to_owned(),
                "https://new-2.invalid/a.mkv".to_owned(),
            ])
        });
        let mut state = test_state(0, vec![0; 4]);
        state.upstreams = vec![
            "https://old-1.invalid/a.mkv".to_owned(),
            "https://old-2.invalid/a.mkv".to_owned(),
        ];
        state.host_avoid_until = vec![Some(now + HOST_COOLDOWN); 2];
        let shared = test_shared(state, Some(relink));

        assert!(try_relink(&shared));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        let state = lock(&shared);
        assert_eq!(state.upstreams.len(), 2);
        assert!(state.upstreams[0].contains("new-1"));
        assert_eq!(state.url_epoch, 1);
        assert!(state.host_avoid_until.iter().all(Option::is_none));
    }

    #[test]
    fn a_second_relink_waits_for_the_interval() {
        let now = Instant::now();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let relink: RelinkFn = Arc::new(move || {
            counter.fetch_add(1, Ordering::Relaxed);
            Some(vec!["https://new.invalid/a.mkv".to_owned()])
        });
        let mut state = test_state(0, vec![0; 4]);
        state.upstreams = vec!["https://old.invalid/a.mkv".to_owned()];
        state.host_avoid_until = vec![Some(now + HOST_COOLDOWN)];
        state.last_relink = Some(now);
        let shared = test_shared(state, Some(relink));

        assert!(!try_relink(&shared));
        assert_eq!(calls.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn proxy_switches_to_fresh_links_mid_stream() {
        let data = (0..BLOCK_SIZE * 2 + 123)
            .map(|index| (index % 251) as u8)
            .collect::<Vec<_>>();
        let mut bad = Upstream::start_failing();
        let mut good = Upstream::start(data.clone());
        let fresh = good.url.clone();
        let mut proxy = RangeProxy::start_with_relink(
            &[bad.url.clone()],
            data.len() as u64,
            "episode.mkv",
            true,
            Some(Arc::new(move || Some(vec![fresh.clone()]))),
            None,
        )
        .expect("proxy");
        let agent = test_client();

        let body = agent
            .get(proxy.url())
            .header("Range", "bytes=0-1023")
            .call()
            .expect("range request")
            .body_mut()
            .read_to_vec()
            .expect("range body");
        assert_eq!(body, data[..1024]);

        proxy.stop();
        bad.stop();
        good.stop();
    }
}
