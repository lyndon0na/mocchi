//! 后台下载任务：BT 会话脱离播放器生命周期，界面只负责显示与操作。
//!
//! 任务元数据写到 state 目录；进程退出时下载会停，下次启动显示为「已中断」，
//! 可以在下载页继续。已下载的文件仍由 `mocchi-bt` 的缓存目录管理。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use cxx_qt::CxxQtType;
use cxx_qt_lib::QString;
use mocchi_bt::{
    cache_key, cached_file, local_cache, set_shared_limits, CacheIndex, CachedResource,
    Config as BtConfig, Event as BtEvent, Session as BtSession,
};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::history::HistoryItem;
use crate::media::{fnv1a, MediaRef};
#[cfg(test)]
use crate::player_prefs::{kbps_to_bps, PlayerPrefsStore};
use crate::store;

const STORE_VERSION: u32 = 1;
const SAVE_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DownloadStatus {
    Preparing,
    Downloading,
    Paused,
    Verifying,
    Seeding,
    Complete,
    Failed,
    Cancelled,
    Interrupted,
}

impl DownloadStatus {
    fn active(self) -> bool {
        matches!(self, Self::Preparing | Self::Downloading)
    }

    fn seeding(self) -> bool {
        matches!(self, Self::Seeding)
    }

    fn verifying(self) -> bool {
        matches!(self, Self::Verifying)
    }

    fn paused(self) -> bool {
        matches!(self, Self::Paused)
    }

    fn running(self) -> bool {
        self.active() || self.seeding() || self.verifying()
    }

    fn resumable(self) -> bool {
        matches!(
            self,
            Self::Complete | Self::Paused | Self::Cancelled | Self::Interrupted | Self::Failed
        )
    }

