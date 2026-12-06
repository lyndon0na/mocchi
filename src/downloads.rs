//! 后台下载任务：BT 会话脱离播放器生命周期，界面只负责显示与操作。
//!
//! 任务元数据写到 state 目录；进程退出时下载会停，下次启动显示为「已中断」，
//! 可以在下载页继续。已下载的文件仍由 `ani-bt` 的缓存目录管理。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use ani_bt::{
    cache_key, cached_file, cached_resources, local_cache, CacheIndex, CachedResource,
    Config as BtConfig, Event as BtEvent, Session as BtSession,
};
use cxx_qt::CxxQtType;
use cxx_qt_lib::QString;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::history::HistoryItem;
use crate::media::{fnv1a, MediaRef};
use crate::player_prefs::{kbps_to_bps, PlayerPrefsStore};
use crate::store;

const STORE_VERSION: u32 = 1;
const SAVE_INTERVAL: Duration = Duration::from_secs(1);
const UPLOAD_ACTIVITY_HOLD: Duration = Duration::from_secs(5);
const DOWNLOAD_ACTIVITY_HOLD: Duration = Duration::from_secs(5);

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
    /// 最近一次实际上传出现的时间；用于在限速分配时识别真正有流量的会话。
    #[serde(skip)]
    upload_active_until: Option<Instant>,
    /// 最近一次实际下载出现的时间；短暂停顿仍视为活跃，避免额度来回抖动。
    #[serde(skip)]
    download_active_until: Option<Instant>,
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

/// 播放器当前占用带宽的前台传输；后台 BT 任务由下载管理器自行统计。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ForegroundTransfers {
    pub bt_download: bool,
    pub bt_upload: bool,
    pub bt_upload_active: bool,
    pub pikpak_download: bool,
    pub bt_upload_bytes_per_second: u64,
}

/// 全局限速分给播放器各传输链路的份额。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BandwidthShares {
    pub player_download: Option<u32>,
    pub player_upload: Option<u32>,
}

/// 按链路活跃度分配额度：活跃链路共享主要额度，空闲链路只保留探测额度。
///
/// 这里按活跃集合而不是瞬时速度比例分配，避免每次测速波动都改写 rqbit
/// 限额并重置令牌桶。所有分额之和不会超过 `total`。
fn split_reclaimed_bandwidth(total: Option<u32>, slots: &[Option<bool>]) -> Vec<Option<u32>> {
    let Some(total) = total else {
        return vec![None; slots.len()];
    };
    let legs = slots.iter().filter(|slot| slot.is_some()).count();
    if legs == 0 {
        return vec![None; slots.len()];
    }
    let probe = (u64::from(total) / (legs as u64 * 64)).max(1);
    let idle = slots.iter().filter(|slot| **slot == Some(false)).count();
    let active = legs - idle;
    let idle_budget = probe.saturating_mul(idle as u64).min(u64::from(total));
    let idle_share = idle_budget.checked_div(idle as u64).unwrap_or(0);
    let active_budget = u64::from(total).saturating_sub(idle_share.saturating_mul(idle as u64));
    let active_share = active_budget.checked_div(active as u64).unwrap_or(0);
    slots
        .iter()
        .map(|slot| {
            slot.map(|active_slot| {
                let share = if active_slot {
                    active_share
                } else {
                    idle_share
                };
                u32::try_from(share).unwrap_or(u32::MAX)
            })
        })
        .collect()
}

fn split_download_bandwidth(total: Option<u32>, slots: &[Option<bool>]) -> Vec<Option<u32>> {
    split_reclaimed_bandwidth(total, slots)
}

fn split_upload_bandwidth(total: Option<u32>, slots: &[Option<bool>]) -> Vec<Option<u32>> {
    split_reclaimed_bandwidth(total, slots)
}

fn download_task_active(record: &TaskRecord, now: Instant) -> bool {
    record.bytes_per_second > 0
        || record
            .download_active_until
            .is_some_and(|until| until > now)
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
    #[cfg(test)]
    rebuilds: usize,
}

impl Default for TaskJsonCache {
    fn default() -> Self {
        Self {
            text: String::new(),
            dirty: true,
            #[cfg(test)]
            rebuilds: 0,
        }
    }
}

