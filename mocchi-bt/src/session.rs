use std::collections::{HashMap, HashSet};
use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, UNIX_EPOCH};

use librqbit::{
    api::TorrentIdOrHash, limits::LimitsConfig, AddTorrent, AddTorrentOptions, DhtSessionConfig,
    ListenerOptions, Magnet, ManagedTorrent, Session as RqbitSession, SessionOptions,
};
use tokio::io::AsyncReadExt;
use tokio::sync::{Mutex as AsyncMutex, OnceCell, RwLock as AsyncRwLock};

use crate::config::Config;
use crate::select::{auto_video, safe_file_name, selection, video_files, video_title};
use crate::server::StreamServer;
use crate::{Entry, VideoFile};

const SUBTITLE_DOWNLOAD_LIMIT: u64 = 16 * 1024 * 1024;
const META_FILE_LIMIT: u64 = 16 * 1024 * 1024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
const META_CACHE_LIMIT: usize = 256;
const BACKGROUND_RUNTIME_WORKERS: usize = 2;

static BACKGROUND_RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
static SHARED_SESSION: OnceCell<Arc<RqbitSession>> = OnceCell::const_new();
static SHARED_LIMITS: Mutex<SharedLimits> = Mutex::new(SharedLimits {
    download_bps: 0,
    upload_bps: 0,
});
static TORRENT_ADDS: AsyncRwLock<()> = AsyncRwLock::const_new(());
static TORRENT_LOCKS: OnceLock<Mutex<HashMap<String, Arc<AsyncMutex<()>>>>> = OnceLock::new();
static TORRENT_LEASES: OnceLock<Mutex<HashMap<String, TorrentGroup>>> = OnceLock::new();
static NEXT_LEASE_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SharedLimits {
    download_bps: u32,
    upload_bps: u32,
}

/// 所有 BT 任务共用一个 tokio runtime，避免每个任务都创建 I/O 线程。
fn background_runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    if let Some(runtime) = BACKGROUND_RUNTIME.get() {
        return Ok(runtime);
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(BACKGROUND_RUNTIME_WORKERS)
        // tokio::fs 的阻塞任务按需起线程；给它们同样的小上限，避免一次
        // 元数据/分片 I/O 就留下多条常驻磁盘线程。
        .max_blocking_threads(BACKGROUND_RUNTIME_WORKERS)
        .enable_all()
        .thread_name("mocchi-bt-bg")
        .build()
        .map_err(|err| format!("无法启动后台 BT 运行时：{err}"))?;
    let _ = BACKGROUND_RUNTIME.set(runtime);
    BACKGROUND_RUNTIME
        .get()
        .ok_or_else(|| "后台 BT 运行时初始化失败".to_owned())
}

fn shared_limits() -> SharedLimits {
    *SHARED_LIMITS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn apply_limits(session: &RqbitSession, limits: SharedLimits) {
    session
        .ratelimits
        .set_download_bps(NonZeroU32::new(limits.download_bps));
    session
        .ratelimits
        .set_upload_bps(NonZeroU32::new(limits.upload_bps));
}

/// 设置所有 BT torrent 共用的总量限额。`None` 表示不限速。
pub fn set_shared_limits(download: Option<u32>, upload: Option<u32>) {
    let next = SharedLimits {
        download_bps: download.unwrap_or(0),
        upload_bps: upload.unwrap_or(0),
    };
    let mut current = SHARED_LIMITS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let previous = *current;
    if previous == next {
        return;
    }
    *current = next;
    if let Some(session) = SHARED_SESSION.get() {
        if previous.download_bps != next.download_bps {
            session
                .ratelimits
                .set_download_bps(NonZeroU32::new(next.download_bps));
        }
        if previous.upload_bps != next.upload_bps {
            session
                .ratelimits
                .set_upload_bps(NonZeroU32::new(next.upload_bps));
        }
    }
}

async fn shared_session(config: &Config) -> Result<Arc<RqbitSession>, String> {
    let initial = shared_limits();
    let session = SHARED_SESSION
        .get_or_try_init(|| async {
            RqbitSession::new_with_opts(
                config.download_dir.clone(),
                SessionOptions {
                    dht: Some(DhtSessionConfig {
                        persistence: None,
                        ..DhtSessionConfig::default()
                    }),
                    listen: Some(ListenerOptions::default()),
                    ratelimits: LimitsConfig {
                        download_bps: NonZeroU32::new(initial.download_bps),
                        upload_bps: NonZeroU32::new(initial.upload_bps),
                    },
                    peer_filter: Some(crate::filter::peer_filter()),
                    runtime_worker_threads: Some(BACKGROUND_RUNTIME_WORKERS),
                    ..SessionOptions::default()
                },
            )
            .await
            .map_err(|err| format!("BT 会话启动失败：{err}"))
        })
        .await
        .map(Arc::clone)?;

    // 初始化期间限速可能已经变化；发布共享会话后，在锁内再应用一次最新值。
    let current = SHARED_LIMITS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if *current != initial {
        apply_limits(&session, *current);
    }
    Ok(session)
}

/// 跨线程停止标记；不依赖 tokio，界面线程可以直接置位。
#[derive(Debug, Default)]
pub struct StopToken {
    stopped: AtomicBool,
}

impl StopToken {
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
}

#[derive(Default)]
pub(crate) struct DownloadState {
    requested: AtomicBool,
    started: AtomicBool,
    ready: AtomicBool,
    start_lock: AsyncMutex<()>,
}

impl DownloadState {
    pub fn request(&self) {
        self.requested.store(true, Ordering::Release);
    }

    pub fn requested(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }

    pub fn started(&self) -> bool {
        self.started.load(Ordering::Acquire)
    }

    pub fn mark_ready(&self) {
        self.ready.store(true, Ordering::Release);
    }

    pub fn ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    pub async fn start(
        &self,
        session: &Arc<RqbitSession>,
        handle: &Arc<ManagedTorrent>,
    ) -> Result<(), String> {
        if self.started() {
            return Ok(());
        }
        let _guard = self.start_lock.lock().await;
        if self.started() {
            return Ok(());
        }
        if matches!(handle.stats().state, librqbit::TorrentStatsState::Live) {
            self.started.store(true, Ordering::Release);
            return Ok(());
        }
        if let Err(err) = session.unpause(handle).await {
            // 另一个任务可能刚把同一个 torrent 启动起来；此时再次 unpause
            // 会返回 “torrent is already live”，但共享下载已经在运行。
            if !matches!(handle.stats().state, librqbit::TorrentStatsState::Live) {
                return Err(format!("启动 BT 下载失败：{err}"));
            }
        }
        self.started.store(true, Ordering::Release);
        Ok(())
    }
}

/// 一次 BT 播放的生命周期事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// 已添加磁力，正在等种子元数据。
    Resolving,
    /// 合集里有多个视频，需要调用方选择要播放的文件。
    Candidates {
        videos: Vec<VideoFile>,
        /// 当前播放上下文里的集数，界面可用来高亮推荐项。
        episode_hint: Option<u32>,
    },
    /// 本地串流已经可用，可以交给播放器。
    Streaming {
        url: String,
        title: String,
        file_name: String,
        video_bytes: u64,
        subtitle_count: usize,
    },
    /// 仅下载模式已经选出文件，不需要本地串流地址。
    Downloading {
        title: String,
        file_name: String,
        video_bytes: u64,
        subtitle_count: usize,
    },
    /// 外挂字幕已经落到本地缓存；`note` 是下载失败等非致命提示。
    Subtitles {
        paths: Vec<PathBuf>,
        note: Option<String>,
    },
    /// 选中文件已缓存的字节数（不是整包进度）。
    Progress {
        bytes: u64,
        total_bytes: u64,
        bytes_per_second: u64,
        uploaded_bytes: u64,
        upload_bytes_per_second: u64,
        /// 当前保持连接的 peer 数（包含只做种的 peer）。
        peers: u32,
        /// 其中非 seeder 的连接数，也就是可能在向本机下载的 peer。
        leechers: u32,
        /// BT 入站监听端口；0 表示未知。
        listen_port: u16,
        /// 种子元数据里配置的 tracker 数量。
        tracker_count: u32,
        /// DHT 是否启用。
        dht_enabled: bool,
        /// 当前 DHT 路由表里的节点数（IPv4 + IPv6）。
        dht_nodes: u32,
        /// 选中的视频与字幕都已下载完成。
        finished: bool,
    },
    Failed(String),
    Stopped,
}