    fn rank(self) -> u8 {
        match self {
            Self::Preparing | Self::Downloading | Self::Verifying | Self::Seeding => 0,
            Self::Paused | Self::Interrupted => 1,
            Self::Failed => 2,
            Self::Complete => 3,
            Self::Cancelled => 4,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TaskRecord {
    id: String,
    #[serde(flatten)]
    media: MediaRef,
    file_name: String,
    bytes: u64,
    total_bytes: u64,
    bytes_per_second: u64,
    #[serde(default)]
    uploaded_bytes: u64,
    #[serde(default)]
    upload_bytes_per_second: u64,
    #[serde(default)]
    peers: u32,
    #[serde(default)]
    leechers: u32,
    #[serde(default)]
    listen_port: u16,
    #[serde(default)]
    tracker_count: u32,
    #[serde(default)]
    dht_enabled: bool,
    #[serde(default)]
    dht_nodes: u32,
    /// 上次退出时仍在做种；下次启动自动恢复上传。
    #[serde(default)]
    seed_on_restart: bool,
    /// 暂停前在做种 / 校验；继续时恢复做种而不是下载。
    #[serde(default)]
    paused_seed: bool,
    status: DownloadStatus,
    error: String,
    note: String,
    created_at: u64,
    updated_at: u64,
}

impl TaskRecord {
    /// 在种子 / 磁力里选文件时使用的集号。
    ///
    /// 续作的 Bangumi 集号可能是跨季连续的，而资源文件按本季重新编号；
    /// 有 `source_episode` 时必须以它为准，否则续传会选错文件。
    fn playback_episode(&self) -> Option<u32> {
        self.media.source_number()
    }

    fn cache_item_key(&self) -> String {
        resource_key(&cache_key(&self.media.source), self.playback_episode())
    }
}

/// 从播放器转交到下载管理器的一次任务。
#[derive(Debug, Clone)]
pub struct DownloadDraft {
    pub media: MediaRef,
    pub file_name: String,
}

/// 播放器当前 BT 会话的上传状态；后台 BT 任务由下载管理器自行统计。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ForegroundTransfers {
    pub bt_upload: bool,
    pub bt_upload_bytes_per_second: u64,
}

struct Task {
    record: TaskRecord,
    session: Option<BtSession>,
    events: Arc<Mutex<Vec<BtEvent>>>,
    /// 当前会话开始前已经累计的上传量，避免重启后上传总量归零。
    upload_base: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoreFile {
    version: u32,
    tasks: Vec<TaskRecord>,
}

#[derive(Clone)]
struct CacheOwner {
    source: String,
    title: String,
    subject_title: String,
    subject_id: i32,
    cover: String,
}

impl CacheOwner {
    fn from_media(media: &MediaRef) -> Self {
        Self {
            source: media.source.clone(),
            title: media.title.clone(),
            subject_title: media.subject_title.clone(),
            subject_id: media.subject_id,
            cover: media.cover.clone(),
        }
    }

    /// 优先采用带番剧条目的元数据，避免一条早期无归属任务压住历史里的正确信息。
    fn score(&self) -> (bool, bool, bool, bool) {
        (
            self.subject_id > 0,
            !self.subject_title.is_empty(),
            !self.cover.is_empty(),
            !self.title.is_empty(),
        )
    }
}

#[derive(Serialize)]
struct CacheItemView {
    id: String,
    source: String,
    title: String,
    subject_id: i32,
    subject_title: String,
    episode: f64,
    episode_label: String,
    cover: String,
    file_name: String,
    file_path: String,
    bytes: u64,
    total_bytes: u64,
    progress: f64,
    complete: bool,
    verifying: bool,
    seeding: bool,
    paused: bool,
    uploaded_bytes: u64,
    upload_bytes_per_second: u64,
    peers: u32,
    leechers: u32,
    listen_port: u16,
    tracker_count: u32,
    dht_enabled: bool,
    dht_nodes: u32,
    task_id: String,
}

#[derive(Serialize)]
struct CacheGroupView {
    key: String,
    title: String,
    subject_id: i32,
    cover: String,
    total_bytes: u64,
    items: Vec<CacheItemView>,
}

/// 下载任务列表的 JSON 缓存；只有可见字段真正变化时才重新序列化。
struct TaskJsonCache {
    text: String,
    dirty: bool,
    /// 任一对界面可见的下载/缓存状态变化时递增，供 QML 桥接跳过空闲同步。
    revision: u64,
    #[cfg(test)]
    rebuilds: usize,
}

impl Default for TaskJsonCache {
    fn default() -> Self {
        Self {
            text: String::new(),
            dirty: true,
            revision: 0,
            #[cfg(test)]
            rebuilds: 0,
        }
    }
}

impl TaskJsonCache {
    fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
}

/// 后台缓存扫描结果：资源快照和启动时需要核对的各任务完整度。
struct LibraryScanResult {
    resources: Vec<CachedResource>,
    task_complete: HashMap<String, bool>,
}

/// 正在进行的缓存扫描。结果通过通道回传，由 GUI 线程在 tick 中应用。
struct LibraryScan {
    rx: Receiver<LibraryScanResult>,
    reconcile_tasks: bool,
}

pub struct Downloads {
    path: PathBuf,
    tasks: Vec<Task>,
    /// 由 `PlayerRust` 推送的当前历史快照，避免缓存库再开一份 `HistoryStore`。
    history: Vec<HistoryItem>,
    foreground: ForegroundTransfers,
    /// 所有 BT 下载共享的下载总量；`None` 表示不限速。
    download_limit_bps: Option<u32>,
    /// 所有 BT 上传共享的上传总量；`None` 表示不限速。
    upload_limit_bps: Option<u32>,
    json: TaskJsonCache,
    /// 最近一次磁盘扫描得到的缓存快照；做种统计变化只重建展示，不重扫磁盘。
    resources: Vec<CachedResource>,
    library_json: String,
    cache_keys: HashSet<String>,
    /// 缓存快照需要重新扫描磁盘后才能用于展示。
    library_dirty: bool,
    /// 只需用现有快照重建分组和 JSON，不需要碰磁盘。
    library_view_dirty: bool,
    /// 正在后台运行的缓存扫描；同一时间最多一个。
    library_scan: Option<LibraryScan>,
    /// 最近一次因做种上传统计重建缓存库的时间，与持久化保存解耦。
    seed_refreshed_at: Instant,
    /// 做种连接/上传统计有变化，等待下一次允许的缓存库刷新。
    seed_stats_dirty: bool,
    dirty: bool,
    saved_at: Instant,
}

static SERVICE: OnceLock<Mutex<Downloads>> = OnceLock::new();

pub fn service() -> &'static Mutex<Downloads> {
    SERVICE.get_or_init(|| Mutex::new(Downloads::load()))
}

fn read_tasks(path: &Path) -> Vec<Task> {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<StoreFile>(&bytes).ok())
        .filter(|file| file.version == STORE_VERSION)
        .map(|file| {
            file.tasks
                .into_iter()
                .map(|record| Task {
                    record,
                    session: None,
                    events: Arc::new(Mutex::new(Vec::new())),
                    upload_base: 0,
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

#[cfg(test)]
fn complete_map(config: &BtConfig, cache: &CacheIndex, tasks: &[Task]) -> HashMap<String, bool> {
    tasks
        .iter()
        .filter(|task| !task.record.status.paused())
        .map(|task| {
            (
                task.record.id.clone(),
                cache
                    .local_cache(
                        config,
                        &task.record.media.source,
                        task.record.playback_episode(),
                    )
                    .is_complete(),
            )
        })
        .collect()
}

fn reconcile_restored_tasks(tasks: &mut [Task], complete: &HashMap<String, bool>) -> bool {
    let mut changed = false;
    for task in tasks {
        let before = json_stamp(&task.record);
        if task.record.status.paused() {
            task.record.bytes_per_second = 0;
            task.record.upload_bytes_per_second = 0;
        } else {
            task.record.paused_seed = false;
            let is_complete = complete.get(&task.record.id).copied().unwrap_or(false);
            let wants_seed = task.record.seed_on_restart
                || task.record.status.seeding()
                || task.record.status.verifying();
            if wants_seed {
                task.record.bytes_per_second = 0;
                task.record.upload_bytes_per_second = 0;
                task.record.error.clear();
                if is_complete {
                    task.record.status = DownloadStatus::Verifying;
                    task.record.seed_on_restart = true;
                    task.record.note = String::from("正在校验本地缓存，校验后继续做种");
                } else {
                    task.record.status = DownloadStatus::Complete;
                    task.record.seed_on_restart = false;
                    task.record.note = String::from("本地缓存不完整，未恢复做种");
                }
            } else if task.record.status.active() {
                task.record.bytes_per_second = 0;
                task.record.upload_bytes_per_second = 0;
                if is_complete {
                    task.record.status = DownloadStatus::Complete;
                    task.record.error.clear();
                    task.record.note = String::from("本地缓存完整");
                } else {
                    task.record.status = DownloadStatus::Interrupted;
                    task.record.error = String::from("上次退出时下载未完成");
                }
            }
        }
        if before != json_stamp(&task.record) {
            changed = true;
        }
    }
    changed
}

impl Downloads {
    fn load() -> Self {
        // 生产路径不在 GUI 线程解析全部 `.torrent` / 扫描缓存文件；任务列表
        // 直接读持久化 JSON，资源和任务完整度放到后台线程，扫描完成后在 tick
        // 中应用。`PlayerRust` 初始化后会立即补上下载 / 上传限速和 peer 黑名单。
        let path = default_path();
        let tasks = read_tasks(&path);
        let mut downloads = Self {
            path,
            tasks,
            history: Vec::new(),
            foreground: ForegroundTransfers::default(),
            download_limit_bps: None,
            upload_limit_bps: None,
            json: TaskJsonCache::default(),
            resources: Vec::new(),
            library_json: String::from("[]"),
            cache_keys: HashSet::new(),
            library_dirty: true,
            library_view_dirty: true,
            library_scan: None,
            seed_refreshed_at: Instant::now(),
            seed_stats_dirty: false,
            dirty: false,
            saved_at: Instant::now(),
        };
        downloads.start_library_scan(true);
        downloads
    }

    #[cfg(test)]
    fn load_from(path: PathBuf, config: &BtConfig) -> Self {
        let prefs = PlayerPrefsStore::new().prefs().clone();
        mocchi_bt::set_peer_blacklist(&prefs.bt_peer_blacklist);
        let mut tasks = read_tasks(&path);

        let cache = CacheIndex::load(config);
        let complete = complete_map(config, &cache, &tasks);
        reconcile_restored_tasks(&mut tasks, &complete);

        let mut downloads = Self {
            path,
            tasks,
            history: Vec::new(),
            foreground: ForegroundTransfers::default(),
            download_limit_bps: kbps_to_bps(prefs.download_limit_kbps),
            upload_limit_bps: kbps_to_bps(prefs.upload_limit_kbps),
            json: TaskJsonCache::default(),
            resources: cache.resources(config),
            library_json: String::from("[]"),
            cache_keys: HashSet::new(),
            library_dirty: false,
            library_view_dirty: true,
            library_scan: None,
            seed_refreshed_at: Instant::now(),
            seed_stats_dirty: false,
            dirty: false,
            saved_at: Instant::now(),
        };
        downloads.resume_seeding_sessions();
        downloads
    }

    /// 启动后台缓存扫描；已有扫描进行时直接复用，新的脏标记会在本轮结果
    /// 应用后再补一次扫描。
    fn start_library_scan(&mut self, reconcile_tasks: bool) {
        if self.library_scan.is_some() {
            return;
        }
        self.library_dirty = false;
        let config = BtConfig::from_env();
        let checks = if reconcile_tasks {
            self.tasks
                .iter()
                .filter(|task| !task.record.status.paused())
                .map(|task| {
                    (
                        task.record.id.clone(),
                        task.record.media.source.clone(),
                        task.record.playback_episode(),
                    )
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("mocchi-cache-scan".to_owned())
            .spawn(move || {
                let cache = CacheIndex::load(&config);
                let resources = cache.resources(&config);
                let task_complete = checks
                    .into_iter()
                    .map(|(id, source, episode)| {
                        (
                            id,
                            cache.local_cache(&config, &source, episode).is_complete(),
                        )
                    })
                    .collect();
                let _ = tx.send(LibraryScanResult {
                    resources,
                    task_complete,
                });
            });
        match spawned {
            Ok(_) => {
                self.library_scan = Some(LibraryScan {
                    rx,
                    reconcile_tasks,
                });
            }
            Err(error) => {
                eprintln!("[mocchi] 无法启动缓存扫描线程：{error}");
            }
        }
    }

    /// 非阻塞地取回已完成的缓存扫描结果；有结果时返回 true。
    fn poll_library_scan(&mut self) -> bool {
        let Some(scan) = self.library_scan.as_ref() else {
            return false;
        };
        let result = match scan.rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {
                eprintln!("[mocchi] 缓存扫描线程意外退出");
                self.library_scan = None;
                self.library_dirty = false;
                return false;
            }
        };
        let scan = self.library_scan.take();
        let reconcile_tasks = scan.is_some_and(|scan| scan.reconcile_tasks);
        self.apply_library_scan(result, reconcile_tasks);
        true
    }

    fn apply_library_scan(&mut self, result: LibraryScanResult, reconcile_tasks: bool) {
        // 扫描期间如果有新的缓存变更，先应用当前结果，再补一次扫描。
        let pending_rescan = self.library_dirty;
        self.library_dirty = false;
        if reconcile_tasks {
            if reconcile_restored_tasks(&mut self.tasks, &result.task_complete) {
                self.json.dirty = true;
            }
            self.resume_seeding_sessions();
        }
        self.resources = result.resources;
        self.library_dirty = false;
        self.rebuild_library_view();
        self.seed_stats_dirty = false;
        self.seed_refreshed_at = Instant::now();
        self.json.bump_revision();
        if pending_rescan {
            self.library_dirty = true;
            self.start_library_scan(false);
        }
    }

    /// 为上次仍在做种的任务重新建立会话，校验本地分片后继续上传。
    fn resume_seeding_sessions(&mut self) {
        let mut changed = false;
        for index in 0..self.tasks.len() {
            let task = &self.tasks[index];
            if !(task.record.status.seeding() || task.record.status.verifying())
                || task.session.is_some()
            {
                continue;
            }
            if task.record.media.source.trim().is_empty() {
                let task = &mut self.tasks[index];
                task.record.status = DownloadStatus::Complete;
                task.record.seed_on_restart = false;
                task.record.error.clear();
                task.record.note = String::from("下载来源为空，无法恢复做种");
                changed = true;
                continue;
            }
            self.tasks[index].record.status = DownloadStatus::Verifying;
            let session_config = Self::bt_config();
            self.launch_seed_session(index, &session_config, "正在校验本地缓存（重启后恢复做种）");
            changed = true;
        }
        if changed {
            self.save_now();
            self.library_dirty = true;
        }
    }

    fn launch_seed_session(&mut self, index: usize, config: &BtConfig, note: &str) {
        let task = &mut self.tasks[index];
        if task.session.is_some() {
            return;
        }
        let source = task.record.media.source.clone();
        let episode = task.record.playback_episode();
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        match BtSession::start_download(&source, config.clone(), episode, move |event| {
            push_event(&sink, event)
        }) {
            Ok(session) => {
                task.session = Some(session);
                task.events = events;
                task.upload_base = task.record.uploaded_bytes;
                task.record.status = DownloadStatus::Verifying;
                task.record.seed_on_restart = true;
                task.record.paused_seed = false;
                task.record.bytes_per_second = 0;
                task.record.upload_bytes_per_second = 0;
                task.record.error.clear();
                task.record.note = note.to_owned();
                task.record.updated_at = store::now_secs();
            }
            Err(reason) => {
                task.record.status = DownloadStatus::Complete;
                task.record.seed_on_restart = false;
                task.record.paused_seed = false;
                task.record.bytes_per_second = 0;
                task.record.upload_bytes_per_second = 0;
                task.record.error = reason.clone();
                task.record.note = format!("做种启动失败：{reason}");
            }
        }
    }

    /// 接收播放器当前的内存历史；只有影响缓存归组的字段变化时才标脏，
    /// 避免播放进度更新触发全量缓存扫描。归组变化只重建展示，磁盘快照仍有效。
    pub fn set_history(&mut self, items: &[HistoryItem]) {
        if !same_library_owners(&self.history, items) {
            self.library_view_dirty = true;
            self.json.bump_revision();
            self.history = items.to_vec();
        }
    }

    pub fn set_download_limit_bps(&mut self, limit: Option<u32>) {
        self.download_limit_bps = limit;
        set_shared_limits(self.download_limit_bps, self.upload_limit_bps);
    }

    pub fn set_upload_limit_bps(&mut self, limit: Option<u32>) {
        self.upload_limit_bps = limit;
        set_shared_limits(self.download_limit_bps, self.upload_limit_bps);
    }

    /// 更新播放器前台 BT 会话的上传统计。
    pub fn set_foreground_transfers(&mut self, foreground: ForegroundTransfers) {
        if self.foreground == foreground {
            return;
        }
        self.foreground = foreground;
        self.json.bump_revision();
    }

    fn bt_config() -> BtConfig {
        BtConfig::from_env()
    }

    /// 接手一个已经启动的播放会话；事件队列会一起转过来。
    pub fn transfer(
        &mut self,
        session: BtSession,
        events: Arc<Mutex<Vec<BtEvent>>>,
        draft: DownloadDraft,
    ) -> String {
        session.start_downloading();
        let id = task_id(&draft.media.source, draft.media.episode);
        let now = store::now_secs();
        if let Some(task) = self.tasks.iter_mut().find(|task| task.record.id == id) {
            if let Some(previous) = task.session.take() {
                previous.stop();
            }
            task.upload_base = task.record.uploaded_bytes;
            task.session = Some(session);
            task.events = events;
            task.record.media = draft.media;
            if !draft.file_name.is_empty() {
                task.record.file_name = draft.file_name;
            }
            task.record.status = if task.record.file_name.is_empty() {
                DownloadStatus::Preparing
            } else {
                DownloadStatus::Downloading
            };
            task.record.seed_on_restart = false;
            task.record.paused_seed = false;
            task.record.error.clear();
            task.record.note.clear();
            task.record.updated_at = now;
        } else {
            let status = if draft.file_name.is_empty() {
                DownloadStatus::Preparing
            } else {
                DownloadStatus::Downloading
            };
            self.tasks.push(Task {
                record: TaskRecord {
                    id: id.clone(),
                    media: draft.media,
                    file_name: draft.file_name,
                    bytes: 0,
                    total_bytes: 0,
                    bytes_per_second: 0,
                    uploaded_bytes: 0,
                    upload_bytes_per_second: 0,
                    peers: 0,
                    leechers: 0,
                    listen_port: 0,
                    tracker_count: 0,
                    dht_enabled: true,
                    dht_nodes: 0,
                    seed_on_restart: false,
                    paused_seed: false,
                    status,
                    error: String::new(),
                    note: String::new(),
                    created_at: now,
                    updated_at: now,
                },
                session: Some(session),
                events,
                upload_base: 0,
            });
        }
        self.json.dirty = true;
        self.library_dirty = true;
        self.library_view_dirty = true;
        self.json.bump_revision();
        self.save_now();
        id
    }

    /// 排空任务事件；返回界面是否需要重画。
    pub fn tick(&mut self) -> bool {
        // 做种进度按 250ms 推送；缓存库重建要扫磁盘，限制到约每秒一次。
        let refresh_seed_stats = self.seed_refreshed_at.elapsed() >= SAVE_INTERVAL;
        self.poll_library_scan();
        let mut changed = false;
        let mut completed = false;
        let mut seed_stats_changed = false;
        let mut json_dirty = false;
        for task in &mut self.tasks {
            let events = {
                let mut queue = task
                    .events
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                std::mem::take(&mut *queue)
            };
            if task.record.status.paused() {
                continue;
            }
            for event in events {
                let before = json_stamp(&task.record);
                match event {
                    BtEvent::Resolving => {
                        if task.record.status.active() {
                            task.record.status = DownloadStatus::Preparing;
                            task.record.note = String::from("正在获取种子信息");
                            changed = true;
                        }
                    }
                    BtEvent::Candidates { videos, .. } => {
                        let wanted = task.record.file_name.as_str();
                        let selected = videos
                            .iter()
                            .find(|video| {
                                !wanted.is_empty()
                                    && video
                                        .path
                                        .file_name()
                                        .is_some_and(|name| name.to_string_lossy() == wanted)
                            })
                            .map(|video| video.index);
                        let chosen = selected.is_some_and(|index| {
                            task.session
                                .as_ref()
                                .is_some_and(|session| session.choose_file(index).is_ok())
                        });
                        if chosen {
                            if task.record.status.seeding() {
                                task.record.note = String::from("做种中（只上传本地已有分片）");
                            } else if task.record.status.verifying() {
                                task.record.note = String::from("正在校验本地缓存");
                            } else {
                                task.record.status = DownloadStatus::Downloading;
                                task.record.error.clear();
                                task.record.note = String::from("正在准备下载");
                            }
                        } else {
                            if let Some(session) = task.session.take() {
                                session.stop();
                            }
                            task.record.bytes_per_second = 0;
                            task.record.upload_bytes_per_second = 0;
                            if task.record.status.seeding() || task.record.status.verifying() {
                                task.record.status = DownloadStatus::Complete;
                                task.record.seed_on_restart = false;
                                task.record.error.clear();
                                task.record.note =
                                    String::from("无法恢复做种：找不到要上传的视频文件");
                                completed = true;
                            } else {
                                task.record.status = DownloadStatus::Failed;
                                task.record.error =
                                    String::from("种子里有多个视频，无法自动确定要下载哪一集");
                            }
                        }
                        task.record.updated_at = store::now_secs();
                        changed = true;
                    }
                    BtEvent::Streaming {
                        title,
                        file_name,
                        video_bytes,
                        ..
                    }
                    | BtEvent::Downloading {
                        title,
                        file_name,
                        video_bytes,
                        ..
                    } => {
                        if !title.is_empty() {
                            task.record.media.title = title;
                        }
                        if !file_name.is_empty() {
                            task.record.file_name = file_name;
                        }
                        task.record.total_bytes = task.record.total_bytes.max(video_bytes);
                        if task.record.status.active() {
                            task.record.status = DownloadStatus::Downloading;
                        }
                        task.record.updated_at = store::now_secs();
                        changed = true;
                    }
                    BtEvent::Progress {
                        bytes,
                        total_bytes,
                        bytes_per_second,
                        uploaded_bytes,
                        upload_bytes_per_second,
                        peers,
                        leechers,
                        listen_port,
                        tracker_count,
                        dht_enabled,
                        dht_nodes,
                        finished,
                    } => {
                        let was_seeding = task.record.status.seeding();
                        let was_verifying = task.record.status.verifying();
                        let uploaded_total = task.upload_base.saturating_add(uploaded_bytes);
                        let stats_changed = task.record.uploaded_bytes != uploaded_total
                            || task.record.upload_bytes_per_second != upload_bytes_per_second
                            || task.record.peers != peers
                            || task.record.leechers != leechers
                            || task.record.listen_port != listen_port
                            || task.record.tracker_count != tracker_count
                            || task.record.dht_enabled != dht_enabled
                            || task.record.dht_nodes != dht_nodes;
                        task.record.bytes = bytes;
                        task.record.total_bytes = total_bytes;
                        task.record.bytes_per_second = bytes_per_second;
                        task.record.uploaded_bytes = uploaded_total;
                        task.record.upload_bytes_per_second = upload_bytes_per_second;
                        task.record.peers = peers;
                        task.record.leechers = leechers;
                        task.record.listen_port = listen_port;
                        task.record.tracker_count = tracker_count;
                        task.record.dht_enabled = dht_enabled;
                        task.record.dht_nodes = dht_nodes;
                        task.record.updated_at = store::now_secs();
                        if was_seeding && stats_changed {
                            // 做种条目也显示在缓存库里；先记下来，等节流窗口再重建。
                            seed_stats_changed = true;
                        }
                        if finished {
                            task.record.bytes_per_second = 0;
                            if task.session.is_some() || was_verifying {
                                if !task.record.status.seeding() {
                                    task.record.status = DownloadStatus::Seeding;
                                    task.record.seed_on_restart = true;
                                    task.record.error.clear();
                                    task.record.note = String::from("做种中（只上传本地已有分片）");
                                    completed = true;
                                }
                            } else if task.record.status.active() {
                                task.record.status = DownloadStatus::Complete;
                                task.record.note = String::from("下载完成");
                                completed = true;
                            }
                        } else if task.record.status.verifying() && bytes < total_bytes {
                            task.record.status = DownloadStatus::Downloading;
                            task.record.seed_on_restart = false;
                            task.record.error.clear();
                            task.record.note = String::from("校验完成，正在补齐缺失分片");
                        } else if task.record.status.active() {
                            task.record.status = DownloadStatus::Downloading;
                        }
                        changed = true;
                    }
                    BtEvent::Subtitles { note, .. } => {
                        if let Some(note) = note {
                            task.record.note = note;
                            changed = true;
                        }
                    }
                    BtEvent::Failed(reason) => {
                        if let Some(session) = task.session.take() {
                            session.stop();
                        }
                        task.record.bytes_per_second = 0;
                        task.record.upload_bytes_per_second = 0;
                        if task.record.status.seeding() || task.record.status.verifying() {
                            // 做种失败时保留缓存条目，不让一次网络错误把它藏起来。
                            task.record.status = DownloadStatus::Complete;
                            task.record.seed_on_restart = false;
                            task.record.error.clear();
                            task.record.note = format!("做种已停止：{reason}");
                            completed = true;
                        } else {
                            task.record.status = DownloadStatus::Failed;
                            task.record.error = reason;
                        }
                        task.record.updated_at = store::now_secs();
                        changed = true;
                    }
                    BtEvent::Stopped => {
                        task.session = None;
                        if task.record.status.active() {
                            task.record.status = DownloadStatus::Interrupted;
                            task.record.bytes_per_second = 0;
                            task.record.error = String::from("下载已停止");
                            task.record.updated_at = store::now_secs();
                        } else if task.record.status.seeding() || task.record.status.verifying() {
                            task.record.status = DownloadStatus::Complete;
                            task.record.bytes_per_second = 0;
                            task.record.upload_bytes_per_second = 0;
                            task.record.error.clear();
                            task.record.note = String::from("已停止做种");
                            completed = true;
                        }
                        task.record.bytes_per_second = 0;
                        task.record.upload_bytes_per_second = 0;
                        changed = true;
                    }
                }
                if before != json_stamp(&task.record) {
                    json_dirty = true;
                }
            }
        }
        if json_dirty {
            self.json.dirty = true;
        }
        if seed_stats_changed {
            self.seed_stats_dirty = true;
        }
        if changed || completed || json_dirty || (self.seed_stats_dirty && refresh_seed_stats) {
            self.json.bump_revision();
        }
        if completed {
            self.library_dirty = true;
            self.library_view_dirty = true;
            self.dirty = true;
            self.seed_stats_dirty = false;
            self.seed_refreshed_at = Instant::now();
            self.save_now();
        } else if self.seed_stats_dirty && refresh_seed_stats {
            // 做种统计只改变展示字段；复用上次磁盘快照重建分组和 JSON。
            self.library_view_dirty = true;
            self.dirty = true;
            self.seed_stats_dirty = false;
            self.seed_refreshed_at = Instant::now();
        } else if changed {
            self.dirty = true;
        }
        if self.dirty && self.saved_at.elapsed() >= SAVE_INTERVAL {
            self.save_now();
        }
        changed
    }

    pub fn json(&mut self) -> &str {
        if self.json.dirty {
            self.rebuild_json();
        }
        &self.json.text
    }

    fn rebuild_json(&mut self) {
        let mut tasks = self
            .tasks
            .iter()
            .filter(|task| {
                let hidden_in_cache = task.record.status == DownloadStatus::Complete
                    || (task.record.status.paused() && task.record.paused_seed);
                !(hidden_in_cache && self.cache_keys.contains(&task.record.cache_item_key()))
            })
            .collect::<Vec<_>>();
        tasks.sort_by(|left, right| {
            left.record
                .status
                .rank()
                .cmp(&right.record.status.rank())
                .then_with(|| {
                    if left.record.status.running() && right.record.status.running() {
                        // 活动任务每秒都会刷新 updated_at；用它排序会让列表随进度
                        // 来回换位，进度条看起来在两条记录之间跳。
                        left.record
                            .created_at
                            .cmp(&right.record.created_at)
                            .then_with(|| left.record.id.cmp(&right.record.id))
                    } else {
                        right
                            .record
                            .updated_at
                            .cmp(&left.record.updated_at)
                            .then_with(|| left.record.id.cmp(&right.record.id))
                    }
                })
        });
        let views = tasks
            .into_iter()
            .map(|task| {
                let record = &task.record;
                let progress = if record.total_bytes == 0 {
                    0.0
                } else {
                    (record.bytes as f64 / record.total_bytes as f64).clamp(0.0, 1.0)
                };
                serde_json::json!({
                    "id": record.id,
                    "title": record.media.title,
                    "subject_title": record.media.subject_title,
                    "episode": record.media.episode,
                    "episode_label": record.media.episode_label,
                    "cover": record.media.cover,
                    "file_name": record.file_name,
                    "bytes": record.bytes,
                    "total_bytes": record.total_bytes,
                    "bytes_per_second": record.bytes_per_second,
                    "uploaded_bytes": record.uploaded_bytes,
                    "upload_bytes_per_second": record.upload_bytes_per_second,
                    "peers": record.peers,
                    "leechers": record.leechers,
                    "listen_port": record.listen_port,
                    "tracker_count": record.tracker_count,
                    "dht_enabled": record.dht_enabled,
                    "dht_nodes": record.dht_nodes,
                    "progress": progress,
                    "status": record.status,
                    "paused": record.status.paused(),
                    "paused_seed": record.paused_seed,
                    "error": record.error,
                    "note": record.note,
                    "updated_at": record.updated_at,
                })
            })
            .collect::<Vec<_>>();
        self.json.text = serde_json::to_string(&views).unwrap_or_else(|_| "[]".to_owned());
        self.json.dirty = false;
        #[cfg(test)]
        {
            self.json.rebuilds += 1;
        }
    }

    pub fn active_count(&self) -> i32 {
        self.tasks
            .iter()
            .filter(|task| task.record.status.running())
            .count() as i32
    }

    pub fn resumable_count(&self) -> i32 {
        self.tasks
            .iter()
            .filter(|task| task.record.status.resumable())
            .count() as i32
    }

    pub fn seeding_count(&self) -> i32 {
        self.tasks
            .iter()
            .filter(|task| task.record.status.seeding())
            .count() as i32
    }

    pub fn paused_seed_count(&self) -> i32 {
        self.tasks
            .iter()
            .filter(|task| task.record.status.paused() && task.record.paused_seed)
            .count() as i32
    }

    pub fn seed_uploaded_bytes(&self) -> f64 {
        self.tasks
            .iter()
            .map(|task| task.record.uploaded_bytes)
            .sum::<u64>() as f64
    }

    pub fn seed_uploaded_speed(&self) -> f64 {
        let background = self
            .tasks
            .iter()
            .map(|task| task.record.upload_bytes_per_second)
            .sum::<u64>();
        let foreground = if self.foreground.bt_upload {
            self.foreground.bt_upload_bytes_per_second
        } else {
            0
        };
        background.saturating_add(foreground) as f64
    }

    pub fn total_count(&self) -> i32 {
        self.tasks.len() as i32
    }

    /// 重新扫描本地缓存，并按观看历史 / 下载任务里的番剧信息分组。
    /// 扫描在后台线程执行，结果回到 tick / ensure_library_view 时再应用。
    pub fn refresh_library(&mut self) {
        self.library_dirty = true;
        self.library_view_dirty = true;
        self.start_library_scan(false);
        self.json.bump_revision();
    }

    /// 用最近一次磁盘快照重建分组和展示 JSON；不读取元数据，也不扫描文件区。
    fn rebuild_library_view(&mut self) {
        let task_records = self
            .tasks
            .iter()
            .map(|task| task.record.clone())
            .collect::<Vec<_>>();
        let (groups, cache_keys) =
            Self::build_library(&self.resources, &task_records, &self.history);
        if self.cache_keys != cache_keys {
            self.json.dirty = true;
        }
        self.cache_keys = cache_keys;
        self.library_json = serde_json::to_string(&groups).unwrap_or_else(|_| "[]".to_owned());
        self.library_view_dirty = false;
        self.json.bump_revision();
    }

    fn ensure_library_view(&mut self) {
        self.poll_library_scan();
        if self.library_dirty {
            self.start_library_scan(false);
        }
        if self.library_view_dirty {
            self.rebuild_library_view();
        }
    }

    /// 把缓存资源按番剧归组。不碰磁盘和 `self`，便于用假数据测试。
    fn build_library(
        resources: &[CachedResource],
        task_records: &[TaskRecord],
        history: &[HistoryItem],
    ) -> (Vec<CacheGroupView>, HashSet<String>) {
        let mut owners = HashMap::<String, CacheOwner>::new();
        for record in task_records {
            let key = cache_key(&record.media.source);
            let owner = CacheOwner::from_media(&record.media);
            match owners.get(&key) {
                Some(current) if current.score() >= owner.score() => {}
                _ => {
                    owners.insert(key, owner);
                }
            }
        }
        for item in history {
            let key = cache_key(&item.media.source);
            let owner = CacheOwner::from_media(&item.media);
            match owners.get(&key) {
                Some(current) if current.score() >= owner.score() => {}
                _ => {
                    owners.insert(key, owner);
                }
            }
        }

        // 同一部番的每一集通常是独立 magnet，source 无法串起来；再按去掉
        // 字幕组 / 集数 / 画质后的文件名匹配一次，让 06、07 这类后补缓存
        // 也能归到已有条目下面。
        let mut subject_owners = HashMap::<String, CacheOwner>::new();
        for resource in resources {
            let Some(owner) = owners.get(&resource.cache_key) else {
                continue;
            };
            if owner.subject_id <= 0 {
                continue;
            }
            let key = release_title_key(&resource.file_name);
            if !key.is_empty() {
                subject_owners.entry(key).or_insert_with(|| owner.clone());
            }
        }

        let mut groups = HashMap::<String, CacheGroupView>::new();
        let non_complete_keys = task_records
            .iter()
            .filter(|record| {
                record.status != DownloadStatus::Complete
                    && !record.status.seeding()
                    && !record.status.verifying()
                    && !(record.status.paused() && record.paused_seed)
            })
            .map(|record| record.cache_item_key())
            .collect::<HashSet<_>>();
        // 做种/校验中的任务仍以缓存条目出现，但要借任务里的状态和统计来展示。
        let seeding_records = task_records
            .iter()
            .filter(|record| record.status.seeding())
            .map(|record| (record.cache_item_key(), record))
            .collect::<HashMap<_, _>>();
        let verifying_records = task_records
            .iter()
            .filter(|record| record.status.verifying())
            .map(|record| (record.cache_item_key(), record))
            .collect::<HashMap<_, _>>();
        let paused_seed_records = task_records
            .iter()
            .filter(|record| record.status.paused() && record.paused_seed)
            .map(|record| (record.cache_item_key(), record))
            .collect::<HashMap<_, _>>();
        let mut cache_keys = HashSet::new();
        for resource in resources {
            let item_key = resource_key(&resource.cache_key, resource.episode);
            if non_complete_keys.contains(&item_key) {
                continue;
            }
            let seeding = seeding_records.get(&item_key).copied();
            let verifying = verifying_records.get(&item_key).copied();
            let paused = paused_seed_records.get(&item_key).copied();
            let seed_record = seeding.or(verifying).or(paused);
            let direct_owner = owners.get(&resource.cache_key);
            let matched_owner = subject_owners.get(&release_title_key(&resource.file_name));
            let owner = direct_owner
                .filter(|owner| owner.subject_id > 0)
                .or(matched_owner)
                .or(direct_owner);
            let source = direct_owner
                .map(|owner| owner.source.clone())
                .filter(|source| !source.is_empty())
                .unwrap_or_else(|| format!("magnet:?xt=urn:btih:{}", resource.infohash));
            let title = direct_owner
                .map(|owner| owner.title.clone())
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| {
                    matched_owner
                        .map(|owner| owner.subject_title.clone())
                        .filter(|title| !title.is_empty())
                        .unwrap_or_else(|| resource.torrent_name.clone())
                });
            let subject_id = owner.map(|owner| owner.subject_id).unwrap_or(0);
            let subject_title = owner
                .map(|owner| owner.subject_title.clone())
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| title.clone());
            let cover = owner.map(|owner| owner.cover.clone()).unwrap_or_default();
            let group_key = if subject_id > 0 {
                format!("subject:{subject_id}")
            } else if subject_title != resource.torrent_name {
                format!("title:{subject_title}")
            } else {
                format!("torrent:{}", resource.torrent_name)
            };
            let group_title = if subject_title.is_empty() {
                resource.torrent_name.clone()
            } else {
                subject_title.clone()
            };
            let episode = resource.episode;
            cache_keys.insert(item_key.clone());
            let progress = if resource.total_bytes == 0 {
                0.0
            } else {
                (resource.downloaded_bytes as f64 / resource.total_bytes as f64).clamp(0.0, 1.0)
            };
            let item = CacheItemView {
                id: item_key,
                source,
                title: title.clone(),
                subject_id,
                subject_title: group_title.clone(),
                episode: episode.map(f64::from).unwrap_or(0.0),
                episode_label: episode
                    .map(|episode| format!("第 {episode} 集"))
                    .unwrap_or_else(|| resource.file_name.clone()),
                cover: cover.clone(),
                file_name: resource.file_name.clone(),
                file_path: resource.file_path.to_string_lossy().into_owned(),
                bytes: resource.downloaded_bytes,
                total_bytes: resource.total_bytes,
                progress,
                complete: resource.complete,
                verifying: verifying.is_some(),
                seeding: seeding.is_some(),
                paused: paused.is_some(),
                uploaded_bytes: seed_record.map(|record| record.uploaded_bytes).unwrap_or(0),
                upload_bytes_per_second: seed_record
                    .map(|record| record.upload_bytes_per_second)
                    .unwrap_or(0),
                peers: seed_record.map(|record| record.peers).unwrap_or(0),
                leechers: seed_record.map(|record| record.leechers).unwrap_or(0),
                listen_port: seed_record.map(|record| record.listen_port).unwrap_or(0),
                tracker_count: seed_record.map(|record| record.tracker_count).unwrap_or(0),
                dht_enabled: seed_record
                    .map(|record| record.dht_enabled)
                    .unwrap_or(false),
                dht_nodes: seed_record.map(|record| record.dht_nodes).unwrap_or(0),
                task_id: seed_record
                    .map(|record| record.id.clone())
                    .unwrap_or_default(),
            };
            let group = groups
                .entry(group_key.clone())
                .or_insert_with(|| CacheGroupView {
                    key: group_key,
                    title: group_title,
                    subject_id,
                    cover,
                    total_bytes: 0,
                    items: Vec::new(),
                });
            group.total_bytes = group.total_bytes.saturating_add(resource.downloaded_bytes);
            group.items.push(item);
        }

        let mut groups = groups.into_values().collect::<Vec<_>>();
        for group in &mut groups {
            group.items.sort_by(|left, right| {
                left.episode
                    .partial_cmp(&right.episode)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| left.file_name.cmp(&right.file_name))
            });
        }
        groups.sort_by(|left, right| left.title.cmp(&right.title));
        (groups, cache_keys)
    }

    pub fn library_json(&self) -> &str {
        &self.library_json
    }

    pub fn view_revision(&self) -> u64 {
        self.json.revision
    }

    pub fn remove_cached(&mut self, path: &str) {
        let config = BtConfig::from_env();
        self.remove_cached_in(&config, path);
    }

    fn remove_cached_in(&mut self, config: &BtConfig, path: &str) {
        let cache = CacheIndex::load(config);
        self.remove_cached_with(config, path, |task| {
            cache.cached_file(config, &task.media.source, task.playback_episode())
        });
    }

    fn remove_cached_with(
        &mut self,
        config: &BtConfig,
        path: &str,
        mut cached_path: impl FnMut(&TaskRecord) -> Option<PathBuf>,
    ) {
        let path = PathBuf::from(path);
        if !path.starts_with(&config.download_dir) || !path.is_file() {
            return;
        }
        let remove_tasks = self
            .tasks
            .iter()
            .filter(|task| cached_path(&task.record).is_some_and(|cached| cached == path))
            .map(|task| task.record.id.clone())
            .collect::<Vec<_>>();
        for task in &mut self.tasks {
            if remove_tasks.contains(&task.record.id) {
                if let Some(session) = task.session.take() {
                    session.stop();
                }
            }
        }
        if fs::remove_file(&path).is_err() {
            return;
        }
        remove_empty_parents(&path, &config.download_dir);
        if !remove_tasks.is_empty() {
            self.tasks
                .retain(|task| !remove_tasks.contains(&task.record.id));
            self.json.dirty = true;
            self.save_now();
        }
        self.library_dirty = true;
    }

    pub fn cancel(&mut self, id: &str) {
        let Some(task) = self.tasks.iter_mut().find(|task| task.record.id == id) else {
            return;
        };
        let was_seeding = task.record.status.seeding() || task.record.status.verifying();
        if let Some(session) = task.session.take() {
            session.stop();
        }
        if was_seeding {
            task.record.status = DownloadStatus::Complete;
            task.record.seed_on_restart = false;
            task.record.error.clear();
            task.record.note = String::from("已停止做种");
        } else if task.record.status.active() {
            task.record.status = DownloadStatus::Cancelled;
            task.record.error.clear();
            task.record.note = String::from("已取消，已下载部分会保留");
        }
        task.record.bytes_per_second = 0;
        task.record.upload_bytes_per_second = 0;
        task.record.updated_at = store::now_secs();
        self.json.dirty = true;
        if was_seeding {
            self.library_dirty = true;
        }
        self.save_now();
    }

    /// 暂停所有正在进行的任务；继续时按暂停前的类型恢复下载或做种。
    pub fn pause_all(&mut self) {
        let now = store::now_secs();
        let mut changed = false;
        let mut library_changed = false;
        for task in &mut self.tasks {
            if !task.record.status.running() {
                continue;
            }
            let paused_seed = task.record.status.seeding() || task.record.status.verifying();
            if let Some(session) = task.session.take() {
                session.stop();
            }
            task.record.status = DownloadStatus::Paused;
            task.record.paused_seed = paused_seed;
            task.record.seed_on_restart = false;
            task.record.error.clear();
            task.record.note = if paused_seed {
                String::from("已暂停做种，可继续做种")
            } else {
                String::from("已暂停，可继续下载")
            };
            task.record.bytes_per_second = 0;
            task.record.upload_bytes_per_second = 0;
            task.record.updated_at = now;
            changed = true;
            if paused_seed {
                library_changed = true;
            }
        }
        if changed {
            self.json.dirty = true;
            self.library_dirty |= library_changed;
            self.save_now();
        }
    }

    /// 继续所有已暂停、已中断、失败或已完成的任务；做种任务会重新校验后上传。
    pub fn resume_all(&mut self) {
        let ids = self
            .tasks
            .iter()
            .filter(|task| task.record.status.resumable())
            .map(|task| task.record.id.clone())
            .collect::<Vec<_>>();
        for id in ids {
            self.resume(&id);
        }
    }

    pub fn resume(&mut self, id: &str) {
        let Some(index) = self.tasks.iter().position(|task| task.record.id == id) else {
            return;
        };
        if self.tasks[index].session.is_some() {
            return;
        }
        let record = self.tasks[index].record.clone();
        if record.media.source.trim().is_empty() {
            self.tasks[index].record.status = DownloadStatus::Failed;
            self.tasks[index].record.paused_seed = false;
            self.tasks[index].record.error = String::from("下载来源为空");
            self.json.dirty = true;
            return;
        }
        if (record.status.paused() && record.paused_seed)
            || record.status == DownloadStatus::Complete
        {
            let config = Self::bt_config();
            self.launch_seed_session(index, &config, "正在校验本地缓存，校验后继续做种");
            self.json.dirty = true;
            self.library_dirty = true;
            self.save_now();
            return;
        }
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let config = Self::bt_config();
        let session = BtSession::start_download(
            &record.media.source,
            config,
            record.playback_episode(),
            move |event| push_event(&sink, event),
        );
        match session {
            Ok(session) => {
                self.tasks[index].session = Some(session);
                self.tasks[index].events = events;
                self.tasks[index].upload_base = record.uploaded_bytes;
                self.tasks[index].record.status = DownloadStatus::Preparing;
                self.tasks[index].record.seed_on_restart = false;
                self.tasks[index].record.paused_seed = false;
                self.tasks[index].record.error.clear();
                self.tasks[index].record.note = String::from("正在准备下载");
                self.tasks[index].record.updated_at = store::now_secs();
            }
            Err(reason) => {
                self.tasks[index].record.status = DownloadStatus::Failed;
                self.tasks[index].record.error = reason;
                self.tasks[index].record.updated_at = store::now_secs();
            }
        }
        self.json.dirty = true;
        self.save_now();
    }

    /// 手动让一条已完整缓存的资源重新开始做种；会先校验本地分片。
    pub fn start_seeding(&mut self, draft: DownloadDraft) -> bool {
        let DownloadDraft {
            mut media,
            file_name,
        } = draft;
        let source = media.source.trim().to_owned();
        if source.is_empty() {
            return false;
        }
        media.source = source.clone();
        let config = Self::bt_config();
        if !local_cache(&config, &source, media.source_number()).is_complete() {
            return false;
        }
        let id = task_id(&source, media.episode);
        let now = store::now_secs();
        let index = if let Some(index) = self.tasks.iter().position(|task| task.record.id == id) {
            let task = &self.tasks[index];
            if task.session.is_some()
                || task.record.status.active()
                || task.record.status.seeding()
                || task.record.status.verifying()
            {
                return false;
            }
            let task = &mut self.tasks[index];
            task.record.media = media;
            if !file_name.is_empty() {
                task.record.file_name = file_name;
            }
            task.record.status = DownloadStatus::Verifying;
            task.record.seed_on_restart = true;
            task.record.paused_seed = false;
            task.record.error.clear();
            task.record.note = String::from("正在校验本地缓存");
            task.record.bytes_per_second = 0;
            task.record.upload_bytes_per_second = 0;
            task.record.updated_at = now;
            index
        } else {
            self.tasks.push(Task {
                record: TaskRecord {
                    id: id.clone(),
                    media,
                    file_name,
                    bytes: 0,
                    total_bytes: 0,
                    bytes_per_second: 0,
                    uploaded_bytes: 0,
                    upload_bytes_per_second: 0,
                    peers: 0,
                    leechers: 0,
                    listen_port: 0,
                    tracker_count: 0,
                    dht_enabled: true,
                    dht_nodes: 0,
                    seed_on_restart: true,
                    paused_seed: false,
                    status: DownloadStatus::Verifying,
                    error: String::new(),
                    note: String::from("正在校验本地缓存"),
                    created_at: now,
                    updated_at: now,
                },
                session: None,
                events: Arc::new(Mutex::new(Vec::new())),
                upload_base: 0,
            });
            self.tasks.len() - 1
        };
        self.launch_seed_session(index, &config, "正在校验本地缓存");
        self.json.dirty = true;
        self.library_dirty = true;
        self.save_now();
        true
    }

    /// 从本地缓存扫描出的条目直接排队下载，不需要先打开播放器。
    pub fn enqueue(&mut self, draft: DownloadDraft) -> String {
        let id = task_id(&draft.media.source, draft.media.episode);
        let now = store::now_secs();
        let mut start = true;
        if let Some(task) = self.tasks.iter_mut().find(|task| task.record.id == id) {
            if task.record.status.running() || task.record.status == DownloadStatus::Complete {
                start = false;
            }
            task.record.media = draft.media;
            if !draft.file_name.is_empty() {
                task.record.file_name = draft.file_name;
            }
            if start {
                task.record.status = DownloadStatus::Preparing;
                task.record.seed_on_restart = false;
                task.record.paused_seed = false;
                task.record.error.clear();
                task.record.note = String::from("正在准备下载");
                task.record.updated_at = now;
            }
        } else {
            self.tasks.push(Task {
                record: TaskRecord {
                    id: id.clone(),
                    media: draft.media,
                    file_name: draft.file_name,
                    bytes: 0,
                    total_bytes: 0,
                    bytes_per_second: 0,
                    uploaded_bytes: 0,
                    upload_bytes_per_second: 0,
                    peers: 0,
                    leechers: 0,
                    listen_port: 0,
                    tracker_count: 0,
                    dht_enabled: true,
                    dht_nodes: 0,
                    seed_on_restart: false,
                    paused_seed: false,
                    status: DownloadStatus::Preparing,
                    error: String::new(),
                    note: String::from("正在准备下载"),
                    created_at: now,
                    updated_at: now,
                },
                session: None,
                events: Arc::new(Mutex::new(Vec::new())),
                upload_base: 0,
            });
        }
        self.json.dirty = true;
        self.library_dirty = true;
        if start {
            self.resume(&id);
        } else {
            self.save_now();
        }
        id
    }

    pub fn remove(&mut self, id: &str, delete_files: bool) {
        let Some(index) = self.tasks.iter().position(|task| task.record.id == id) else {
            return;
        };
        let task = self.tasks.remove(index);
        if let Some(session) = task.session {
            session.stop();
        }
        if delete_files {
            let config = BtConfig::from_env();
            if let Some(path) = cached_file(
                &config,
                &task.record.media.source,
                task.record.playback_episode(),
            ) {
                let _ = fs::remove_file(&path);
                remove_empty_parents(&path, &config.download_dir);
            }
        }
        self.json.dirty = true;
        self.library_dirty = true;
        self.save_now();
    }

    pub fn draft(&self, id: &str) -> Option<DownloadDraft> {
        self.tasks
            .iter()
            .find(|task| task.record.id == id)
            .map(|task| DownloadDraft {
                media: task.record.media.clone(),
                file_name: task.record.file_name.clone(),
            })
    }

    pub fn shutdown(&mut self) {
        for task in &mut self.tasks {
            if let Some(session) = task.session.take() {
                session.stop();
            }
            if task.record.status.active() {
                task.record.status = DownloadStatus::Interrupted;
                task.record.bytes_per_second = 0;
                task.record.error = String::from("上次退出时下载未完成");
            } else if task.record.status.seeding() || task.record.status.verifying() {
                task.record.status = DownloadStatus::Complete;
                // 保留做种意图：下次启动自动恢复上传。
                task.record.seed_on_restart = true;
                task.record.bytes_per_second = 0;
                task.record.error.clear();
                task.record.note = String::from("已停止做种");
            }
            task.record.bytes_per_second = 0;
            task.record.upload_bytes_per_second = 0;
        }
        self.json.dirty = true;
        self.save_now();
    }

    fn save_now(&mut self) {
        self.dirty = false;
        self.saved_at = Instant::now();
        let file = StoreFile {
            version: STORE_VERSION,
            tasks: self.tasks.iter().map(|task| task.record.clone()).collect(),
        };
        let _ = store::write_json_atomic(&self.path, &file);
    }
}

fn push_event(events: &Arc<Mutex<Vec<BtEvent>>>, event: BtEvent) {
    if let Ok(mut queue) = events.lock() {
        queue.push(event);
    }
}

/// 参与任务 JSON 的可见字段指纹；`updated_at` 单独排除，避免只有时间戳
/// 变化时重算整份 JSON。
fn json_stamp(record: &TaskRecord) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let mut hasher = DefaultHasher::new();
    record.id.hash(&mut hasher);
    record.media.title.hash(&mut hasher);
    record.media.subject_title.hash(&mut hasher);
    record.media.episode.to_bits().hash(&mut hasher);
    record.media.episode_label.hash(&mut hasher);
    record.media.cover.hash(&mut hasher);
    record.file_name.hash(&mut hasher);
    record.bytes.hash(&mut hasher);
    record.total_bytes.hash(&mut hasher);
    record.bytes_per_second.hash(&mut hasher);
    record.uploaded_bytes.hash(&mut hasher);
    record.upload_bytes_per_second.hash(&mut hasher);
    record.peers.hash(&mut hasher);
    record.leechers.hash(&mut hasher);
    record.listen_port.hash(&mut hasher);
    record.tracker_count.hash(&mut hasher);
    record.dht_enabled.hash(&mut hasher);
    record.dht_nodes.hash(&mut hasher);
    record.status.hash(&mut hasher);
    record.paused_seed.hash(&mut hasher);
    record.error.hash(&mut hasher);
    record.note.hash(&mut hasher);
    hasher.finish()
}

fn task_id(source: &str, episode: f64) -> String {
    format!(
        "{:016x}",
        fnv1a(format!("{source}\n{episode:.3}").as_bytes())
    )
}

fn resource_key(cache_key: &str, episode: Option<u32>) -> String {
    format!("{cache_key}:{}", episode.unwrap_or(0))
}

/// 去掉字幕组、集数、画质等发布信息，只留下可用于跨 magnet 归组的番剧名。
fn release_title_key(name: &str) -> String {
    static BRACKETS: OnceLock<Regex> = OnceLock::new();
    static CHINESE_EPISODE: OnceLock<Regex> = OnceLock::new();
    static SEASON_EPISODE: OnceLock<Regex> = OnceLock::new();
    static TRAILING_EPISODE: OnceLock<Regex> = OnceLock::new();
    static TRAILING_QUALITY: OnceLock<Regex> = OnceLock::new();

    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = match base.rsplit_once('.') {
        Some((stem, extension))
            if (2..=4).contains(&extension.len())
                && extension.bytes().all(|byte| byte.is_ascii_alphanumeric()) =>
        {
            stem
        }
        _ => base,
    };

    let mut cleaned = BRACKETS
        .get_or_init(|| Regex::new(r"\[[^\]]*\]").unwrap())
        .replace_all(stem, " ")
        .into_owned();
    cleaned = CHINESE_EPISODE
        .get_or_init(|| Regex::new(r"第\s*\d+(?:\.\d+)?\s*[集话話]").unwrap())
        .replace_all(&cleaned, " ")
        .into_owned();
    cleaned = SEASON_EPISODE
        .get_or_init(|| Regex::new(r"(?i)[._\s-]+s\d{1,2}e\d{1,4}(?:v\d)?").unwrap())
        .replace_all(&cleaned, " ")
        .into_owned();
    cleaned = cleaned.replace(['.', '_'], " ");
    cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    cleaned = TRAILING_EPISODE
        .get_or_init(|| Regex::new(r"(?i)[\s._-]+(?:e|ep|episode)?\s*\d{1,4}(?:v\d)?$").unwrap())
        .replace(&cleaned, "")
        .into_owned();
    cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    cleaned = TRAILING_QUALITY
        .get_or_init(|| {
            Regex::new(
                r"(?i)(?:[\s._-]+(?:hevc|avc|x26[45]|h26[45]|10bit|8bit|aac|flac|webrip|web-dl|bdrip|bluray|1080p|720p|2160p|4k))+$",
            )
            .unwrap()
        })
        .replace(&cleaned, "")
        .into_owned();
    cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// 历史里只有这些字段参与缓存库归组；进度变化不应触发重新扫描。
fn same_library_owners(left: &[HistoryItem], right: &[HistoryItem]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(left, right)| {
            left.media.source == right.media.source
                && left.media.subject_id == right.media.subject_id
                && left.media.title == right.media.title
                && left.media.subject_title == right.media.subject_title
                && left.media.cover == right.media.cover
        })
}

fn remove_empty_parents(path: &Path, root: &Path) {
    let mut current = path.parent();
    while let Some(dir) = current {
        if dir == root || !dir.starts_with(root) {
            break;
        }
        if fs::remove_dir(dir).is_err() {
            break;
        }
        current = dir.parent();
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::history::HistoryItem;
    use crate::media::{EpisodeRef, MediaRef};

    #[test]
    fn source_episode_wins_when_selecting_a_cached_file() {
        assert_eq!(EpisodeRef::new(55.0, Some(3)).source_number(), Some(3));
        assert_eq!(EpisodeRef::new(55.0, None).source_number(), Some(55));
        assert_eq!(EpisodeRef::new(0.0, None).source_number(), None);
    }

    #[test]
    fn release_title_key_ignores_episode_and_release_tags() {
        let first = release_title_key(
            "[Sakurato] Onaji Zemi no Someya-san ga Sexy Joyuu Datta Hanashi. [06][HEVC-10bit 1080P AAC][CHS&CHT].mkv",
        );
        let second = release_title_key(
            "[Sakurato] Onaji Zemi no Someya-san ga Sexy Joyuu Datta Hanashi. [04][HEVC-10bit 1080P AAC][CHS&CHT].mkv",
        );
        assert_eq!(first, second);
        assert_eq!(
            first,
            "onaji zemi no someya-san ga sexy joyuu datta hanashi"
        );
    }

    #[test]
    fn release_title_key_handles_common_release_shapes() {
        assert_eq!(
            release_title_key(
                "[LoliHouse] FX Senshi Kurumi-chan - 08 [WebRip 1080p HEVC-10bit AAC ASSx2].mkv"
            ),
            "fx senshi kurumi-chan"
        );
        assert_eq!(release_title_key("Show.S01E03.1080p.mkv"), "show");
        assert_eq!(release_title_key("Show 第12话.mkv"), "show");
        assert_eq!(release_title_key("Show EP07.mp4"), "show");
    }

    #[test]
    fn legacy_flat_download_json_still_loads() {
        let record: super::TaskRecord = serde_json::from_str(
            r#"{
                "id": "0000000000000001",
                "source": "magnet:?xt=urn:btih:legacy",
                "title": "测试番 · 第 3 集",
                "subject_title": "测试番",
                "subject_id": 42,
                "episode": 3.0,
                "source_episode": 2,
                "episode_type": 0,
                "episode_id": 9003,
                "episode_label": "第 3 集",
                "cover": "",
                "subtitle": "",
                "file_name": "show-03.mkv",
                "bytes": 0,
                "total_bytes": 0,
                "bytes_per_second": 0,
                "status": "preparing",
                "error": "",
                "note": "",
                "created_at": 1,
                "updated_at": 1
            }"#,
        )
        .expect("legacy download");
        assert_eq!(record.media.source_episode, Some(2));
        assert_eq!(record.playback_episode(), Some(2));
        assert_eq!(record.uploaded_bytes, 0);
        assert_eq!(record.upload_bytes_per_second, 0);
    }

    #[test]
    fn seed_intent_tasks_are_running_but_not_downloading() {
        assert!(!DownloadStatus::Verifying.active());
        assert!(DownloadStatus::Verifying.verifying());
        assert!(DownloadStatus::Verifying.running());
        assert_eq!(DownloadStatus::Verifying.rank(), 0);
        assert!(!DownloadStatus::Seeding.active());
        assert!(DownloadStatus::Seeding.seeding());
        assert!(DownloadStatus::Seeding.running());
        assert_eq!(DownloadStatus::Seeding.rank(), 0);
    }

    fn task_record(source: &str, subject_id: i32, status: DownloadStatus) -> TaskRecord {
        TaskRecord {
            id: format!("task:{source}"),
            media: MediaRef {
                source: source.to_owned(),
                subject_id,
                subject_title: "Show".to_owned(),
                title: "Show · 第 1 集".to_owned(),
                cover: "cover.jpg".to_owned(),
                episode: 1.0,
                ..MediaRef::default()
            },
            file_name: "show-01.mkv".to_owned(),
            bytes: 100,
            total_bytes: 100,
            bytes_per_second: 0,
            uploaded_bytes: 0,
            upload_bytes_per_second: 0,
            peers: 0,
            leechers: 0,
            listen_port: 0,
            tracker_count: 0,
            dht_enabled: true,
            dht_nodes: 0,
            seed_on_restart: matches!(status, DownloadStatus::Seeding | DownloadStatus::Verifying),
            paused_seed: false,
            status,
            error: String::new(),
            note: String::new(),
            created_at: 1,
            updated_at: 1,
        }
    }

    fn task(source: &str, status: DownloadStatus) -> Task {
        Task {
            record: task_record(source, 42, status),
            session: None,
            events: Arc::new(Mutex::new(Vec::new())),
            upload_base: 0,
        }
    }

    fn empty_downloads(dir: &tempfile::TempDir) -> Downloads {
        Downloads {
            path: dir.path().join("downloads.json"),
            tasks: Vec::new(),
            history: Vec::new(),
            foreground: ForegroundTransfers::default(),
            download_limit_bps: None,
            upload_limit_bps: None,
            json: TaskJsonCache::default(),
            resources: Vec::new(),
            library_json: String::from("[]"),
            cache_keys: HashSet::new(),
            library_dirty: false,
            library_view_dirty: false,
            library_scan: None,
            seed_refreshed_at: Instant::now(),
            seed_stats_dirty: false,
            dirty: false,
            saved_at: Instant::now(),
        }
    }

    fn bt_config(root: &Path) -> BtConfig {
        BtConfig {
            download_dir: root.join("bt"),
            meta_dir: root.join("meta"),
            subtitle_dir: root.join("subs"),
            subtitle_tags: Vec::new(),
        }
    }

    #[test]
    fn upload_summary_includes_the_player_session() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut task = task(
            "magnet:?xt=urn:btih:upload-summary",
            DownloadStatus::Seeding,
        );
        task.record.upload_bytes_per_second = 64;
        let mut downloads = Downloads {
            path: dir.path().join("downloads.json"),
            tasks: vec![task],
            history: Vec::new(),
            foreground: ForegroundTransfers {
                bt_upload: true,
                bt_upload_bytes_per_second: 128,
            },
            download_limit_bps: None,
            upload_limit_bps: None,
            json: TaskJsonCache::default(),
            resources: Vec::new(),
            library_json: String::from("[]"),
            cache_keys: HashSet::new(),
            library_dirty: false,
            library_view_dirty: false,
            library_scan: None,
            seed_refreshed_at: Instant::now(),
            seed_stats_dirty: false,
            dirty: false,
            saved_at: Instant::now(),
        };

        assert_eq!(downloads.seed_uploaded_speed(), 192.0);
        downloads.foreground.bt_upload = false;
        assert_eq!(downloads.seed_uploaded_speed(), 64.0);
    }

    fn history_item(source: &str, subject_id: i32, title: &str) -> HistoryItem {
        HistoryItem {
            key: format!("history:{source}"),
            media: MediaRef {
                source: source.to_owned(),
                subject_id,
                subject_title: title.to_owned(),
                title: format!("{title} · 第 1 集"),
                cover: format!("{title}.jpg"),
                episode: 1.0,
                ..MediaRef::default()
            },
            position: 10,
            duration: 100,
            updated_at: 1,
            completed: false,
        }
    }

    fn cached_resource(source: &str, infohash: &str, name: &str) -> CachedResource {
        CachedResource {
            cache_key: cache_key(source),
            infohash: infohash.to_owned(),
            torrent_name: name.to_owned(),
            file_name: format!("{name}-01.mkv"),
            file_path: PathBuf::from(format!("/cache/{name}-01.mkv")),
            episode: Some(1),
            total_bytes: 100,
            downloaded_bytes: 100,
            complete: true,
        }
    }

    #[test]
    fn groups_cache_entries_by_task_and_history_owners() {
        let task_source = "magnet:?xt=urn:btih:task";
        let history_source = "magnet:?xt=urn:btih:history";
        let task_resource = cached_resource(task_source, "task", "Show");
        let history_resource = cached_resource(history_source, "history", "Other");
        let task_key = resource_key(&task_resource.cache_key, task_resource.episode);
        let history_key = resource_key(&history_resource.cache_key, history_resource.episode);

        let (groups, keys) = Downloads::build_library(
            &[task_resource, history_resource],
            &[task_record(task_source, 42, DownloadStatus::Complete)],
            &[history_item(history_source, 7, "Other")],
        );

        assert_eq!(groups.len(), 2);
        assert!(keys.contains(&task_key));
        assert!(keys.contains(&history_key));
        let show = groups
            .iter()
            .find(|group| group.subject_id == 42)
            .expect("task group");
        assert_eq!(show.title, "Show");
        assert_eq!(show.items.len(), 1);
        let other = groups
            .iter()
            .find(|group| group.subject_id == 7)
            .expect("history group");
        assert_eq!(other.title, "Other");
        assert_eq!(other.items.len(), 1);
    }

    #[test]
    fn history_subject_owner_overrides_existing_unowned_task() {
        let source = "magnet:?xt=urn:btih:adopted";
        let resource = cached_resource(source, "adopted", "Show");
        let mut record = task_record(source, 0, DownloadStatus::Complete);
        record.media.title = String::from("磁力播放");
        record.media.subject_title.clear();
        record.media.cover.clear();
        let history = history_item(source, 42, "测试番");

        let (groups, _) = Downloads::build_library(&[resource], &[record], &[history]);

        let group = groups
            .iter()
            .find(|group| group.subject_id == 42)
            .expect("history subject group");
        assert_eq!(group.title, "测试番");
        assert_eq!(group.items.len(), 1);
        assert_eq!(group.items[0].subject_id, 42);
        assert_eq!(group.items[0].subject_title, "测试番");
    }

    #[test]
    fn subject_task_owner_overrides_earlier_unowned_task() {
        let source = "magnet:?xt=urn:btih:duplicate-task";
        let resource = cached_resource(source, "duplicate-task", "Show");
        let mut unowned = task_record(source, 0, DownloadStatus::Complete);
        unowned.id = String::from("task:unowned");
        unowned.media.subject_title.clear();
        unowned.media.cover.clear();
        let mut owned = task_record(source, 42, DownloadStatus::Complete);
        owned.id = String::from("task:owned");

        let (groups, _) = Downloads::build_library(&[resource], &[unowned, owned], &[]);

        let group = groups
            .iter()
            .find(|group| group.subject_id == 42)
            .expect("subject task group");
        assert_eq!(group.title, "Show");
        assert_eq!(group.items.len(), 1);
        assert!(!groups.iter().any(|group| group.key.starts_with("torrent:")));
    }

    #[test]
    fn active_download_hides_its_partial_cache_entry() {
        let source = "magnet:?xt=urn:btih:active";
        let resource = cached_resource(source, "active", "Show");
        let item_key = resource_key(&resource.cache_key, resource.episode);

        let (groups, keys) = Downloads::build_library(
            &[resource],
            &[task_record(source, 42, DownloadStatus::Downloading)],
            &[],
        );

        assert!(groups.is_empty());
        assert!(!keys.contains(&item_key));
    }

    #[test]
    fn seeding_download_appears_in_cache_with_upload_stats() {
        let source = "magnet:?xt=urn:btih:seeding";
        let resource = cached_resource(source, "seeding", "Show");
        let item_key = resource_key(&resource.cache_key, resource.episode);
        let mut record = task_record(source, 42, DownloadStatus::Seeding);
        record.uploaded_bytes = 4096;
        record.upload_bytes_per_second = 128;
        record.peers = 2;
        record.leechers = 1;
        record.listen_port = 43937;
        record.tracker_count = 3;
        record.dht_enabled = true;
        record.dht_nodes = 12;

        let (groups, keys) = Downloads::build_library(&[resource], &[record], &[]);

        assert!(keys.contains(&item_key));
        let group = groups
            .iter()
            .find(|group| group.subject_id == 42)
            .expect("seeding group");
        let item = group
            .items
            .iter()
            .find(|item| item.id == item_key)
            .expect("seeding item");
        assert!(item.seeding);
        assert!(item.complete);
        assert_eq!(item.uploaded_bytes, 4096);
        assert_eq!(item.upload_bytes_per_second, 128);
        assert_eq!(item.peers, 2);
        assert_eq!(item.leechers, 1);
        assert_eq!(item.listen_port, 43937);
        assert_eq!(item.tracker_count, 3);
        assert!(item.dht_enabled);
        assert_eq!(item.dht_nodes, 12);
        assert_eq!(item.task_id, "task:magnet:?xt=urn:btih:seeding");
    }

    #[test]
    fn paused_seed_stays_in_cache_for_batch_resume() {
        let source = "magnet:?xt=urn:btih:paused-seed";
        let resource = cached_resource(source, "paused-seed", "Show");
        let item_key = resource_key(&resource.cache_key, resource.episode);
        let mut record = task_record(source, 42, DownloadStatus::Paused);
        record.paused_seed = true;

        let (groups, keys) = Downloads::build_library(&[resource], &[record], &[]);

        assert!(keys.contains(&item_key));
        let item = groups
            .iter()
            .find(|group| group.subject_id == 42)
            .and_then(|group| group.items.iter().find(|item| item.id == item_key))
            .expect("paused seed item");
        assert!(item.complete);
        assert!(item.paused);
        assert!(!item.seeding);
    }

    #[test]
    fn verifying_seed_appears_in_cache_without_looking_like_seeding() {
        let source = "magnet:?xt=urn:btih:verifying";
        let resource = cached_resource(source, "verifying", "Show");
        let item_key = resource_key(&resource.cache_key, resource.episode);
        let record = task_record(source, 42, DownloadStatus::Verifying);

        let (groups, keys) = Downloads::build_library(&[resource], &[record], &[]);

        assert!(keys.contains(&item_key));
        let group = groups
            .iter()
            .find(|group| group.subject_id == 42)
            .expect("verifying group");
        let item = group
            .items
            .iter()
            .find(|item| item.id == item_key)
            .expect("verifying item");
        assert!(item.complete);
        assert!(item.verifying);
        assert!(!item.seeding);
        assert_eq!(item.task_id, "task:magnet:?xt=urn:btih:verifying");
    }

    #[test]
    fn verifying_seed_becomes_seeding_after_progress_finishes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut downloads = Downloads {
            path: dir.path().join("downloads.json"),
            tasks: Vec::new(),
            history: Vec::new(),
            foreground: ForegroundTransfers::default(),
            download_limit_bps: None,
            upload_limit_bps: None,
            json: TaskJsonCache::default(),
            resources: Vec::new(),
            library_json: String::from("[]"),
            cache_keys: HashSet::new(),
            library_dirty: false,
            library_view_dirty: false,
            library_scan: None,
            seed_refreshed_at: Instant::now(),
            seed_stats_dirty: false,
            dirty: false,
            saved_at: Instant::now(),
        };
        let record = task_record(
            "magnet:?xt=urn:btih:verify-done",
            42,
            DownloadStatus::Verifying,
        );
        let events = Arc::new(Mutex::new(vec![BtEvent::Progress {
            bytes: 100,
            total_bytes: 100,
            bytes_per_second: 0,
            uploaded_bytes: 0,
            upload_bytes_per_second: 0,
            peers: 1,
            leechers: 0,
            listen_port: 43937,
            tracker_count: 1,
            dht_enabled: true,
            dht_nodes: 4,
            finished: true,
        }]));
        downloads.tasks.push(Task {
            record,
            session: None,
            events,
            upload_base: 0,
        });

        assert!(downloads.tick());

        let record = &downloads.tasks[0].record;
        assert_eq!(record.status, DownloadStatus::Seeding);
        assert!(record.seed_on_restart);
        assert!(record.note.contains("做种中"));
        assert!(downloads.library_dirty);
    }

    #[test]
    fn stopping_seed_marks_the_task_complete() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut downloads = Downloads {
            path: dir.path().join("downloads.json"),
            tasks: Vec::new(),
            history: Vec::new(),
            foreground: ForegroundTransfers::default(),
            download_limit_bps: None,
            upload_limit_bps: None,
            json: TaskJsonCache::default(),
            resources: Vec::new(),
            library_json: String::from("[]"),
            cache_keys: HashSet::new(),
            library_dirty: false,
            library_view_dirty: false,
            library_scan: None,
            seed_refreshed_at: Instant::now(),
            seed_stats_dirty: false,
            dirty: false,
            saved_at: Instant::now(),
        };
        let record = task_record("magnet:?xt=urn:btih:seed-stop", 42, DownloadStatus::Seeding);
        let id = record.id.clone();
        downloads.tasks.push(Task {
            record,
            session: None,
            events: Arc::new(Mutex::new(Vec::new())),
            upload_base: 0,
        });

        downloads.cancel(&id);

        let record = &downloads.tasks[0].record;
        assert_eq!(record.status, DownloadStatus::Complete);
        assert_eq!(record.note, "已停止做种");
        assert!(!record.seed_on_restart);
        assert!(downloads.library_dirty);
    }

    #[test]
    fn stopping_verification_marks_the_task_complete() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut downloads = Downloads {
            path: dir.path().join("downloads.json"),
            tasks: Vec::new(),
            history: Vec::new(),
            foreground: ForegroundTransfers::default(),
            download_limit_bps: None,
            upload_limit_bps: None,
            json: TaskJsonCache::default(),
            resources: Vec::new(),
            library_json: String::from("[]"),
            cache_keys: HashSet::new(),
            library_dirty: false,
            library_view_dirty: false,
            library_scan: None,
            seed_refreshed_at: Instant::now(),
            seed_stats_dirty: false,
            dirty: false,
            saved_at: Instant::now(),
        };
        let record = task_record(
            "magnet:?xt=urn:btih:verify-stop",
            42,
            DownloadStatus::Verifying,
        );
        let id = record.id.clone();
        downloads.tasks.push(Task {
            record,
            session: None,
            events: Arc::new(Mutex::new(Vec::new())),
            upload_base: 0,
        });

        downloads.cancel(&id);

        let record = &downloads.tasks[0].record;
        assert_eq!(record.status, DownloadStatus::Complete);
        assert_eq!(record.note, "已停止做种");
        assert!(!record.seed_on_restart);
        assert!(downloads.library_dirty);
    }