pub struct Downloads {
    path: PathBuf,
    tasks: Vec<Task>,
    /// 由 `PlayerRust` 推送的当前历史快照，避免缓存库再开一份 `HistoryStore`。
    history: Vec<HistoryItem>,
    foreground: ForegroundTransfers,
    /// 所有 BT 下载与 PikPak 串流共享的下载总量；`None` 表示不限速。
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

impl Downloads {
    fn load() -> Self {
        let config = BtConfig::from_env();
        Self::load_from(default_path(), &config)
    }

    fn load_from(path: PathBuf, config: &BtConfig) -> Self {
        let prefs = PlayerPrefsStore::new().prefs().clone();
        let mut tasks = fs::read(&path)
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
            .unwrap_or_default();

        let cache = CacheIndex::load(config);
        for task in &mut tasks {
            if task.record.status.paused() {
                task.record.bytes_per_second = 0;
                task.record.upload_bytes_per_second = 0;
                continue;
            }
            task.record.paused_seed = false;
            let wants_seed = task.record.seed_on_restart
                || task.record.status.seeding()
                || task.record.status.verifying();
            if wants_seed {
                let complete = cache
                    .local_cache(
                        config,
                        &task.record.media.source,
                        task.record.playback_episode(),
                    )
                    .is_complete();
                task.record.bytes_per_second = 0;
                task.record.upload_bytes_per_second = 0;
                task.record.error.clear();
                if complete {
                    task.record.status = DownloadStatus::Verifying;
                    task.record.seed_on_restart = true;
                    task.record.note = String::from("正在校验本地缓存，校验后继续做种");
                } else {
                    task.record.status = DownloadStatus::Complete;
                    task.record.seed_on_restart = false;
                    task.record.note = String::from("本地缓存不完整，未恢复做种");
                }
                continue;
            }
            if !task.record.status.active() {
                continue;
            }
            let complete = cache
                .local_cache(
                    config,
                    &task.record.media.source,
                    task.record.playback_episode(),
                )
                .is_complete();
            if complete {
                task.record.status = DownloadStatus::Complete;
                task.record.bytes_per_second = 0;
                task.record.upload_bytes_per_second = 0;
                task.record.error.clear();
                task.record.note = String::from("本地缓存完整");
            } else {
                task.record.status = DownloadStatus::Interrupted;
                task.record.bytes_per_second = 0;
                task.record.upload_bytes_per_second = 0;
                task.record.error = String::from("上次退出时下载未完成");
            }
        }

        let mut downloads = Self {
            path,
            tasks,
            history: Vec::new(),
            foreground: ForegroundTransfers::default(),
            download_limit_bps: kbps_to_bps(prefs.download_limit_kbps),
            upload_limit_bps: kbps_to_bps(prefs.upload_limit_kbps),
            json: TaskJsonCache::default(),
            resources: Vec::new(),
            library_json: String::from("[]"),
            cache_keys: HashSet::new(),
            library_dirty: true,
            library_view_dirty: false,
            seed_refreshed_at: Instant::now(),
            seed_stats_dirty: false,
            dirty: false,
            saved_at: Instant::now(),
        };
        downloads.resume_seeding_sessions();
        downloads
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
            let session_config = self.bt_config(false, true);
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
                task.record.upload_active_until = None;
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
        self.rebalance_bandwidth();
    }

    /// 接收播放器当前的内存历史；只有影响缓存归组的字段变化时才标脏，
    /// 避免播放进度更新触发全量缓存扫描。归组变化只重建展示，磁盘快照仍有效。
    pub fn set_history(&mut self, items: Vec<HistoryItem>) {
        if !same_library_owners(&self.history, &items) {
            self.library_view_dirty = true;
        }
        self.history = items;
    }

    pub fn set_download_limit_bps(&mut self, limit: Option<u32>) {
        self.download_limit_bps = limit;
        self.rebalance_bandwidth();
    }

    pub fn set_upload_limit_bps(&mut self, limit: Option<u32>) {
        self.upload_limit_bps = limit;
        self.rebalance_bandwidth();
    }

    /// 更新播放器前台传输状态，并按全局总量重新分配所有活跃链路。
    pub fn plan_bandwidth(&mut self, foreground: ForegroundTransfers) -> BandwidthShares {
        self.foreground = foreground;
        self.rebalance_bandwidth()
    }