/// 本地 BT 缓存的完整程度。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheState {
    /// 没有元数据、没有选中集，或目标文件不存在 / 没有任何数据。
    Missing,
    /// 目标文件已经有一部分数据，但还没有下完。
    Partial,
    /// 目标文件的数据已经完整。
    Complete,
}

impl CacheState {
    pub fn is_complete(self) -> bool {
        matches!(self, Self::Complete)
    }
}

/// 本地缓存里的一个视频文件，用于下载页按番剧分组展示。
#[derive(Debug, Clone)]
pub struct CachedResource {
    /// 与 `cache_key(source)` 对应，用来和观看历史 / 下载任务对齐。
    pub cache_key: String,
    pub infohash: String,
    pub torrent_name: String,
    pub file_name: String,
    pub file_path: PathBuf,
    pub episode: Option<u32>,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub complete: bool,
}

/// 磁力 / 种子地址对应的元数据缓存键。
pub fn cache_key(source: &str) -> String {
    meta_key(source)
}

/// 检查某个资源在本地 BT 缓存里的完整程度。
///
/// 只读缓存的 `.torrent` 元数据和目标文件实际落盘的数据区，不启动 BT、
/// 不联网。续播用它优先复用完整缓存；部分缓存仍交给原来的播放方式决定。
pub fn local_cache(config: &Config, source: &str, episode: Option<u32>) -> CacheState {
    let Some((len, path)) = cached_video(config, source, episode) else {
        return CacheState::Missing;
    };
    cache_state(&path, len)
}

/// 找出这个资源在当前集数下已经落盘的视频文件；只读元数据和目录，不联网。
pub fn cached_file(config: &Config, source: &str, episode: Option<u32>) -> Option<PathBuf> {
    cached_video(config, source, episode)
        .map(|(_, path)| path)
        .filter(|path| path.is_file())
}

/// 当前资源已落盘的数据区间，按文件长度归一化到 0..1。
///
/// 只读磁盘，不联网；返回空表示还没有可用的本地缓存。区间按字节位置归一化，
/// 画到时间轴上只是近似（视频码率可能变化），但能如实反映下载了哪些部分。
pub fn cached_ranges(config: &Config, source: &str, episode: Option<u32>) -> Vec<(f64, f64)> {
    let Some((len, path)) = cached_video(config, source, episode) else {
        return Vec::new();
    };
    if len == 0 {
        return Vec::new();
    }
    let Some(ranges) = stored_ranges(&path, len) else {
        return Vec::new();
    };
    ranges
        .into_iter()
        .filter_map(|(start, end)| {
            let start = start as f64 / len as f64;
            let end = end as f64 / len as f64;
            (end > start).then_some((start.clamp(0.0, 1.0), end.clamp(0.0, 1.0)))
        })
        .collect()
}

/// 扫描元数据与下载目录，列出所有已经落盘的视频文件。
///
/// 只读磁盘，不联网；同一文件即使被不同来源的元数据引用也只返回一次。
pub fn cached_resources(config: &Config) -> Vec<CachedResource> {
    CacheIndex::load(config).resources(config)
}

/// 一次扫描 `.torrent` 元数据得到的索引；同一份索引可以反复查询多个任务。
pub struct CacheIndex {
    torrents: HashMap<String, CachedTorrent>,
}

struct CachedTorrent {
    cache_key: String,
    infohash: String,
    torrent_name: String,
    name: Option<String>,
    videos: Vec<VideoFile>,
}

impl CacheIndex {
    /// 读取并解析元数据目录里的全部 torrent；任务多时避免逐个任务重复解析。
    pub fn load(config: &Config) -> Self {
        let mut torrents = HashMap::new();
        let Ok(entries) = fs::read_dir(&config.meta_dir) else {
            return Self { torrents };
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("torrent") {
                continue;
            }
            let Some(key) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            let Some(bytes) = read_cached_torrent(&config.meta_dir, key) else {
                continue;
            };
            if let Some(torrent) = CachedTorrent::from_bytes(key, &bytes) {
                torrents.insert(key.to_owned(), torrent);
            }
        }
        Self { torrents }
    }

    fn get(&self, source: &str) -> Option<&CachedTorrent> {
        let source = source.trim();
        if source.is_empty() {
            return None;
        }
        self.torrents.get(&meta_key(source))
    }

    /// 检查某个资源在本地缓存里的完整程度。
    pub fn local_cache(&self, config: &Config, source: &str, episode: Option<u32>) -> CacheState {
        let Some((len, path)) = self.cached_video(config, source, episode) else {
            return CacheState::Missing;
        };
        cache_state(&path, len)
    }

    /// 找出这个资源在当前集数下已经落盘的视频文件。
    pub fn cached_file(
        &self,
        config: &Config,
        source: &str,
        episode: Option<u32>,
    ) -> Option<PathBuf> {
        self.cached_video(config, source, episode)
            .map(|(_, path)| path)
            .filter(|path| path.is_file())
    }

    fn cached_video(
        &self,
        config: &Config,
        source: &str,
        episode: Option<u32>,
    ) -> Option<(u64, PathBuf)> {
        self.get(source)?.cached_video(config, episode)
    }

    /// 用已解析的元数据生成缓存库条目；数据区仍按文件做 SEEK_DATA/SEEK_HOLE。
    pub fn resources(&self, config: &Config) -> Vec<CachedResource> {
        let mut resources = Vec::new();
        let mut seen = HashSet::new();
        for torrent in self.torrents.values() {
            torrent.resources(config, &mut resources, &mut seen);
        }
        sort_resources(&mut resources);
        resources
    }
}

impl CachedTorrent {
    fn from_bytes(key: &str, bytes: &[u8]) -> Option<Self> {
        let torrent = librqbit::torrent_from_bytes(bytes).ok()?;
        let infohash = torrent.info_hash.as_string();
        let info = torrent.info.data.validate().ok()?;
        let name = info.name().map(|name| name.to_string());
        let torrent_name = name.clone().unwrap_or_else(|| key.to_owned());
        let entries = info
            .iter_file_details()
            .enumerate()
            .map(|(index, file)| Entry {
                index,
                path: file.filename.to_pathbuf(),
                len: file.len,
            })
            .collect::<Vec<_>>();
        let videos = video_files(&entries);
        Some(Self {
            cache_key: key.to_owned(),
            infohash,
            torrent_name,
            name,
            videos,
        })
    }