    #[test]
    fn pausing_all_stops_downloads_and_seeding() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut downloads = Downloads {
            path: dir.path().join("downloads.json"),
            tasks: Vec::new(),
            history: Vec::new(),
            foreground: ForegroundTransfers::default(),
            download_limit_bps: None,
            upload_limit_bps: None,
            json: TaskJsonCache::default(),
            resources: Vec::new(),
            library_json: String::from("[]"),
            cache_keys: HashSet::new(),
            library_dirty: false,
            library_view_dirty: false,
            library_scan: None,
            seed_refreshed_at: Instant::now(),
            seed_stats_dirty: false,
            dirty: false,
            saved_at: Instant::now(),
        };
        for (source, status) in [
            (
                "magnet:?xt=urn:btih:pause-downloading",
                DownloadStatus::Downloading,
            ),
            (
                "magnet:?xt=urn:btih:pause-preparing",
                DownloadStatus::Preparing,
            ),
            ("magnet:?xt=urn:btih:pause-seeding", DownloadStatus::Seeding),
            (
                "magnet:?xt=urn:btih:pause-verifying",
                DownloadStatus::Verifying,
            ),
            (
                "magnet:?xt=urn:btih:pause-cancelled",
                DownloadStatus::Cancelled,
            ),
            (
                "magnet:?xt=urn:btih:pause-complete",
                DownloadStatus::Complete,
            ),
        ] {
            let record = task_record(source, 42, status);
            downloads.tasks.push(Task {
                record,
                session: None,
                events: Arc::new(Mutex::new(Vec::new())),
                upload_base: 0,
            });
        }