    /// 下载额度优先分给近期有实际下载速度的链路；上传额度由近期有实际上传
    /// 的会话共享。空闲链路只保留探测额度，避免它们占住份额导致活跃链路跑不满。
    pub fn rebalance_bandwidth(&mut self) -> BandwidthShares {
        let foreground = self.foreground;
        let now = Instant::now();
        let mut download_slots = self
            .tasks
            .iter()
            .map(|task| {
                task.record
                    .status
                    .active()
                    .then_some(download_task_active(&task.record, now))
            })
            .collect::<Vec<_>>();
        let background_downloads = download_slots.len();
        download_slots.push(foreground.bt_download.then_some(true));
        download_slots.push(foreground.pikpak_download.then_some(true));
        let download_shares = split_download_bandwidth(self.download_limit_bps, &download_slots);
        let mut upload_slots = self
            .tasks
            .iter()
            .map(|task| {
                task.record.status.running().then_some(
                    task.record
                        .upload_active_until
                        .is_some_and(|until| until > now),
                )
            })
            .collect::<Vec<_>>();
        upload_slots.push(foreground.bt_upload.then_some(foreground.bt_upload_active));
        let upload_shares = split_upload_bandwidth(self.upload_limit_bps, &upload_slots);

        for (index, task) in self.tasks.iter().enumerate() {
            let Some(session) = task.session.as_ref() else {
                continue;
            };
            session.set_download_limit_bps(download_shares[index]);
            session.set_upload_limit_bps(upload_shares[index]);
        }

        BandwidthShares {
            player_download: download_shares[background_downloads..]
                .iter()
                .flatten()
                .copied()
                .min(),
            player_upload: upload_shares.last().copied().flatten(),
        }
    }

    fn bt_config(&self, download: bool, upload: bool) -> BtConfig {
        let mut config = BtConfig::from_env();
        let foreground = self.foreground;
        let now = Instant::now();
        let mut download_slots = self
            .tasks
            .iter()
            .filter(|task| task.session.is_some() && task.record.status.active())
            .map(|task| Some(download_task_active(&task.record, now)))
            .collect::<Vec<_>>();
        if foreground.bt_download {
            download_slots.push(Some(true));
        }
        if foreground.pikpak_download {
            download_slots.push(Some(true));
        }
        if download {
            // 新会话先按活跃链路启动，之后若没有实际下载速度会退回探测额度。
            download_slots.push(Some(true));
        }
        let mut upload_slots = self
            .tasks
            .iter()
            .filter(|task| task.record.status.running())
            .map(|task| {
                Some(
                    task.record
                        .upload_active_until
                        .is_some_and(|until| until > now),
                )
            })
            .collect::<Vec<_>>();
        if foreground.bt_upload {
            upload_slots.push(Some(foreground.bt_upload_active));
        }
        if upload {
            upload_slots.push(Some(false));
        }
        let upload_share = split_upload_bandwidth(self.upload_limit_bps, &upload_slots)
            .last()
            .copied()
            .flatten();
        config.download_limit_bps = if download {
            split_download_bandwidth(self.download_limit_bps, &download_slots)
                .last()
                .copied()
                .flatten()
        } else {
            None
        };
        config.upload_limit_bps = if upload { upload_share } else { None };
        config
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
            task.record.upload_active_until = None;
            task.record.media = draft.media;
            if !draft.file_name.is_empty() {
                task.record.file_name = draft.file_name;
            }
            task.record.status = if task.record.file_name.is_empty() {
                DownloadStatus::Preparing
            } else {
                DownloadStatus::Downloading
            };
            task.record.download_active_until = Some(Instant::now() + DOWNLOAD_ACTIVITY_HOLD);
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
                    upload_active_until: None,
                    download_active_until: Some(Instant::now() + DOWNLOAD_ACTIVITY_HOLD),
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
        self.rebalance_bandwidth();
        self.save_now();
        id
    }