    fn selected_video(&self, meta_dir: &Path, episode: Option<u32>) -> Option<VideoFile> {
        episode
            .and_then(|episode| read_cached_selection(meta_dir, &self.infohash, episode))
            .and_then(|index| {
                self.videos
                    .iter()
                    .find(|video| video.index == index)
                    .cloned()
            })
            .or_else(|| auto_video(&self.videos, episode))
    }

    fn video_path(&self, config: &Config, video: &VideoFile) -> PathBuf {
        let direct = config.download_dir.join(&video.path);
        let nested = self
            .name
            .as_ref()
            .map(|name| config.download_dir.join(name).join(&video.path))
            .unwrap_or_else(|| direct.clone());
        if nested.is_file() {
            nested
        } else {
            direct
        }
    }

    fn cached_video(&self, config: &Config, episode: Option<u32>) -> Option<(u64, PathBuf)> {
        let video = self.selected_video(&config.meta_dir, episode)?;
        Some((video.len, self.video_path(config, &video)))
    }

    fn resources(
        &self,
        config: &Config,
        resources: &mut Vec<CachedResource>,
        seen: &mut HashSet<PathBuf>,
    ) {
        for video in &self.videos {
            let path = self.video_path(config, video);
            let Some(stored) = stored_bytes(&path) else {
                continue;
            };
            if stored == 0 || !seen.insert(path.clone()) {
                continue;
            }
            resources.push(CachedResource {
                cache_key: self.cache_key.clone(),
                infohash: self.infohash.clone(),
                torrent_name: self.torrent_name.clone(),
                file_name: path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| video.path.to_string_lossy().into_owned()),
                file_path: path,
                episode: video.episode,
                total_bytes: video.len,
                downloaded_bytes: stored.min(video.len),
                complete: stored >= video.len,
            });
        }
    }
}

fn cache_state(path: &Path, len: u64) -> CacheState {
    match stored_bytes(path) {
        Some(stored) if stored >= len => CacheState::Complete,
        Some(stored) if stored > 0 => CacheState::Partial,
        _ => CacheState::Missing,
    }
}

fn sort_resources(resources: &mut [CachedResource]) {
    resources.sort_by(|left, right| {
        left.torrent_name
            .cmp(&right.torrent_name)
            .then_with(|| left.episode.cmp(&right.episode))
            .then_with(|| left.file_name.cmp(&right.file_name))
            .then_with(|| left.file_path.cmp(&right.file_path))
    });
}

fn cached_video(config: &Config, source: &str, episode: Option<u32>) -> Option<(u64, PathBuf)> {
    let source = source.trim();
    if source.is_empty() {
        return None;
    }
    let key = meta_key(source);
    let bytes = read_cached_torrent(&config.meta_dir, &key)?;
    CachedTorrent::from_bytes(&key, &bytes)?.cached_video(config, episode)
}

/// 已写入数据的逻辑字节数（不含稀疏空洞）。
///
/// 下载库会先把文件 `set_len` 到完整长度，因此不能只看文件长度；而按磁盘块
/// 统计又会被 btrfs/zfs 压缩和 reflink 干扰。用 SEEK_DATA/SEEK_HOLE 扫一遍
/// 数据区，既能识别未完成的空洞，也不受压缩影响。
#[cfg(unix)]
fn stored_bytes(path: &Path) -> Option<u64> {
    let len = fs::metadata(path).ok()?.len();
    match stored_ranges(path, len) {
        Some(ranges) => Some(
            ranges
                .iter()
                .map(|(start, end)| end - start)
                .sum::<u64>()
                .min(len),
        ),
        None => allocated_bytes(path),
    }
}

#[cfg(unix)]
fn stored_ranges(path: &Path, len: u64) -> Option<Vec<(u64, u64)>> {
    use std::io;
    use std::os::fd::AsRawFd;

    let file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len().min(len);
    if len == 0 {
        return Some(Vec::new());
    }
    let fd = file.as_raw_fd();
    let mut ranges: Vec<(u64, u64)> = Vec::new();
    let mut offset = 0i64;
    while offset < len as i64 {
        // SAFETY: `fd` 在循环期间保持打开，lseek 不访问用户内存。
        let data = unsafe { libc::lseek(fd, offset, libc::SEEK_DATA) };
        if data < 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::ENXIO) {
                break;
            }
            return None;
        }
        // SAFETY: 同上，`data` 是文件内的有效偏移。
        let hole = unsafe { libc::lseek(fd, data, libc::SEEK_HOLE) };
        if hole < 0 || hole <= data {
            return None;
        }
        let start = data as u64;
        let end = (hole as u64).min(len);
        if end > start {
            if let Some(last) = ranges.last_mut() {
                if last.1 == start {
                    last.1 = end;
                    offset = hole;
                    continue;
                }
            }
            ranges.push((start, end));
        }
        offset = hole;
    }
    Some(ranges)
}

#[cfg(unix)]
fn allocated_bytes(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;

    let metadata = fs::metadata(path).ok()?;
    Some(metadata.blocks().saturating_mul(512))
}

#[cfg(not(unix))]
fn stored_bytes(path: &Path) -> Option<u64> {
    fs::metadata(path).ok().map(|metadata| metadata.len())
}

#[cfg(not(unix))]
fn stored_ranges(path: &Path, len: u64) -> Option<Vec<(u64, u64)>> {
    let actual = fs::metadata(path).ok()?.len().min(len);
    Some(if actual == 0 {
        Vec::new()
    } else {
        vec![(0, actual)]
    })
}

/// BT 会话句柄。`stop` 只置位，不等后台线程收尾。
pub struct Session {
    stop: Arc<StopToken>,
    choice: Arc<Choice>,
    download: Arc<DownloadState>,
}

#[derive(Debug, Default)]
struct Choice {
    selected: Mutex<Option<usize>>,
}

impl Session {
    pub fn start(
        source: &str,
        config: Config,
        episode: Option<u32>,
        notify: impl Fn(Event) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::spawn(source, config, episode, notify, false)
    }

    /// 只把选中的视频与字幕下到本地，不启动 HTTP 串流服务。
    pub fn start_download(
        source: &str,
        config: Config,
        episode: Option<u32>,
        notify: impl Fn(Event) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::spawn(source, config, episode, notify, true)
    }

    fn spawn(
        source: &str,
        config: Config,
        episode: Option<u32>,
        notify: impl Fn(Event) + Send + Sync + 'static,
        download_only: bool,
    ) -> Result<Self, String> {
        let source = source.trim().to_owned();
        let lower = source.to_ascii_lowercase();
        let is_magnet = lower.starts_with("magnet:?");
        let is_torrent_url = lower.starts_with("http://") || lower.starts_with("https://");
        if !is_magnet && !is_torrent_url {
            return Err("请粘贴磁力链接或 http(s) 种子地址".to_owned());
        }
        if is_magnet && !lower.contains("xt=urn:btih:") {
            return Err("磁力链接缺少 btih 信息哈希".to_owned());
        }
        config.prepare()?;

        let stop = Arc::new(StopToken::default());
        let thread_stop = Arc::clone(&stop);
        let choice = Arc::new(Choice::default());
        let thread_choice = Arc::clone(&choice);
        let download = Arc::new(DownloadState::default());
        let thread_download = Arc::clone(&download);
        let notify = Arc::new(notify);
        background_runtime()?.spawn(run_task(
            source,
            config,
            episode,
            thread_stop,
            thread_choice,
            notify,
            download_only,
            thread_download,
        ));
        Ok(Self {
            stop,
            choice,
            download,
        })
    }