        downloads.pause_all();

        let statuses = downloads
            .tasks
            .iter()
            .map(|task| {
                (
                    task.record.status,
                    task.record.paused_seed,
                    task.record.note.as_str(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(statuses[0].0, DownloadStatus::Paused);
        assert!(!statuses[0].1);
        assert_eq!(statuses[0].2, "已暂停，可继续下载");
        assert_eq!(statuses[1].0, DownloadStatus::Paused);
        assert!(!statuses[1].1);
        assert_eq!(statuses[2].0, DownloadStatus::Paused);
        assert!(statuses[2].1);
        assert_eq!(statuses[2].2, "已暂停做种，可继续做种");
        assert_eq!(statuses[3].0, DownloadStatus::Paused);
        assert!(statuses[3].1);
        assert_eq!(statuses[4].0, DownloadStatus::Cancelled);
        assert!(!statuses[4].1);
        assert!(statuses[4].2.is_empty());
        assert_eq!(statuses[5].0, DownloadStatus::Complete);
        assert!(!statuses[5].1);
        assert!(statuses[5].2.is_empty());
        assert_eq!(downloads.active_count(), 0);
        assert_eq!(downloads.resumable_count(), 6);
        assert!(downloads.library_dirty);
    }

    #[test]
    fn seeding_upload_progress_refreshes_the_cache_library() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = "magnet:?xt=urn:btih:seed-stats";
        let mut downloads = Downloads {
            path: dir.path().join("downloads.json"),
            tasks: Vec::new(),
            history: Vec::new(),
            foreground: ForegroundTransfers::default(),
            download_limit_bps: None,
            upload_limit_bps: None,
            json: TaskJsonCache::default(),
            resources: vec![cached_resource(source, "seed-stats", "Show")],
            library_json: String::from("[]"),
            cache_keys: HashSet::new(),
            library_dirty: false,
            library_view_dirty: false,
            library_scan: None,
            seed_refreshed_at: Instant::now() - Duration::from_secs(2),
            seed_stats_dirty: false,
            dirty: false,
            saved_at: Instant::now() - Duration::from_secs(2),
        };
        let record = task_record(source, 42, DownloadStatus::Seeding);
        let events = Arc::new(Mutex::new(vec![BtEvent::Progress {
            bytes: 100,
            total_bytes: 100,
            bytes_per_second: 0,
            uploaded_bytes: 2048,
            upload_bytes_per_second: 64,
            peers: 2,
            leechers: 1,
            listen_port: 43937,
            tracker_count: 3,
            dht_enabled: true,
            dht_nodes: 12,
            finished: true,
        }]));
        downloads.tasks.push(Task {
            record,
            session: None,
            events,
            upload_base: 1000,
        });

        assert!(downloads.tick());

        // 统计变化只重建展示，不应该要求重新扫描磁盘。
        assert!(!downloads.library_dirty);
        assert!(downloads.library_view_dirty);
        assert_eq!(downloads.tasks[0].record.uploaded_bytes, 3048);
        assert_eq!(downloads.tasks[0].record.upload_bytes_per_second, 64);
        assert_eq!(downloads.tasks[0].record.peers, 2);
        assert_eq!(downloads.tasks[0].record.leechers, 1);

        downloads.rebuild_library_view();
        let groups: serde_json::Value =
            serde_json::from_str(&downloads.library_json).expect("library json");
        let item = &groups[0]["items"][0];
        assert_eq!(item["seeding"], true);
        assert_eq!(item["uploaded_bytes"], 3048);
        assert_eq!(item["upload_bytes_per_second"], 64);
        assert_eq!(item["peers"], 2);
        assert!(!downloads.library_view_dirty);
    }

    #[test]
    fn seeding_peer_changes_survive_the_refresh_throttle() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut downloads = Downloads {
            path: dir.path().join("downloads.json"),
            tasks: Vec::new(),
            history: Vec::new(),
            foreground: ForegroundTransfers::default(),
            download_limit_bps: None,
            upload_limit_bps: None,
            json: TaskJsonCache::default(),
            resources: Vec::new(),
            library_json: String::from("[]"),
            cache_keys: HashSet::new(),
            library_dirty: false,
            library_view_dirty: false,
            library_scan: None,
            seed_refreshed_at: Instant::now(),
            seed_stats_dirty: false,
            dirty: false,
            saved_at: Instant::now(),
        };
        let record = task_record(
            "magnet:?xt=urn:btih:seed-peers",
            42,
            DownloadStatus::Seeding,
        );
        let progress = || {
            Arc::new(Mutex::new(vec![BtEvent::Progress {
                bytes: 100,
                total_bytes: 100,
                bytes_per_second: 0,
                uploaded_bytes: 0,
                upload_bytes_per_second: 0,
                peers: 3,
                leechers: 2,
                listen_port: 43937,
                tracker_count: 3,
                dht_enabled: true,
                dht_nodes: 12,
                finished: true,
            }]))
        };
        downloads.tasks.push(Task {
            record,
            session: None,
            events: progress(),
            upload_base: 0,
        });

        // 节流窗口内先记录 peer 变化，不立即重建缓存库。
        assert!(downloads.tick());
        assert!(!downloads.library_dirty);
        assert!(downloads.seed_stats_dirty);
        assert_eq!(downloads.tasks[0].record.peers, 3);
        assert_eq!(downloads.tasks[0].record.leechers, 2);

        // 即使 peer 数不再变化，窗口过后也要补一次刷新。
        downloads.seed_refreshed_at = Instant::now() - Duration::from_secs(2);
        downloads.tasks[0].events = progress();
        assert!(downloads.tick());
        assert!(!downloads.library_dirty);
        assert!(downloads.library_view_dirty);
        assert!(!downloads.seed_stats_dirty);
    }

    #[test]
    fn shutdown_keeps_the_seed_on_restart_intent() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut downloads = Downloads {
            path: dir.path().join("downloads.json"),
            tasks: Vec::new(),
            history: Vec::new(),
            foreground: ForegroundTransfers::default(),
            download_limit_bps: None,
            upload_limit_bps: None,
            json: TaskJsonCache::default(),
            resources: Vec::new(),
            library_json: String::from("[]"),
            cache_keys: HashSet::new(),
            library_dirty: false,
            library_view_dirty: false,
            library_scan: None,
            seed_refreshed_at: Instant::now(),
            seed_stats_dirty: false,
            dirty: false,
            saved_at: Instant::now(),
        };
        let mut record = task_record(
            "magnet:?xt=urn:btih:seed-shutdown",
            42,
            DownloadStatus::Seeding,
        );
        record.uploaded_bytes = 8192;
        downloads.tasks.push(Task {
            record,
            session: None,
            events: Arc::new(Mutex::new(Vec::new())),
            upload_base: 0,
        });

        downloads.shutdown();

        let record = &downloads.tasks[0].record;
        assert_eq!(record.status, DownloadStatus::Complete);
        assert!(record.seed_on_restart);
        assert_eq!(record.uploaded_bytes, 8192);
        assert_eq!(record.upload_bytes_per_second, 0);
    }