    /// 排空任务事件；返回界面是否需要重画。
    pub fn tick(&mut self) -> bool {
        // 做种进度按 250ms 推送；缓存库重建要扫磁盘，限制到约每秒一次。
        let refresh_seed_stats = self.seed_refreshed_at.elapsed() >= SAVE_INTERVAL;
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
                                task.record.download_active_until =
                                    Some(Instant::now() + DOWNLOAD_ACTIVITY_HOLD);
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
                            task.record.download_active_until =
                                Some(Instant::now() + DOWNLOAD_ACTIVITY_HOLD);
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
                        if uploaded_total > task.record.uploaded_bytes
                            || upload_bytes_per_second > 0
                        {
                            task.record.upload_active_until =
                                Some(Instant::now() + UPLOAD_ACTIVITY_HOLD);
                        }
                        if bytes_per_second > 0 {
                            task.record.download_active_until =
                                Some(Instant::now() + DOWNLOAD_ACTIVITY_HOLD);
                        }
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
                            task.record.download_active_until =
                                Some(Instant::now() + DOWNLOAD_ACTIVITY_HOLD);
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
        self.rebalance_bandwidth();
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
    pub fn refresh_library(&mut self) {
        let resources = cached_resources(&BtConfig::from_env());
        self.apply_library_snapshot(resources);
    }

    fn apply_library_snapshot(&mut self, resources: Vec<CachedResource>) {
        self.resources = resources;
        self.rebuild_library_view();
        self.library_dirty = false;
        self.seed_stats_dirty = false;
        self.seed_refreshed_at = Instant::now();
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
    }

    fn ensure_library_view(&mut self) {
        if self.library_dirty {
            self.refresh_library();
        } else if self.library_view_dirty {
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
            owners
                .entry(cache_key(&record.media.source))
                .or_insert_with(|| CacheOwner {
                    source: record.media.source.clone(),
                    title: record.media.title.clone(),
                    subject_title: record.media.subject_title.clone(),
                    subject_id: record.media.subject_id,
                    cover: record.media.cover.clone(),
                });
        }
        for item in history {
            owners
                .entry(cache_key(&item.media.source))
                .or_insert_with(|| CacheOwner {
                    source: item.media.source.clone(),
                    title: item.media.title.clone(),
                    subject_title: item.media.subject_title.clone(),
                    subject_id: item.media.subject_id,
                    cover: item.media.cover.clone(),
                });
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
            let config = self.bt_config(false, true);
            self.launch_seed_session(index, &config, "正在校验本地缓存，校验后继续做种");
            self.json.dirty = true;
            self.library_dirty = true;
            self.save_now();
            return;
        }
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let config = self.bt_config(true, true);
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
                self.tasks[index].record.upload_active_until = None;
                self.tasks[index].record.status = DownloadStatus::Preparing;
                self.tasks[index].record.download_active_until =
                    Some(Instant::now() + DOWNLOAD_ACTIVITY_HOLD);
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
        self.rebalance_bandwidth();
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
        let config = self.bt_config(false, true);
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
                    upload_active_until: None,
                    download_active_until: None,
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
                    upload_active_until: None,
                    download_active_until: None,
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

    let base = name
        .rsplit(|ch| ch == '/' || ch == '\\')
        .next()
        .unwrap_or(name);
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
    cleaned = cleaned.replace('.', " ").replace('_', " ");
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
            upload_active_until: None,
            download_active_until: None,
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
            download_limit_bps: None,
            upload_limit_bps: None,
        }
    }

    #[test]
    fn global_bandwidth_prioritizes_active_transfer_legs() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut downloads = Downloads {
            path: dir.path().join("downloads.json"),
            tasks: vec![
                task("magnet:?xt=urn:btih:one", DownloadStatus::Downloading),
                task("magnet:?xt=urn:btih:two", DownloadStatus::Downloading),
                task("magnet:?xt=urn:btih:seed", DownloadStatus::Seeding),
            ],
            history: Vec::new(),
            foreground: ForegroundTransfers::default(),
            download_limit_bps: Some(1200),
            upload_limit_bps: Some(900),
            json: TaskJsonCache::default(),
            resources: Vec::new(),
            library_json: String::from("[]"),
            cache_keys: HashSet::new(),
            library_dirty: false,
            library_view_dirty: false,
            seed_refreshed_at: Instant::now(),
            seed_stats_dirty: false,
            dirty: false,
            saved_at: Instant::now(),
        };

        let shares = downloads.plan_bandwidth(ForegroundTransfers {
            bt_download: true,
            bt_upload: true,
            bt_upload_active: true,
            pikpak_download: true,
            bt_upload_bytes_per_second: 0,
        });

        // 下载：两个空闲后台任务只拿探测额度，播放器 BT 和 PikPak 各拿回收后的额度。
        assert_eq!(shares.player_download, Some(596));
        // 上传：三个空闲后台会话只拿探测额度，播放器作为当前唯一活跃链路拿其余额度。
        assert_eq!(shares.player_upload, Some(891));
    }