    pub fn stop(&self) {
        self.stop.stop();
    }

    pub fn start_downloading(&self) {
        self.download.request();
    }

    /// 在收到 [`Event::Candidates`] 后选择要播放的文件。
    pub fn choose_file(&self, index: usize) -> Result<(), String> {
        if self.stop.is_stopped() {
            return Err("BT 会话已经停止".to_owned());
        }
        let mut selected = self
            .choice
            .selected
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if selected.is_some() {
            return Err("已经选择过视频".to_owned());
        }
        *selected = Some(index);
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

struct TorrentGroup {
    leases: HashMap<u64, HashSet<usize>>,
    /// 上次真正下发给 librqbit 的并集；`None` 表示刚添加、尚未收窄。
    applied: Option<HashSet<usize>>,
}

struct TorrentLease {
    id: u64,
    key: String,
    session: Arc<RqbitSession>,
    handle: Arc<ManagedTorrent>,
}

impl TorrentLease {
    /// 更新当前任务需要的文件，并把所有任务的并集交给 librqbit。
    async fn set_files(&self, files: HashSet<usize>) -> Result<(), String> {
        // 与添加 / 释放使用同一顺序：先拿全局读写锁，再拿 torrent 锁。
        let _adds = TORRENT_ADDS.read().await;
        let lock = torrent_lock(&self.key);
        let _torrent = lock.lock().await;
        let union = {
            let mut groups = torrent_leases()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let group = groups
                .get_mut(&self.key)
                .ok_or_else(|| "共享 BT 任务已经释放".to_owned())?;
            let selected = group
                .leases
                .get_mut(&self.id)
                .ok_or_else(|| "共享 BT 任务已经释放".to_owned())?;
            *selected = files;
            let union = lease_union(&group.leases);
            if group.applied.as_ref() == Some(&union) {
                return Ok(());
            }
            union
        };
        self.session
            .update_only_files(&self.handle, &union)
            .await
            .map_err(|err| format!("设置按需下载文件失败：{err}"))?;
        let mut groups = torrent_leases()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(group) = groups.get_mut(&self.key) {
            group.applied = Some(union);
        }
        Ok(())
    }
}

impl Drop for TorrentLease {
    fn drop(&mut self) {
        let session = Arc::clone(&self.session);
        let handle = Arc::clone(&self.handle);
        let key = self.key.clone();
        let id = self.id;
        match background_runtime() {
            Ok(runtime) => {
                runtime.spawn(release_torrent(session, handle, key, id));
            }
            Err(err) => eprintln!("[mocchi] 无法回收共享 BT 任务：{err}"),
        }
    }
}

fn torrent_leases() -> &'static Mutex<HashMap<String, TorrentGroup>> {
    TORRENT_LEASES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn torrent_lock(key: &str) -> Arc<AsyncMutex<()>> {
    let mut locks = TORRENT_LOCKS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    Arc::clone(locks.entry(key.to_owned()).or_default())
}

fn lease_union(leases: &HashMap<u64, HashSet<usize>>) -> HashSet<usize> {
    leases
        .values()
        .flat_map(|files| files.iter().copied())
        .collect()
}

fn selected_progress(file_progress: &[u64], entries: &[Entry], files: &HashSet<usize>) -> u64 {
    // torrent 的 progress_bytes / finished 是所有任务文件并集的结果，不能拿来
    // 判断某个任务是否下完；这里只累加该任务选中文件的 per-file 进度。
    files
        .iter()
        .filter_map(|index| {
            let entry = entries.get(*index)?;
            let bytes = file_progress.get(*index).copied().unwrap_or(0);
            Some(bytes.min(entry.len))
        })
        .sum()
}

fn retain_torrent(handle: &ManagedTorrent) -> u64 {
    let key = handle.info_hash().as_string();
    let id = NEXT_LEASE_ID.fetch_add(1, Ordering::Relaxed);
    let mut groups = torrent_leases()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    groups
        .entry(key)
        .and_modify(|group| {
            group.leases.insert(id, HashSet::new());
        })
        .or_insert_with(|| {
            let mut leases = HashMap::new();
            leases.insert(id, HashSet::new());
            TorrentGroup {
                leases,
                applied: None,
            }
        });
    id
}

enum TorrentRelease {
    Delete,
    Update(HashSet<usize>),
}

async fn release_torrent(
    session: Arc<RqbitSession>,
    handle: Arc<ManagedTorrent>,
    key: String,
    id: u64,
) {
    // 新任务添加期间持有读锁。删除拿到写锁后，才能安全判断是否还有新任务
    // 正在添加同一个 torrent。
    let _adds = TORRENT_ADDS.write().await;
    let lock = torrent_lock(&key);
    let _torrent = lock.lock().await;
    let action = {
        let mut groups = torrent_leases()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(group) = groups.get_mut(&key) else {
            return;
        };
        if group.leases.remove(&id).is_none() {
            return;
        }
        if group.leases.is_empty() {
            groups.remove(&key);
            TorrentRelease::Delete
        } else {
            let union = lease_union(&group.leases);
            if group.applied.as_ref() == Some(&union) {
                return;
            }
            TorrentRelease::Update(union)
        }
    };
    match action {
        TorrentRelease::Delete => {
            if let Err(err) = session
                .delete(TorrentIdOrHash::Hash(handle.info_hash()), false)
                .await
            {
                eprintln!("[mocchi] 移除共享 BT 任务失败：{err}");
            }
        }
        TorrentRelease::Update(union) => match session.update_only_files(&handle, &union).await {
            Ok(()) => {
                let mut groups = torrent_leases()
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if let Some(group) = groups.get_mut(&key) {
                    group.applied = Some(union);
                }
            }
            Err(err) => eprintln!("[mocchi] 更新共享 BT 文件选择失败：{err}"),
        },
    }
}

fn torrent_key_hint(source: &str, cached: Option<&[u8]>) -> Option<String> {
    if source.to_ascii_lowercase().starts_with("magnet:") {
        return Magnet::parse(source)
            .ok()?
            .as_id20()
            .map(|id| id.as_string());
    }
    let torrent = librqbit::torrent_from_bytes(cached?).ok()?;
    Some(torrent.info_hash.as_string())
}

async fn add_and_retain(
    session: &Arc<RqbitSession>,
    source: &str,
    cached: Option<Vec<u8>>,
    stop: &StopToken,
    meta_dir: &Path,
    meta_key: &str,
) -> Result<Option<TorrentLease>, String> {
    let added = if let Some(bytes) = cached {
        match session
            .add_torrent(
                AddTorrent::TorrentFileBytes(bytes.into()),
                Some(add_options()),
            )
            .await
        {
            Ok(added) => added,
            Err(err) => {
                eprintln!("[mocchi] 种子元数据缓存不可用，重新解析：{err}");
                let _ = fs::remove_file(meta_path(meta_dir, meta_key));
                tokio::select! {
                    result = session.add_torrent(
                        AddTorrent::from_url(source),
                        Some(add_options()),
                    ) => result.map_err(|err| format!("添加种子失败：{err}"))?,
                    _ = wait_stopped(stop) => {
                        return Ok(None);
                    }
                }
            }
        }
    } else {
        tokio::select! {
            result = session.add_torrent(
                AddTorrent::from_url(source),
                Some(add_options()),
            ) => result.map_err(|err| format!("添加种子失败：{err}"))?,
            _ = wait_stopped(stop) => {
                return Ok(None);
            }
        }
    };
    let handle = added
        .into_handle()
        .ok_or_else(|| "磁力没有返回可管理的种子".to_owned())?;
    let key = handle.info_hash().as_string();
    let id = retain_torrent(&handle);
    Ok(Some(TorrentLease {
        id,
        key,
        session: Arc::clone(session),
        handle,
    }))
}

async fn add_with_lifecycle(
    session: &Arc<RqbitSession>,
    source: &str,
    cached: Option<Vec<u8>>,
    stop: &StopToken,
    meta_dir: &Path,
    meta_key: &str,
) -> Result<Option<TorrentLease>, String> {
    // 同一 infohash 的添加串行；不同任务仍可并行解析磁力或下载 .torrent。
    // 添加期间持读锁，最后一个引用释放后的删除必须等所有正在添加的任务完成。
    let _adds = TORRENT_ADDS.read().await;
    let key = torrent_key_hint(source, cached.as_deref());
    let lock = key.map(|key| torrent_lock(&key));
    let _torrent = match lock.as_ref() {
        Some(lock) => Some(lock.lock().await),
        None => None,
    };
    add_and_retain(session, source, cached, stop, meta_dir, meta_key).await
}

#[allow(clippy::too_many_arguments)]
async fn run_task(
    source: String,
    config: Config,
    episode: Option<u32>,
    stop: Arc<StopToken>,
    choice: Arc<Choice>,
    notify: Arc<dyn Fn(Event) + Send + Sync>,
    download_only: bool,
    download: Arc<DownloadState>,
) {
    let result = run_inner(
        &source,
        config,
        episode,
        Arc::clone(&stop),
        Arc::clone(&choice),
        Arc::clone(&notify),
        download_only,
        download,
    )
    .await;
    if let Err(reason) = result {
        if !stop.is_stopped() {
            notify(Event::Failed(reason));
        }
    }
    notify(Event::Stopped);
}

#[allow(clippy::too_many_arguments)]
async fn run_inner(
    source: &str,
    config: Config,
    episode: Option<u32>,
    stop: Arc<StopToken>,
    choice: Arc<Choice>,
    notify: Arc<dyn Fn(Event) + Send + Sync>,
    download_only: bool,
    download: Arc<DownloadState>,
) -> Result<(), String> {
    let meta_key = meta_key(source);
    let cached = read_cached_torrent(&config.meta_dir, &meta_key);
    let cached_hit = cached.is_some();
    if !cached_hit {
        notify(Event::Resolving);
    }
    let session = shared_session(&config).await?;

    let lease =
        match add_with_lifecycle(&session, source, cached, &stop, &config.meta_dir, &meta_key)
            .await?
        {
            Some(lease) => lease,
            None => return Ok(()),
        };
    let handle = Arc::clone(&lease.handle);

    tokio::select! {
        result = handle.wait_until_initialized() => {
            result.map_err(|err| {
                if cached_hit {
                    format!("初始化种子失败：{err}")
                } else {
                    format!("获取种子信息失败：{err}")
                }
            })?;
        }
        _ = wait_stopped(&stop) => {
            return Ok(());
        }
    }
    if stop.is_stopped() {
        return Ok(());
    }

    if let Ok(bytes) = handle.with_metadata(|metadata| metadata.torrent_bytes.to_vec()) {
        write_cached_torrent(&config.meta_dir, &meta_key, &bytes).await;
    }
    let infohash = handle.info_hash().as_string();
    let entries = handle
        .with_metadata(|metadata| {
            metadata
                .file_infos
                .iter()
                .enumerate()
                .map(|(index, file)| Entry {
                    index,
                    path: file.relative_filename.clone(),
                    len: file.len,
                })
                .collect::<Vec<_>>()
        })
        .map_err(|err| format!("读取种子文件列表失败：{err}"))?;
    let tracker_count = handle
        .with_metadata(|metadata| {
            librqbit::torrent_from_bytes(&metadata.torrent_bytes)
                .map(|torrent| torrent.iter_announce().count() as u32)
                .unwrap_or(0)
        })
        .unwrap_or(0);
    let listen_port = session
        .announce_port()
        .or_else(|| session.listen_addr().map(|addr| addr.port()))
        .unwrap_or(0);
    let dht_enabled = session.get_dht().is_some();
    let candidates = video_files(&entries);
    if candidates.is_empty() {
        return Err("种子里没有可播放的视频文件".to_owned());
    }
    let mut video = episode
        .and_then(|episode| read_cached_selection(&config.meta_dir, &infohash, episode))
        .and_then(|index| {
            candidates
                .iter()
                .find(|video| video.index == index)
                .cloned()
        });
    if video.is_none() {
        video = auto_video(&candidates, episode);
    }
    let video = match video {
        Some(video) => video,
        None => {
            notify(Event::Candidates {
                videos: candidates.clone(),
                episode_hint: episode,
            });
            let Some(index) = wait_for_choice(&stop, &choice).await else {
                return Ok(());
            };
            let video = candidates
                .into_iter()
                .find(|video| video.index == index)
                .ok_or_else(|| "所选文件不在种子中".to_owned())?;
            if let Some(episode) = episode {
                write_cached_selection(&config.meta_dir, &infohash, episode, video.index);
            }
            video
        }
    };
    let selection = selection(&entries, &config.subtitle_tags, video.index)?;
    let only_files: HashSet<usize> = std::iter::once(selection.video.index)
        .chain(selection.subtitles.iter().map(|entry| entry.index))
        .collect();
    lease.set_files(only_files.clone()).await?;
    if download_only {
        download.start(&session, &handle).await?;
    }
    if stop.is_stopped() {
        return Ok(());
    }

    let title = video_title(&selection.video.path);
    let file_name = selection
        .video
        .path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| title.clone());
    let video_bytes = selection.video.len;
    let subtitle_count = selection.subtitles.len();
    let selected_bytes = video_bytes
        + selection
            .subtitles
            .iter()
            .map(|entry| entry.len)
            .sum::<u64>();
    let mut server = None;
    if download_only {
        notify(Event::Downloading {
            title,
            file_name,
            video_bytes,
            subtitle_count,
        });
    } else {
        let stream_server = StreamServer::start(
            Arc::clone(&session),
            Arc::clone(&handle),
            Arc::clone(&download),
            selection.video.index,
            video_bytes,
            &selection.video.path,
            Arc::clone(&stop),
        )
        .await?;
        if stop.is_stopped() {
            stream_server.shutdown();
            return Ok(());
        }
        notify(Event::Streaming {
            url: stream_server.url.clone(),
            title,
            file_name,
            video_bytes,
            subtitle_count,
        });
        server = Some(stream_server);
    }

    let (subtitle_tx, mut subtitle_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut subtitles_done = selection.subtitles.is_empty();
    let mut subtitles_started = false;

    let mut interval = tokio::time::interval(PROGRESS_INTERVAL);
    loop {
        if stop.is_stopped() {
            break;
        }
        if !subtitles_started && !subtitles_done && (download_only || download.ready()) {
            subtitles_started = true;
            let handle = Arc::clone(&handle);
            let dir = config.subtitle_dir.clone();
            let token = random_suffix();
            let subtitles = selection.subtitles.clone();
            let tx = subtitle_tx.clone();
            tokio::spawn(async move {
                let result = fetch_subtitles(handle, subtitles, dir, token).await;
                let _ = tx.send(result);
            });
        }
        tokio::select! {
            _ = interval.tick() => {
                if !download_only && download.requested() && !download.started() {
                    if let Err(reason) = download.start(&session, &handle).await {
                        notify(Event::Failed(reason));
                        break;
                    }
                }
                let stats = handle.stats();
                if matches!(stats.state, librqbit::TorrentStatsState::Error) {
                    let reason = stats
                        .error
                        .clone()
                        .unwrap_or_else(|| "未知错误".to_owned());
                    notify(Event::Failed(format!("BT 下载失败：{reason}")));
                    break;
                }
                let speed = stats.live.as_ref()
                    .map(|live| live.download_speed.as_bytes())
                    .unwrap_or(0);
                let upload_speed = stats.live.as_ref()
                    .map(|live| live.upload_speed.as_bytes())
                    .unwrap_or(0);
                let (peers, leechers) = stats.live.as_ref().map_or((0, 0), |live| {
                    let peers = &live.snapshot.peer_stats;
                    (
                        peers.live,
                        peers.live.saturating_sub(peers.live_seeders),
                    )
                });
                let dht_nodes = session
                    .get_dht()
                    .map(|dht| {
                        let dht = dht.stats();
                        (dht.routing_table_size + dht.routing_table_size_v6) as u32
                    })
                    .unwrap_or(0);
                let bytes = selected_progress(&stats.file_progress, &entries, &only_files);
                let finished = bytes >= selected_bytes && subtitles_done;
                notify(Event::Progress {
                    bytes,
                    total_bytes: selected_bytes,
                    bytes_per_second: speed,
                    uploaded_bytes: stats.uploaded_bytes,
                    upload_bytes_per_second: upload_speed,
                    peers,
                    leechers,
                    listen_port,
                    tracker_count,
                    dht_enabled,
                    dht_nodes,
                    finished,
                });
            }
            result = subtitle_rx.recv(), if !subtitles_done => {
                match result {
                    Some(Ok((paths, note))) => {
                        notify(Event::Subtitles { paths, note });
                        subtitles_done = true;
                    }
                    Some(Err(note)) => {
                        notify(Event::Subtitles {
                            paths: Vec::new(),
                            note: Some(note),
                        });
                        subtitles_done = true;
                    }
                    None => subtitles_done = true,
                }
            }
        }
    }

    if let Some(server) = server {
        server.shutdown();
    }
    Ok(())
}

async fn fetch_subtitles(
    handle: Arc<librqbit::ManagedTorrent>,
    subtitles: Vec<Entry>,
    dir: PathBuf,
    token: String,
) -> Result<(Vec<PathBuf>, Option<String>), String> {
    let session_dir = dir.join(token);
    std::fs::create_dir_all(&session_dir).map_err(|err| format!("无法创建字幕缓存目录：{err}"))?;
    let mut paths = Vec::new();
    let mut note = None;
    for entry in subtitles {
        let mut stream = match Arc::clone(&handle).stream(entry.index).await {
            Ok(stream) => stream,
            Err(err) => {
                note = Some(format!(
                    "部分字幕下载失败：{}（{err}）",
                    entry.path.display()
                ));
                continue;
            }
        };
        let mut bytes = Vec::new();
        if let Err(err) = (&mut stream)
            .take(SUBTITLE_DOWNLOAD_LIMIT)
            .read_to_end(&mut bytes)
            .await
        {
            note = Some(format!(
                "部分字幕下载失败：{}（{err}）",
                entry.path.display()
            ));
            continue;
        }
        if bytes.len() as u64 >= SUBTITLE_DOWNLOAD_LIMIT {
            note = Some(format!("字幕过大，已跳过：{}", entry.path.display()));
            continue;
        }
        let path = session_dir.join(format!(
            "{:02}-{}",
            entry.index,
            safe_file_name(&entry.path)
        ));
        match tokio::fs::write(&path, bytes).await {
            Ok(()) => paths.push(path),
            Err(err) => {
                note = Some(format!("字幕 {} 写入失败：{err}", path.display()));
            }
        }
    }
    if paths.is_empty() {
        return Ok((
            Vec::new(),
            Some(note.unwrap_or_else(|| "字幕下载失败".to_owned())),
        ));
    }
    Ok((paths, note))
}

fn random_suffix() -> String {
    let mut bytes = [0u8; 8];
    if getrandom::fill(&mut bytes).is_err() {
        return format!("subs-{}", std::process::id());
    }
    let mut suffix = String::with_capacity(16);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(suffix, "{byte:02x}");
    }
    suffix
}

fn add_options() -> AddTorrentOptions {
    AddTorrentOptions {
        paused: true,
        overwrite: true,
        ..AddTorrentOptions::default()
    }
}

fn meta_key(source: &str) -> String {
    if source.to_ascii_lowercase().starts_with("magnet:") {
        if let Ok(magnet) = Magnet::parse(source) {
            if let Some(id) = magnet.as_id20() {
                return format!("btih-{}", id.as_string());
            }
        }
    }
    format!("src-{:016x}", fnv1a(source.as_bytes()))
}

fn meta_path(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{key}.torrent"))
}

fn read_cached_torrent(dir: &Path, key: &str) -> Option<Vec<u8>> {
    let path = meta_path(dir, key);
    let bytes = fs::read(&path).ok()?;
    let valid =
        !bytes.is_empty() && bytes.len() as u64 <= META_FILE_LIMIT && bytes.first() == Some(&b'd');
    if !valid {
        let _ = fs::remove_file(&path);
        return None;
    }
    Some(bytes)
}

async fn write_cached_torrent(dir: &Path, key: &str, bytes: &[u8]) {
    let path = meta_path(dir, key);
    if path.exists() {
        return;
    }
    if tokio::fs::create_dir_all(dir).await.is_err() {
        return;
    }
    let tmp = dir.join(format!("{key}.torrent.tmp"));
    if tokio::fs::write(&tmp, bytes).await.is_err() {
        let _ = tokio::fs::remove_file(&tmp).await;
        return;
    }
    set_private_file(&tmp);
    if tokio::fs::rename(&tmp, &path).await.is_err() {
        let _ = tokio::fs::remove_file(&tmp).await;
        return;
    }
    prune_meta_cache(dir).await;
}

async fn prune_meta_cache(dir: &Path) {
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else {
        return;
    };
    let mut torrents = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("torrent") {
            continue;
        }
        let modified = entry
            .metadata()
            .await
            .ok()
            .and_then(|metadata| metadata.modified().ok())
            .unwrap_or(UNIX_EPOCH);
        torrents.push((modified, path));
    }
    if torrents.len() <= META_CACHE_LIMIT {
        return;
    }
    torrents.sort_by_key(|(modified, _)| *modified);
    let remove = torrents.len() - META_CACHE_LIMIT;
    for (_, path) in torrents.into_iter().take(remove) {
        let _ = tokio::fs::remove_file(path).await;
    }
}