    #[test]
    fn shutdown_during_verification_keeps_the_seed_intent() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut downloads = Downloads {
            path: dir.path().join("downloads.json"),
            tasks: Vec::new(),
            history: Vec::new(),
            foreground: ForegroundTransfers::default(),
            download_limit_bps: None,
            upload_limit_bps: None,
            json: TaskJsonCache::default(),
            resources: Vec::new(),
            library_json: String::from("[]"),
            cache_keys: HashSet::new(),
            library_dirty: false,
            library_view_dirty: false,
            library_scan: None,
            seed_refreshed_at: Instant::now(),
            seed_stats_dirty: false,
            dirty: false,
            saved_at: Instant::now(),
        };
        let record = task_record(
            "magnet:?xt=urn:btih:verify-shutdown",
            42,
            DownloadStatus::Verifying,
        );
        downloads.tasks.push(Task {
            record,
            session: None,
            events: Arc::new(Mutex::new(Vec::new())),
            upload_base: 0,
        });

        downloads.shutdown();

        let record = &downloads.tasks[0].record;
        assert_eq!(record.status, DownloadStatus::Complete);
        assert!(record.seed_on_restart);
    }

    #[test]
    fn manual_seed_rejects_an_empty_source() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut downloads = Downloads {
            path: dir.path().join("downloads.json"),
            tasks: Vec::new(),
            history: Vec::new(),
            foreground: ForegroundTransfers::default(),
            download_limit_bps: None,
            upload_limit_bps: None,
            json: TaskJsonCache::default(),
            resources: Vec::new(),
            library_json: String::from("[]"),
            cache_keys: HashSet::new(),
            library_dirty: false,
            library_view_dirty: false,
            library_scan: None,
            seed_refreshed_at: Instant::now(),
            seed_stats_dirty: false,
            dirty: false,
            saved_at: Instant::now(),
        };
        let started = downloads.start_seeding(DownloadDraft {
            media: MediaRef {
                episode: 1.0,
                ..MediaRef::default()
            },
            file_name: "show-01.mkv".to_owned(),
        });

        assert!(!started);
        assert!(downloads.tasks.is_empty());
    }

    #[test]
    fn failed_seed_returns_to_complete_without_reseeding() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut downloads = Downloads {
            path: dir.path().join("downloads.json"),
            tasks: Vec::new(),
            history: Vec::new(),
            foreground: ForegroundTransfers::default(),
            download_limit_bps: None,
            upload_limit_bps: None,
            json: TaskJsonCache::default(),
            resources: Vec::new(),
            library_json: String::from("[]"),
            cache_keys: HashSet::new(),
            library_dirty: false,
            library_view_dirty: false,
            library_scan: None,
            seed_refreshed_at: Instant::now(),
            seed_stats_dirty: false,
            dirty: false,
            saved_at: Instant::now(),
        };
        let record = task_record("magnet:?xt=urn:btih:seed-fail", 42, DownloadStatus::Seeding);
        let events = Arc::new(Mutex::new(vec![BtEvent::Failed(String::from("网络错误"))]));
        downloads.tasks.push(Task {
            record,
            session: None,
            events,
            upload_base: 0,
        });

        assert!(downloads.tick());

        let record = &downloads.tasks[0].record;
        assert_eq!(record.status, DownloadStatus::Complete);
        assert!(!record.seed_on_restart);
        assert!(record.note.contains("做种已停止"));
        assert!(downloads.library_dirty);
    }

    #[test]
    fn background_scan_populates_library_on_tick() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut downloads = empty_downloads(&dir);
        downloads.library_dirty = true;
        let resource = cached_resource("magnet:?xt=urn:btih:scan-bg", "scan-bg", "Show");
        let (tx, rx) = mpsc::channel();
        tx.send(LibraryScanResult {
            resources: vec![resource],
            task_complete: HashMap::new(),
        })
        .expect("send scan result");
        downloads.library_scan = Some(LibraryScan {
            rx,
            reconcile_tasks: false,
        });

        assert!(!downloads.tick());
        assert!(!downloads.library_dirty);
        let groups: serde_json::Value =
            serde_json::from_str(downloads.library_json()).expect("library json");
        assert_eq!(groups.as_array().map(Vec::len), Some(1));
    }

    #[test]
    fn background_scan_reconciles_restored_active_task() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut downloads = empty_downloads(&dir);
        let source = "magnet:?xt=urn:btih:scan-reconcile";
        let task = task(source, DownloadStatus::Downloading);
        let task_id = task.record.id.clone();
        downloads.tasks.push(task);
        let (tx, rx) = mpsc::channel();
        tx.send(LibraryScanResult {
            resources: Vec::new(),
            task_complete: HashMap::from([(task_id, false)]),
        })
        .expect("send scan result");
        downloads.library_scan = Some(LibraryScan {
            rx,
            reconcile_tasks: true,
        });

        downloads.tick();

        let record = &downloads.tasks[0].record;
        assert_eq!(record.status, DownloadStatus::Interrupted);
        assert_eq!(record.error, "上次退出时下载未完成");
        assert!(!downloads.library_dirty);
    }

    #[test]
    fn progress_only_history_change_does_not_rescan_library() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut downloads = Downloads {
            path: dir.path().join("downloads.json"),
            tasks: Vec::new(),
            history: Vec::new(),
            foreground: ForegroundTransfers::default(),
            download_limit_bps: None,
            upload_limit_bps: None,
            json: TaskJsonCache::default(),
            resources: Vec::new(),
            library_json: String::from("[]"),
            cache_keys: HashSet::new(),
            library_dirty: false,
            library_view_dirty: false,
            library_scan: None,
            seed_refreshed_at: Instant::now(),
            seed_stats_dirty: false,
            dirty: false,
            saved_at: Instant::now(),
        };

        downloads.set_history(&[history_item("magnet:?xt=urn:btih:history", 7, "Other")]);
        assert!(downloads.library_view_dirty);

        downloads.library_view_dirty = false;
        let mut advanced = history_item("magnet:?xt=urn:btih:history", 7, "Other");
        advanced.position += 30;
        advanced.updated_at += 30;
        downloads.set_history(&[advanced]);
        assert!(!downloads.library_view_dirty);

        downloads.set_history(&[history_item("magnet:?xt=urn:btih:history", 7, "Renamed")]);
        assert!(downloads.library_view_dirty);
    }

    #[test]
    fn task_json_is_reused_until_a_visible_field_changes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut downloads = empty_downloads(&dir);
        downloads.tasks.push(task(
            "magnet:?xt=urn:btih:json-cache",
            DownloadStatus::Downloading,
        ));

        let initial = downloads.json().to_owned();
        assert_eq!(downloads.json.rebuilds, 1);
        assert!(initial.contains("\"bytes\":100"));

        assert!(!downloads.tick());
        assert_eq!(downloads.json().to_owned(), initial);
        assert_eq!(downloads.json.rebuilds, 1);

        downloads.tasks[0].events = Arc::new(Mutex::new(vec![BtEvent::Progress {
            bytes: 250,
            total_bytes: 1000,
            bytes_per_second: 10,
            uploaded_bytes: 0,
            upload_bytes_per_second: 0,
            peers: 0,
            leechers: 0,
            listen_port: 0,
            tracker_count: 0,
            dht_enabled: false,
            dht_nodes: 0,
            finished: false,
        }]));
        assert!(downloads.tick());
        assert!(downloads.json.dirty);

        let updated = downloads.json().to_owned();
        assert_ne!(updated, initial);
        assert!(updated.contains("\"bytes\":250"));
        assert_eq!(downloads.json.rebuilds, 2);
        assert!(!downloads.json.dirty);
    }

    #[test]
    fn task_json_invalidates_when_the_task_list_changes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut downloads = empty_downloads(&dir);
        let record = task_record(
            "magnet:?xt=urn:btih:json-list",
            42,
            DownloadStatus::Downloading,
        );
        let id = record.id.clone();
        downloads.tasks.push(Task {
            record,
            session: None,
            events: Arc::new(Mutex::new(Vec::new())),
            upload_base: 0,
        });
        assert!(downloads.json().contains("\"downloading\""));

        downloads.cancel(&id);

        assert!(downloads.json.dirty);
        let updated = downloads.json().to_owned();
        assert!(updated.contains("\"cancelled\""));
        assert_eq!(downloads.json.rebuilds, 2);
    }

    #[test]
    fn removing_one_cached_file_only_drops_its_own_task() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = bt_config(dir.path());
        fs::create_dir_all(&config.download_dir).expect("download dir");
        let first = config.download_dir.join("show-a-01.mkv");
        let second = config.download_dir.join("show-b-01.mkv");
        fs::write(&first, b"a").expect("first");
        fs::write(&second, b"b").expect("second");

        let mut downloads = empty_downloads(&dir);
        downloads
            .tasks
            .push(task("magnet:?xt=urn:btih:a", DownloadStatus::Complete));
        downloads
            .tasks
            .push(task("magnet:?xt=urn:btih:b", DownloadStatus::Complete));

        let first_clone = first.clone();
        let second_clone = second.clone();
        downloads.remove_cached_with(&config, first.to_str().unwrap(), |record| {
            if record.media.source.ends_with(":a") {
                Some(first_clone.clone())
            } else {
                Some(second_clone.clone())
            }
        });

        assert!(!first.exists());
        assert!(second.exists());
        assert_eq!(downloads.tasks.len(), 1);
        assert!(downloads.tasks[0].record.media.source.ends_with(":b"));
    }

    #[test]
    fn startup_restore_keeps_paused_and_complete_statuses() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = bt_config(dir.path());
        let mut downloads = empty_downloads(&dir);
        for (source, status) in [
            ("magnet:?xt=urn:btih:paused", DownloadStatus::Paused),
            ("magnet:?xt=urn:btih:complete", DownloadStatus::Complete),
            ("magnet:?xt=urn:btih:active", DownloadStatus::Downloading),
        ] {
            downloads.tasks.push(task(source, status));
        }
        downloads.save_now();

        let restored = Downloads::load_from(downloads.path.clone(), &config);

        assert_eq!(restored.tasks[0].record.status, DownloadStatus::Paused);
        assert_eq!(restored.tasks[1].record.status, DownloadStatus::Complete);
        assert_eq!(restored.tasks[2].record.status, DownloadStatus::Interrupted);
        assert_eq!(restored.tasks[2].record.error, "上次退出时下载未完成");
    }
}