    #[test]
    fn disabled_bandwidth_does_not_reserve_a_share() {
        assert_eq!(
            split_download_bandwidth(None, &[Some(true), Some(false)]),
            [None, None]
        );
        assert_eq!(
            split_upload_bandwidth(None, &[Some(true), Some(false)]),
            [None, None]
        );
        assert_eq!(
            split_download_bandwidth(Some(10), &[Some(true), Some(true)]),
            [Some(5), Some(5)]
        );
        assert_eq!(
            split_download_bandwidth(Some(10), &[]),
            Vec::<Option<u32>>::new()
        );
    }

    #[test]
    fn download_bandwidth_reclaims_idle_shares() {
        let shares = split_download_bandwidth(Some(3000), &[Some(true), Some(true), Some(false)]);
        assert_eq!(shares, [Some(1492), Some(1492), Some(15)]);
        assert!(
            shares.iter().flatten().copied().sum::<u32>() <= 3000,
            "{shares:?}"
        );
        assert!(shares[0].unwrap() > 3000 / 3);
    }

    #[test]
    fn download_bandwidth_gives_idle_links_a_probe_share() {
        let shares = split_download_bandwidth(Some(2048), &[Some(false), Some(false), Some(false)]);
        assert_eq!(shares, [Some(10), Some(10), Some(10)]);
        assert!(shares.iter().flatten().all(|share| *share > 0));
        assert!(
            shares.iter().flatten().copied().sum::<u32>() <= 2048,
            "{shares:?}"
        );
        assert_eq!(
            split_download_bandwidth(Some(2048), &[None, Some(false)]),
            [None, Some(32)]
        );
    }

    #[test]
    fn download_activity_hold_absorbs_short_speed_dips() {
        let mut record = task_record("magnet:?xt=urn:btih:hold", 42, DownloadStatus::Downloading);
        let now = Instant::now();
        record.download_active_until = Some(now + Duration::from_secs(1));
        assert!(download_task_active(&record, now));

        record.download_active_until = Some(now - Duration::from_secs(1));
        assert!(!download_task_active(&record, now));

        record.bytes_per_second = 1;
        assert!(download_task_active(&record, now));
    }

    #[test]
    fn upload_bandwidth_prioritizes_active_sessions() {
        let shares = split_upload_bandwidth(Some(2048), &[Some(true), Some(false)]);
        assert_eq!(shares, [Some(2032), Some(16)]);
        assert!(
            shares.iter().flatten().copied().sum::<u32>() <= 2048,
            "{shares:?}"
        );

        assert_eq!(
            split_upload_bandwidth(Some(2048), &[Some(false), Some(false)]),
            [Some(16), Some(16)]
        );
        assert_eq!(
            split_upload_bandwidth(Some(2048), &[None, Some(true)]),
            [None, Some(2048)]
        );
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
                bt_upload_active: true,
                bt_upload_bytes_per_second: 128,
                ..ForegroundTransfers::default()
            },
            download_limit_bps: None,
            upload_limit_bps: None,
            json: TaskJsonCache::default(),
            resources: Vec::new(),
            library_json: String::from("[]"),
            cache_keys: HashSet::new(),
            library_dirty: false,
            library_view_dirty: false,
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
        assert!(downloads.tasks[0]
            .record
            .upload_active_until
            .is_some_and(|until| until > Instant::now()));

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
            seed_refreshed_at: Instant::now(),
            seed_stats_dirty: false,
            dirty: false,
            saved_at: Instant::now(),
        };

        downloads.set_history(vec![history_item(
            "magnet:?xt=urn:btih:history",
            7,
            "Other",
        )]);
        assert!(downloads.library_view_dirty);

        downloads.library_view_dirty = false;
        let mut advanced = history_item("magnet:?xt=urn:btih:history", 7, "Other");
        advanced.position += 30;
        advanced.updated_at += 30;
        downloads.set_history(vec![advanced]);
        assert!(!downloads.library_view_dirty);

        downloads.set_history(vec![history_item(
            "magnet:?xt=urn:btih:history",
            7,
            "Renamed",
        )]);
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
    store::state_path("ANI_DOWNLOADS_FILE", "downloads.json")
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
    }
}

impl qobject::Downloads {
    fn notify(mut self: Pin<&mut Self>) {
        self.as_mut().changed();
    }

    fn sync_props(mut self: Pin<&mut Self>) {
        let mut manager = service()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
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
    }

    pub fn tick(mut self: Pin<&mut Self>) {
        let changed = {
            let mut manager = service()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            manager.tick()
        };
        self.as_mut().sync_props();
        if changed {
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