fn selection_path(dir: &Path, infohash: &str, episode: u32) -> PathBuf {
    dir.join(format!("select-{infohash}-{episode}.txt"))
}

fn read_cached_selection(dir: &Path, infohash: &str, episode: u32) -> Option<usize> {
    fs::read_to_string(selection_path(dir, infohash, episode))
        .ok()?
        .trim()
        .parse()
        .ok()
}

fn write_cached_selection(dir: &Path, infohash: &str, episode: u32, index: usize) {
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    let path = selection_path(dir, infohash, episode);
    if fs::write(&path, index.to_string()).is_ok() {
        set_private_file(&path);
    }
}

#[cfg(unix)]
fn set_private_file(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn set_private_file(_path: &Path) {}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

async fn wait_stopped(stop: &StopToken) {
    while !stop.is_stopped() {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

async fn wait_for_choice(stop: &StopToken, choice: &Choice) -> Option<usize> {
    loop {
        if stop.is_stopped() {
            return None;
        }
        let selected = *choice
            .selected
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if selected.is_some() {
            return selected;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mocchi-bt-{tag}-{}", random_suffix()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn config() -> Config {
        let dir = std::env::temp_dir().join("mocchi-bt-session-test");
        Config {
            download_dir: dir.join("bt"),
            meta_dir: dir.join("meta"),
            subtitle_dir: dir.join("subs"),
            subtitle_tags: vec!["chs".to_owned()],
        }
    }

    fn background_session() -> Session {
        Session {
            stop: Arc::new(StopToken::default()),
            choice: Arc::new(Choice::default()),
            download: Arc::new(DownloadState::default()),
        }
    }

    #[test]
    fn background_tasks_share_runtime_and_stop_independently() {
        let runtime = background_runtime().expect("background runtime");
        let first = background_session();
        let second = background_session();
        set_shared_limits(Some(128 * 1024), Some(32 * 1024));
        assert_eq!(
            shared_limits(),
            SharedLimits {
                download_bps: 128 * 1024,
                upload_bps: 32 * 1024,
            }
        );

        let first_stop = Arc::clone(&first.stop);
        let second_stop = Arc::clone(&second.stop);
        let (tx, rx) = std::sync::mpsc::channel();
        for (name, session) in [("first", first), ("second", second)] {
            let tx = tx.clone();
            runtime.spawn(async move {
                wait_stopped(&session.stop).await;
                let worker = std::thread::current()
                    .name()
                    .map(str::to_owned)
                    .unwrap_or_default();
                let _ = tx.send((name, worker));
            });
        }

        first_stop.stop();
        assert_eq!(expect_stop(&rx).expect("first task stops"), "first");
        assert!(!second_stop.is_stopped());
        assert!(
            rx.recv_timeout(Duration::from_millis(200)).is_err(),
            "stopping one task must not stop the other"
        );
        second_stop.stop();
        assert_eq!(expect_stop(&rx).expect("second task stops"), "second");
    }

    fn expect_stop(
        rx: &std::sync::mpsc::Receiver<(&'static str, String)>,
    ) -> Result<&'static str, std::sync::mpsc::RecvTimeoutError> {
        let (name, worker) = rx.recv_timeout(Duration::from_secs(1))?;
        assert_eq!(worker, "mocchi-bt-bg");
        Ok(name)
    }

    #[test]
    fn rejects_non_magnet_input_without_spawning() {
        let err = Session::start("ftp://example.com/video.mkv", config(), None, |_| {})
            .err()
            .unwrap();
        assert!(err.contains("磁力") && err.contains("种子"));
    }

    #[test]
    fn rejects_magnet_without_btih() {
        let err = Session::start("magnet:?dn=missing-hash", config(), None, |_| {})
            .err()
            .unwrap();
        assert!(err.contains("btih"));
    }

    #[test]
    fn meta_key_prefers_the_btih_even_when_the_magnet_changes() {
        let lower = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=a";
        let upper = "magnet:?xt=urn:btih:0123456789ABCDEF0123456789ABCDEF01234567&dn=b";
        let expected = "btih-0123456789abcdef0123456789abcdef01234567";
        assert_eq!(meta_key(lower), expected);
        assert_eq!(meta_key(upper), expected);
        assert!(meta_key("https://example.com/a.torrent").starts_with("src-"));
    }

    #[test]
    fn torrent_key_hint_uses_a_magnets_infohash() {
        let source = "magnet:?xt=urn:btih:0123456789ABCDEF0123456789ABCDEF01234567&dn=a";
        assert_eq!(
            torrent_key_hint(source, None),
            Some("0123456789abcdef0123456789abcdef01234567".to_owned())
        );
    }

    #[test]
    fn torrent_key_hint_ignores_invalid_url_metadata() {
        assert_eq!(
            torrent_key_hint("https://example.com/a.torrent", Some(b"not-bencode")),
            None
        );
    }

    #[test]
    fn shared_torrent_unions_file_selections_per_lease() {
        let mut leases = HashMap::new();
        leases.insert(1, HashSet::from([0usize, 1]));
        leases.insert(2, HashSet::from([2usize, 3]));
        assert_eq!(lease_union(&leases), HashSet::from([0, 1, 2, 3]));

        leases.remove(&1);
        assert_eq!(lease_union(&leases), HashSet::from([2, 3]));
        assert!(lease_union(&HashMap::new()).is_empty());
    }

    #[test]
    fn selected_progress_uses_only_the_lease_files() {
        let entries = vec![
            Entry {
                index: 0,
                path: PathBuf::from("a.mkv"),
                len: 100,
            },
            Entry {
                index: 1,
                path: PathBuf::from("b.mkv"),
                len: 50,
            },
            Entry {
                index: 2,
                path: PathBuf::from("c.mkv"),
                len: 70,
            },
        ];
        let files = HashSet::from([0usize, 2]);
        assert_eq!(selected_progress(&[100, 50, 30], &entries, &files), 130);
        assert_eq!(selected_progress(&[120, 50, 90], &entries, &files), 170);
        assert_eq!(selected_progress(&[], &entries, &files), 0);
        assert_eq!(
            selected_progress(&[100, 50, 70], &entries, &HashSet::new()),
            0
        );
    }

    #[test]
    fn cached_torrent_is_discarded_when_it_is_not_a_bencode_dict() {
        let dir = temp_dir("meta-read");
        let key = meta_key("https://example.com/a.torrent");
        std::fs::write(meta_path(&dir, &key), b"not-bencode").expect("write");
        assert!(read_cached_torrent(&dir, &key).is_none());
        assert!(!meta_path(&dir, &key).exists());
    }

    #[test]
    fn selection_cache_is_scoped_to_the_episode() {
        let dir = temp_dir("selection");
        write_cached_selection(&dir, "abc", 3, 7);
        assert_eq!(read_cached_selection(&dir, "abc", 3), Some(7));
        assert_eq!(read_cached_selection(&dir, "abc", 4), None);
    }

    #[tokio::test]
    async fn torrent_metadata_roundtrips_through_the_cache() {
        let dir = temp_dir("meta-write");
        let key = "btih-test";
        write_cached_torrent(&dir, key, b"d1:xi1ee").await;
        assert_eq!(
            read_cached_torrent(&dir, key).as_deref(),
            Some(&b"d1:xi1ee"[..])
        );
    }

    #[test]
    fn local_cache_distinguishes_missing_partial_and_complete() {
        use librqbit::spawn_utils::BlockingSpawner;
        use librqbit::{create_torrent, CreateTorrentOptions};

        let root = temp_dir("local-cache");
        let source_dir = root.join("source");
        std::fs::create_dir_all(&source_dir).unwrap();
        std::fs::write(source_dir.join("episode 01.mkv"), vec![0x5au8; 64 * 1024]).unwrap();
        let torrent = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                create_torrent(
                    &source_dir,
                    CreateTorrentOptions {
                        name: None,
                        trackers: Vec::new(),
                        piece_length: Some(16 * 1024),
                    },
                    &BlockingSpawner::new(1),
                )
                .await
            })
            .unwrap();
        let source = "https://invalid.example/episode.torrent";
        let config = Config {
            download_dir: root.join("bt"),
            meta_dir: root.join("meta"),
            subtitle_dir: root.join("subs"),
            subtitle_tags: Vec::new(),
        };
        std::fs::create_dir_all(&config.meta_dir).unwrap();
        std::fs::write(
            meta_path(&config.meta_dir, &meta_key(source)),
            torrent.as_bytes().unwrap(),
        )
        .unwrap();

        assert_eq!(local_cache(&config, source, Some(1)), CacheState::Missing);

        let torrent_bytes = torrent.as_bytes().unwrap();
        let parsed = librqbit::torrent_from_bytes(&torrent_bytes).unwrap();
        let info = parsed.info.data.validate().unwrap();
        let name = info.name().unwrap().to_string();
        let relative = info
            .iter_file_details()
            .next()
            .unwrap()
            .filename
            .to_pathbuf();
        let video = config.download_dir.join(name).join(relative);
        std::fs::create_dir_all(video.parent().unwrap()).unwrap();

        {
            use std::io::{Seek, SeekFrom, Write};

            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(&video)
                .unwrap();
            file.set_len(64 * 1024).unwrap();
            file.seek(SeekFrom::Start(0)).unwrap();
            file.write_all(&vec![0x5au8; 1024]).unwrap();
        }
        assert_eq!(local_cache(&config, source, Some(1)), CacheState::Partial);
        let ranges = cached_ranges(&config, source, Some(1));
        assert_eq!(ranges.len(), 1);
        assert!(ranges[0].0.abs() < 1e-9);
        assert!(ranges[0].1 > 0.0 && ranges[0].1 < 1.0);

        std::fs::write(&video, vec![0x5au8; 64 * 1024]).unwrap();
        assert_eq!(local_cache(&config, source, Some(1)), CacheState::Complete);
        assert_eq!(cached_ranges(&config, source, Some(1)), vec![(0.0, 1.0)]);
    }

    #[test]
    fn cache_index_maps_each_source_to_its_own_file() {
        use librqbit::spawn_utils::BlockingSpawner;
        use librqbit::{create_torrent, CreateTorrentOptions};

        let root = temp_dir("cache-index");
        let config = Config {
            download_dir: root.join("bt"),
            meta_dir: root.join("meta"),
            subtitle_dir: root.join("subs"),
            subtitle_tags: Vec::new(),
        };
        std::fs::create_dir_all(&config.meta_dir).unwrap();

        let mut expected = Vec::new();
        for (dir_name, file_name) in [("show-a", "Show A - 01.mkv"), ("show-b", "Show B - 01.mkv")]
        {
            let source_dir = root.join(dir_name);
            std::fs::create_dir_all(&source_dir).unwrap();
            std::fs::write(source_dir.join(file_name), vec![0x5au8; 64 * 1024]).unwrap();
            let torrent = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    create_torrent(
                        &source_dir,
                        CreateTorrentOptions {
                            name: None,
                            trackers: Vec::new(),
                            piece_length: Some(16 * 1024),
                        },
                        &BlockingSpawner::new(1),
                    )
                    .await
                })
                .unwrap();
            let source = format!("https://invalid.example/{dir_name}.torrent");
            std::fs::write(
                meta_path(&config.meta_dir, &meta_key(&source)),
                torrent.as_bytes().unwrap(),
            )
            .unwrap();

            let cached = config.download_dir.join(dir_name).join(file_name);
            std::fs::create_dir_all(cached.parent().unwrap()).unwrap();
            std::fs::write(&cached, vec![0x5au8; 64 * 1024]).unwrap();
            expected.push((source, cached));
        }

        let index = CacheIndex::load(&config);
        for (source, cached) in &expected {
            assert_eq!(
                index.cached_file(&config, source, Some(1)).as_ref(),
                Some(cached)
            );
            assert_eq!(
                index.local_cache(&config, source, Some(1)),
                CacheState::Complete
            );
        }
        assert_ne!(expected[0].1, expected[1].1);

        let resources = index.resources(&config);
        assert_eq!(resources.len(), 2);
        assert!(resources
            .iter()
            .all(|resource| resource.complete && resource.episode == Some(1)));
        assert_eq!(
            resources
                .iter()
                .map(|resource| resource.file_path.as_path())
                .collect::<HashSet<_>>(),
            expected
                .iter()
                .map(|(_, path)| path.as_path())
                .collect::<HashSet<_>>()
        );
    }

    #[test]
    fn cached_metadata_starts_playback_without_fetching_the_source() {
        use librqbit::spawn_utils::BlockingSpawner;
        use librqbit::{create_torrent, CreateTorrentOptions};

        let root = temp_dir("cached-session");
        let source_dir = root.join("source");
        std::fs::create_dir_all(&source_dir).unwrap();
        std::fs::write(source_dir.join("episode 01.mkv"), vec![0x5au8; 64 * 1024]).unwrap();

        let torrent = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                create_torrent(
                    &source_dir,
                    CreateTorrentOptions {
                        name: None,
                        trackers: Vec::new(),
                        piece_length: Some(16 * 1024),
                    },
                    &BlockingSpawner::new(1),
                )
                .await
            })
            .unwrap();
        let source = "https://invalid.example/episode.torrent";
        let config = Config {
            download_dir: root.join("bt"),
            meta_dir: root.join("meta"),
            subtitle_dir: root.join("subs"),
            subtitle_tags: Vec::new(),
        };
        std::fs::create_dir_all(&config.meta_dir).unwrap();
        std::fs::write(
            meta_path(&config.meta_dir, &meta_key(source)),
            torrent.as_bytes().unwrap(),
        )
        .unwrap();

        let (tx, rx) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        let stop = Arc::new(StopToken::default());
        let thread_stop = Arc::clone(&stop);
        background_runtime()
            .expect("background runtime")
            .spawn(run_task(
                source.to_owned(),
                config,
                None,
                thread_stop,
                Arc::new(Choice::default()),
                Arc::new(move |event| {
                    let _ = tx.lock().unwrap().send(event);
                }),
                false,
                Arc::new(DownloadState::default()),
            ));

        let mut resolving = false;
        let mut streaming = false;
        while !streaming {
            match rx.recv_timeout(Duration::from_secs(10)).expect("bt event") {
                Event::Resolving => resolving = true,
                Event::Streaming { .. } => streaming = true,
                Event::Failed(reason) => panic!("unexpected failure: {reason}"),
                _ => {}
            }
        }
        assert!(!resolving, "cached metadata must not emit Resolving");
        stop.stop();
        loop {
            match rx.recv_timeout(Duration::from_secs(10)).expect("bt event") {
                Event::Stopped => break,
                Event::Failed(reason) => panic!("unexpected failure: {reason}"),
                _ => {}
            }
        }
    }

    #[tokio::test]
    async fn a_choice_is_observed_and_stop_ends_the_wait() {
        let stop = StopToken::default();
        let choice = Choice::default();
        *choice
            .selected
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(4);
        assert_eq!(wait_for_choice(&stop, &choice).await, Some(4));

        stop.stop();
        assert_eq!(wait_for_choice(&stop, &choice).await, None);
    }
}