fn default_path() -> PathBuf {
    store::state_path("MOCHI_DOWNLOADS_FILE", "downloads.json")
}

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QString, json, READ, NOTIFY = changed)]
        #[qproperty(QString, library_json, cxx_name = "libraryJson", READ, NOTIFY = changed)]
        #[qproperty(i32, active_count, cxx_name = "activeCount", READ, NOTIFY = changed)]
        #[qproperty(i32, resumable_count, cxx_name = "resumableCount", READ, NOTIFY = changed)]
        #[qproperty(i32, total_count, cxx_name = "totalCount", READ, NOTIFY = changed)]
        #[qproperty(i32, seeding_count, cxx_name = "seedingCount", READ, NOTIFY = changed)]
        #[qproperty(i32, paused_seed_count, cxx_name = "pausedSeedCount", READ, NOTIFY = changed)]
        #[qproperty(f64, seed_uploaded_bytes, cxx_name = "seedUploadedBytes", READ, NOTIFY = changed)]
        #[qproperty(f64, seed_uploaded_speed, cxx_name = "seedUploadedSpeed", READ, NOTIFY = changed)]
        type Downloads = super::DownloadsRust;

        #[qsignal]
        fn changed(self: Pin<&mut Self>);

        #[qinvokable]
        fn tick(self: Pin<&mut Self>);

        #[qinvokable]
        fn refresh(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "refreshLibrary"]
        fn refresh_library(self: Pin<&mut Self>);

        #[qinvokable]
        fn cancel(self: Pin<&mut Self>, id: QString);

        #[qinvokable]
        #[cxx_name = "pauseAll"]
        fn pause_all(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "resumeAll"]
        fn resume_all(self: Pin<&mut Self>);

        #[qinvokable]
        fn resume(self: Pin<&mut Self>, id: QString);

        #[qinvokable]
        #[cxx_name = "downloadCached"]
        fn download_cached(
            self: Pin<&mut Self>,
            source: QString,
            episode: f64,
            title: QString,
            subject_id: i32,
            subject_title: QString,
            episode_label: QString,
            cover: QString,
            file_name: QString,
        );

        #[qinvokable]
        #[cxx_name = "seedCached"]
        fn seed_cached(
            self: Pin<&mut Self>,
            source: QString,
            episode: f64,
            title: QString,
            subject_id: i32,
            subject_title: QString,
            episode_label: QString,
            cover: QString,
            file_name: QString,
        );

        #[qinvokable]
        fn remove(self: Pin<&mut Self>, id: QString, delete_files: bool);

        #[qinvokable]
        #[cxx_name = "removeCached"]
        fn remove_cached(self: Pin<&mut Self>, path: QString);

        #[qinvokable]
        fn shutdown(self: &Self);
    }
}

pub struct DownloadsRust {
    json: QString,
    library_json: QString,
    active_count: i32,
    resumable_count: i32,
    total_count: i32,
    seeding_count: i32,
    paused_seed_count: i32,
    seed_uploaded_bytes: f64,
    seed_uploaded_speed: f64,
    view_revision: u64,
}

impl Default for DownloadsRust {
    fn default() -> Self {
        let mut rust = Self {
            json: QString::from("[]"),
            library_json: QString::from("[]"),
            active_count: 0,
            resumable_count: 0,
            total_count: 0,
            seeding_count: 0,
            paused_seed_count: 0,
            seed_uploaded_bytes: 0.0,
            seed_uploaded_speed: 0.0,
            view_revision: 0,
        };
        rust.sync();
        rust
    }
}

impl DownloadsRust {
    fn sync(&mut self) {
        let mut manager = service()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        manager.ensure_library_view();
        let json_changed = self.json.to_string() != manager.json();
        let library_changed = self.library_json.to_string() != manager.library_json();
        if json_changed {
            self.json = QString::from(manager.json());
        }
        if library_changed {
            self.library_json = QString::from(manager.library_json());
        }
        self.active_count = manager.active_count();
        self.resumable_count = manager.resumable_count();
        self.total_count = manager.total_count();
        self.seeding_count = manager.seeding_count();
        self.paused_seed_count = manager.paused_seed_count();
        self.seed_uploaded_bytes = manager.seed_uploaded_bytes();
        self.seed_uploaded_speed = manager.seed_uploaded_speed();
        self.view_revision = manager.view_revision();
    }
}

impl qobject::Downloads {
    fn notify(mut self: Pin<&mut Self>) {
        self.as_mut().changed();
    }

    fn sync_props_from(mut self: Pin<&mut Self>, manager: &mut Downloads) {
        manager.ensure_library_view();
        let mut rust = self.as_mut().rust_mut();
        if rust.json.to_string() != manager.json() {
            rust.json = QString::from(manager.json());
        }
        if rust.library_json.to_string() != manager.library_json() {
            rust.library_json = QString::from(manager.library_json());
        }
        rust.active_count = manager.active_count();
        rust.resumable_count = manager.resumable_count();
        rust.total_count = manager.total_count();
        rust.seeding_count = manager.seeding_count();
        rust.paused_seed_count = manager.paused_seed_count();
        rust.seed_uploaded_bytes = manager.seed_uploaded_bytes();
        rust.seed_uploaded_speed = manager.seed_uploaded_speed();
        rust.view_revision = manager.view_revision();
    }

    fn sync_props(mut self: Pin<&mut Self>) {
        let mut manager = service()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.as_mut().sync_props_from(&mut manager);
    }

    pub fn tick(mut self: Pin<&mut Self>) {
        let mut manager = service()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let changed = manager.tick();
        let stale = self.as_ref().rust().view_revision != manager.view_revision();
        let needs_sync = changed || stale;
        if needs_sync {
            self.as_mut().sync_props_from(&mut manager);
        }
        drop(manager);
        if needs_sync {
            self.as_mut().notify();
        }
    }

    pub fn refresh(mut self: Pin<&mut Self>) {
        {
            let mut manager = service()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            manager.refresh_library();
        }
        self.as_mut().sync_props();
        self.as_mut().notify();
    }

    pub fn refresh_library(mut self: Pin<&mut Self>) {
        self.as_mut().refresh();
    }

    pub fn cancel(mut self: Pin<&mut Self>, id: QString) {
        {
            let mut manager = service()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            manager.cancel(&id.to_string());
        }
        self.as_mut().sync_props();
        self.as_mut().notify();
    }

    pub fn pause_all(mut self: Pin<&mut Self>) {
        {
            let mut manager = service()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            manager.pause_all();
        }
        self.as_mut().sync_props();
        self.as_mut().notify();
    }

    pub fn resume_all(mut self: Pin<&mut Self>) {
        {
            let mut manager = service()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            manager.resume_all();
        }
        self.as_mut().sync_props();
        self.as_mut().notify();
    }

    pub fn resume(mut self: Pin<&mut Self>, id: QString) {
        {
            let mut manager = service()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            manager.resume(&id.to_string());
        }
        self.as_mut().sync_props();
        self.as_mut().notify();
    }

    pub fn download_cached(
        mut self: Pin<&mut Self>,
        source: QString,
        episode: f64,
        title: QString,
        subject_id: i32,
        subject_title: QString,
        episode_label: QString,
        cover: QString,
        file_name: QString,
    ) {
        {
            let mut manager = service()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            manager.enqueue(DownloadDraft {
                media: MediaRef {
                    source: source.to_string(),
                    title: title.to_string(),
                    subject_title: subject_title.to_string(),
                    subject_id,
                    episode,
                    episode_type: 0,
                    episode_id: 0,
                    episode_label: episode_label.to_string(),
                    cover: cover.to_string(),
                    ..MediaRef::default()
                },
                file_name: file_name.to_string(),
            });
        }
        self.as_mut().sync_props();
        self.as_mut().notify();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn seed_cached(
        mut self: Pin<&mut Self>,
        source: QString,
        episode: f64,
        title: QString,
        subject_id: i32,
        subject_title: QString,
        episode_label: QString,
        cover: QString,
        file_name: QString,
    ) {
        {
            let mut manager = service()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            manager.start_seeding(DownloadDraft {
                media: MediaRef {
                    source: source.to_string(),
                    title: title.to_string(),
                    subject_title: subject_title.to_string(),
                    subject_id,
                    episode,
                    episode_type: 0,
                    episode_id: 0,
                    episode_label: episode_label.to_string(),
                    cover: cover.to_string(),
                    ..MediaRef::default()
                },
                file_name: file_name.to_string(),
            });
        }
        self.as_mut().sync_props();
        self.as_mut().notify();
    }

    pub fn remove(mut self: Pin<&mut Self>, id: QString, delete_files: bool) {
        {
            let mut manager = service()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            manager.remove(&id.to_string(), delete_files);
        }
        self.as_mut().sync_props();
        self.as_mut().notify();
    }

    pub fn remove_cached(mut self: Pin<&mut Self>, path: QString) {
        {
            let mut manager = service()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            manager.remove_cached(&path.to_string());
        }
        self.as_mut().sync_props();
        self.as_mut().notify();
    }

    pub fn shutdown(&self) {
        if let Ok(mut manager) = service().lock() {
            manager.shutdown();
        }
    }
}
