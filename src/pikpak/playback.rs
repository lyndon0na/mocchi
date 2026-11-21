//! PikPak 播放取链：磁力 → 临时目录 → 秒传 → 文件详情 → 播放直链。
//!
//! 这里不碰界面，也不打印直链。调用方拿到 [`Resolved`] 后应立即交给播放器；
//! 任何一步失败都返回可展示的原因，由播放器决定回退 BT。

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ani_pikpak::{
    sanitize_drive_name, Error, FileInfo, InstantSave, MagnetFile, MagnetListing, PikPakClient,
};
use regex::Regex;
use serde::{Deserialize, Serialize};

/// 秒传文件统一放在 PikPak 根目录下的这个文件夹里。
pub const TEMP_FOLDER: &str = "tmp";

const LISTING_TTL: Duration = Duration::from_secs(10 * 60);
const LISTING_CACHE_LIMIT: usize = 32;
/// 文件 id 跨重启保留 30 天；临时目录被清掉时由 `file_detail` 404 触发重建。
const FILE_TTL: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const FILE_CACHE_LIMIT: usize = 64;
const FILE_STORE_VERSION: u32 = 1;

const VIDEO_EXTS: &[&str] = &[
    "mkv", "mp4", "webm", "avi", "mov", "ts", "m2ts", "m4v", "flv", "wmv",
];

#[derive(Debug, Clone)]
pub struct ResolveRequest {
    pub magnet: String,
    pub episode: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct Resolved {
    /// 选中地址加同族 CDN 兄弟节点；第一个是主地址。
    pub candidates: Vec<String>,
    pub label: String,
    pub file_name: String,
    /// 文件总字节数；本地多连接代理用它划块。
    pub size: u64,
}

/// 磁力解析结果缓存：自动选源先探测前两条，真正播放时复用同一份文件清单。
///
/// `files` 和 `resolved` 会按账号写入 `$XDG_STATE_HOME/ani-qt/pikpak/file-ids.json`；
/// 磁力清单本身只保留在内存里。
pub struct MagnetCache {
    entries: HashMap<String, (Instant, MagnetListing)>,
    files: HashMap<String, CachedFileId>,
    resolved: HashMap<String, ResolvedFile>,
    account: Option<String>,
    path: PathBuf,
}

#[derive(Debug, Clone)]
struct CachedFileId {
    id: String,
    saved_at: u64,
}

#[derive(Debug, Clone)]
struct ResolvedFile {
    file_id: String,
    file_name: String,
    size: u64,
    saved_at: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredFileId {
    key: String,
    id: String,
    saved_at: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredResolvedFile {
    key: String,
    file_id: String,
    file_name: String,
    size: u64,
    saved_at: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct FileStore {
    version: u32,
    account_id: String,
    #[serde(default)]
    files: Vec<StoredFileId>,
    #[serde(default)]
    resolved: Vec<StoredResolvedFile>,
}

impl MagnetCache {
    pub fn new() -> Self {
        Self::at(default_path())
    }

    fn at(path: PathBuf) -> Self {
        Self {
            entries: HashMap::new(),
            files: HashMap::new(),
            resolved: HashMap::new(),
            account: None,
            path,
        }
    }

    /// 会话恢复 / 登录后绑定账号；不同账号不能复用对方的临时文件 id。
    pub fn bind_account(&mut self, account_id: &str) {
        let account_id = account_id.trim();
        if account_id.is_empty() {
            self.clear();
            return;
        }
        if self.account.as_deref() == Some(account_id) {
            return;
        }
        self.entries.clear();
        self.files.clear();
        self.resolved.clear();
        self.account = Some(account_id.to_owned());
        self.load();
    }

    /// 退出登录 / 切换账号时清空内存；磁盘缓存留给下次同账号登录。
    pub fn clear(&mut self) {
        self.entries.clear();
        self.files.clear();
        self.resolved.clear();
        self.account = None;
    }

    fn listing(&mut self, client: &PikPakClient, magnet: &str) -> Result<MagnetListing, Error> {
        if let Some(listing) = self.cached_listing(magnet) {
            return Ok(listing);
        }
        let listing = client.list_magnet_resources(magnet)?;
        self.remember_listing(magnet, listing.clone());
        Ok(listing)
    }

    pub(crate) fn cached_listing(&mut self, magnet: &str) -> Option<MagnetListing> {
        let cached = self
            .entries
            .get(magnet)
            .filter(|(at, _)| at.elapsed() < LISTING_TTL)
            .map(|(_, listing)| listing.clone());
        if cached.is_none() {
            self.entries.remove(magnet);
        }
        cached
    }

    pub(crate) fn remember_listing(&mut self, magnet: &str, listing: MagnetListing) {
        if self.entries.len() >= LISTING_CACHE_LIMIT {
            self.entries.clear();
        }
        self.entries
            .insert(magnet.to_owned(), (Instant::now(), listing));
    }

    fn file_id(&mut self, file: &MagnetFile) -> Option<String> {
        let Some(key) = file_key(file) else {
            return None;
        };
        let now = now_secs();
        let cached = self
            .files
            .get(&key)
            .filter(|entry| now.saturating_sub(entry.saved_at) < FILE_TTL.as_secs())
            .map(|entry| entry.id.clone());
        if cached.is_none() && self.files.remove(&key).is_some() {
            self.persist();
        }
        cached
    }

    fn remember_file(&mut self, file: &MagnetFile, id: &str) {
        let Some(key) = file_key(file) else {
            return;
        };
        if self.files.len() >= FILE_CACHE_LIMIT && !self.files.contains_key(&key) {
            if let Some(oldest) = self
                .files
                .iter()
                .min_by_key(|(_, entry)| entry.saved_at)
                .map(|(key, _)| key.clone())
            {
                self.files.remove(&oldest);
            }
        }
        self.files.insert(
            key,
            CachedFileId {
                id: id.to_owned(),
                saved_at: now_secs(),
            },
        );
        self.persist();
    }

    fn forget_file(&mut self, file: &MagnetFile) {
        let Some(key) = file_key(file) else {
            return;
        };
        if self.files.remove(&key).is_some() {
            self.persist();
        }
    }

    /// 重启后按「磁力 + 集数」直接拿上次的临时文件 id，跳过磁力列表和秒传。
    fn resolved_file(&mut self, magnet: &str, episode: Option<u32>) -> Option<ResolvedFile> {
        let key = resolved_key(magnet, episode);
        let now = now_secs();
        let entry = match self.resolved.get(&key) {
            Some(entry) if now.saturating_sub(entry.saved_at) < FILE_TTL.as_secs() => entry.clone(),
            Some(_) => {
                self.resolved.remove(&key);
                self.persist();
                return None;
            }
            None => return None,
        };
        Some(entry)
    }

    fn remember_resolved(
        &mut self,
        magnet: &str,
        episode: Option<u32>,
        file_id: &str,
        file_name: &str,
        size: u64,
    ) {
        let key = resolved_key(magnet, episode);
        if self.resolved.len() >= FILE_CACHE_LIMIT && !self.resolved.contains_key(&key) {
            if let Some(oldest) = self
                .resolved
                .iter()
                .min_by_key(|(_, entry)| entry.saved_at)
                .map(|(key, _)| key.clone())
            {
                self.resolved.remove(&oldest);
            }
        }
        self.resolved.insert(
            key,
            ResolvedFile {
                file_id: file_id.to_owned(),
                file_name: file_name.to_owned(),
                size,
                saved_at: now_secs(),
            },
        );
        self.persist();
    }

    fn forget_resolved(&mut self, magnet: &str, episode: Option<u32>) {
        let key = resolved_key(magnet, episode);
        if let Some(entry) = self.resolved.remove(&key) {
            self.files.retain(|_, cached| cached.id != entry.file_id);
            self.persist();
        }
    }

    fn load(&mut self) {
        let Some(account) = self.account.as_deref() else {
            return;
        };
        let Ok(bytes) = fs::read(&self.path) else {
            return;
        };
        let Ok(file) = serde_json::from_slice::<FileStore>(&bytes) else {
            return;
        };
        if file.version != FILE_STORE_VERSION || file.account_id != account {
            return;
        }

        let now = now_secs();
        let ttl = FILE_TTL.as_secs();
        let mut files: Vec<StoredFileId> = file
            .files
            .into_iter()
            .filter(|entry| !entry.key.is_empty() && !entry.id.is_empty())
            .filter(|entry| now.saturating_sub(entry.saved_at) < ttl)
            .collect();
        files.sort_by(|left, right| right.saved_at.cmp(&left.saved_at));
        files.truncate(FILE_CACHE_LIMIT);
        self.files = files
            .into_iter()
            .map(|entry| {
                (
                    entry.key,
                    CachedFileId {
                        id: entry.id,
                        saved_at: entry.saved_at,
                    },
                )
            })
            .collect();

        let mut resolved: Vec<StoredResolvedFile> = file
            .resolved
            .into_iter()
            .filter(|entry| !entry.key.is_empty() && !entry.file_id.is_empty())
            .filter(|entry| now.saturating_sub(entry.saved_at) < ttl)
            .collect();
        resolved.sort_by(|left, right| right.saved_at.cmp(&left.saved_at));
        resolved.truncate(FILE_CACHE_LIMIT);
        self.resolved = resolved
            .into_iter()
            .map(|entry| {
                (
                    entry.key,
                    ResolvedFile {
                        file_id: entry.file_id,
                        file_name: entry.file_name,
                        size: entry.size,
                        saved_at: entry.saved_at,
                    },
                )
            })
            .collect();
    }

    fn persist(&self) {
        let Some(account) = self.account.as_deref() else {
            return;
        };
        let parent = self
            .path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        if let Err(error) = fs::create_dir_all(parent) {
            eprintln!("[ani-qt] 创建 PikPak 文件 id 缓存目录失败：{error}");
            return;
        }

        let mut files: Vec<StoredFileId> = self
            .files
            .iter()
            .map(|(key, entry)| StoredFileId {
                key: key.clone(),
                id: entry.id.clone(),
                saved_at: entry.saved_at,
            })
            .collect();
        files.sort_by(|left, right| right.saved_at.cmp(&left.saved_at));
        files.truncate(FILE_CACHE_LIMIT);

        let mut resolved: Vec<StoredResolvedFile> = self
            .resolved
            .iter()
            .map(|(key, entry)| StoredResolvedFile {
                key: key.clone(),
                file_id: entry.file_id.clone(),
                file_name: entry.file_name.clone(),
                size: entry.size,
                saved_at: entry.saved_at,
            })
            .collect();
        resolved.sort_by(|left, right| right.saved_at.cmp(&left.saved_at));
        resolved.truncate(FILE_CACHE_LIMIT);

        let store = FileStore {
            version: FILE_STORE_VERSION,
            account_id: account.to_owned(),
            files,
            resolved,
        };
        let bytes = match serde_json::to_vec(&store) {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("[ani-qt] 序列化 PikPak 文件 id 缓存失败：{error}");
                return;
            }
        };
        let temp = self
            .path
            .with_extension(format!("tmp-{}", std::process::id()));
        let result = (|| -> Result<(), String> {
            let mut handle = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&temp)
                .map_err(|error| format!("写入临时文件失败：{error}"))?;
            handle
                .write_all(&bytes)
                .map_err(|error| format!("写入临时文件失败：{error}"))?;
            drop(handle);
            fs::rename(&temp, &self.path).map_err(|error| format!("提交失败：{error}"))
        })();
        if let Err(error) = result {
            let _ = fs::remove_file(&temp);
            eprintln!("[ani-qt] 写入 PikPak 文件 id 缓存失败：{error}");
        }
    }
}

impl Default for MagnetCache {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug)]
pub enum ResolveFailure {
    /// 官方没有缓存、没有可用档位等「重试也大概率无效」的情况。
    Unavailable(String),
    /// 网络、接口、认证等失败；`auth` 用于让会话层清除失效登录。
    Failed { message: String, auth: bool },
    /// 用户已经切到别的播放源。
    Cancelled,
}

impl ResolveFailure {
    fn from_error(error: Error) -> Self {
        match error {
            Error::Captcha { .. } => Self::Failed {
                message: "PikPak 需要人机验证".to_owned(),
                auth: false,
            },
            Error::Auth { reason } => Self::Failed {
                message: format!("PikPak 登录已过期：{reason}"),
                auth: true,
            },
            other => Self::Failed {
                message: truncate(&other.to_string(), 160),
                auth: false,
            },
        }
    }
}

impl std::fmt::Display for ResolveFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(reason) => formatter.write_str(reason),
            Self::Failed { message, .. } => formatter.write_str(message),
            Self::Cancelled => formatter.write_str("播放取链已取消"),
        }
    }
}

/// 完整执行一次 PikPak 取链。
///
/// `stage` 用于把当前步骤回投到界面；`cancelled` 在每个网络请求之间检查，
/// 用户换片后不再继续下载 / 秒传。
pub fn resolve(
    client: &PikPakClient,
    cache: &mut MagnetCache,
    request: &ResolveRequest,
    mut stage: impl FnMut(&str),
    mut cancelled: impl FnMut() -> bool,
) -> Result<Resolved, ResolveFailure> {
    // 重启后的快速路径：上次已经知道这一集对应的临时文件 id，直接查详情。
    if let Some(cached) = cache.resolved_file(&request.magnet, request.episode) {
        stage("复用上次的临时文件…");
        check_cancelled(&mut cancelled)?;
        match client.file_detail(&cached.file_id) {
            Ok(detail) => {
                let file_id = cached.file_id;
                let resolved = resolved_from_detail(detail, cached.file_name, cached.size)?;
                cache.remember_resolved(
                    &request.magnet,
                    request.episode,
                    &file_id,
                    &resolved.file_name,
                    resolved.size,
                );
                return Ok(resolved);
            }
            Err(error) if file_no_longer_exists(&error) => {
                cache.forget_resolved(&request.magnet, request.episode);
                client.forget_folder("", TEMP_FOLDER);
            }
            Err(error) => return Err(ResolveFailure::from_error(error)),
        }
    }

    stage("正在准备 PikPak 临时目录…");
    check_cancelled(&mut cancelled)?;
    let folder_id = client
        .ensure_folder("", TEMP_FOLDER)
        .map_err(ResolveFailure::from_error)?;

    stage("正在解析磁力文件…");
    check_cancelled(&mut cancelled)?;
    let listing = cache
        .listing(client, &request.magnet)
        .map_err(ResolveFailure::from_error)?;
    let file = select_video(&listing, request.episode).map_err(ResolveFailure::Unavailable)?;

    let file_name = sanitize_drive_name(&file.name, "未命名文件");
    let from_cache = cache.file_id(file).is_some();
    let mut file_id = ensure_file_id(client, cache, &folder_id, file, &mut stage, &mut cancelled)?;

    stage("正在获取播放直链…");
    check_cancelled(&mut cancelled)?;
    let detail = match client.file_detail(&file_id) {
        Ok(detail) => detail,
        Err(error) if from_cache && file_no_longer_exists(&error) => {
            // 临时目录或文件可能被别的客户端清掉了；丢掉旧缓存，再走一次秒传。
            cache.forget_file(file);
            client.forget_folder("", TEMP_FOLDER);
            let folder_id = client
                .ensure_folder("", TEMP_FOLDER)
                .map_err(ResolveFailure::from_error)?;
            file_id = ensure_file_id(client, cache, &folder_id, file, &mut stage, &mut cancelled)?;
            client
                .file_detail(&file_id)
                .map_err(ResolveFailure::from_error)?
        }
        Err(error) => return Err(ResolveFailure::from_error(error)),
    };
    let resolved = resolved_from_detail(detail, file_name, file.size)?;
    cache.remember_resolved(
        &request.magnet,
        request.episode,
        &file_id,
        &resolved.file_name,
        resolved.size,
    );
    Ok(resolved)
}

/// 只刷新直链：复用已记录的临时文件 id 查一次详情，不重走磁力解析 / 秒传。
///
/// 播放中的 CDN 节点失效、签名过期都走这里；没有可复用的临时文件时返回
/// [`ResolveFailure::Unavailable`]，由调用方决定是否回退完整取链或让播放器报错。
pub fn refresh_links(
    client: &PikPakClient,
    cache: &mut MagnetCache,
    magnet: &str,
    episode: Option<u32>,
) -> Result<Vec<String>, ResolveFailure> {
    let Some(cached) = cache.resolved_file(magnet, episode) else {
        return Err(ResolveFailure::Unavailable(
            "没有可复用的临时文件，无法只刷新直链".to_owned(),
        ));
    };
    let detail = match client.file_detail(&cached.file_id) {
        Ok(detail) => detail,
        Err(error) => {
            if file_no_longer_exists(&error) {
                cache.forget_resolved(magnet, episode);
                client.forget_folder("", TEMP_FOLDER);
            }
            return Err(ResolveFailure::from_error(error));
        }
    };
    let resolved = resolved_from_detail(detail, cached.file_name, cached.size)?;
    cache.remember_resolved(
        magnet,
        episode,
        &cached.file_id,
        &resolved.file_name,
        resolved.size,
    );
    Ok(resolved.candidates)
}

fn resolved_from_detail(
    detail: FileInfo,
    file_name: String,
    fallback_size: u64,
) -> Result<Resolved, ResolveFailure> {
    let option = detail
        .play_options()
        .into_iter()
        .find(|option| option.playable())
        .ok_or_else(|| ResolveFailure::Unavailable(no_link_reason(&detail)))?;
    let size = detail.size.unwrap_or(fallback_size);
    if size == 0 {
        return Err(ResolveFailure::Unavailable(
            "PikPak 文件大小是 0 字节".to_owned(),
        ));
    }
    let candidates = detail.stream_candidates(&option.url);
    Ok(Resolved {
        candidates,
        label: option.label,
        file_name,
        size,
    })
}

fn ensure_file_id(
    client: &PikPakClient,
    cache: &mut MagnetCache,
    folder_id: &str,
    file: &MagnetFile,
    stage: &mut impl FnMut(&str),
    cancelled: &mut impl FnMut() -> bool,
) -> Result<String, ResolveFailure> {
    if let Some(id) = cache.file_id(file) {
        stage("复用上次的临时文件…");
        return Ok(id);
    }

    let name = sanitize_drive_name(&file.name, "未命名文件");
    stage("正在检查临时目录…");
    check_cancelled(cancelled)?;
    if let Some(id) = client
        .find_file_id(folder_id, &name)
        .map_err(ResolveFailure::from_error)?
    {
        stage("云端已有这个文件，直接取链…");
        cache.remember_file(file, &id);
        return Ok(id);
    }

    if !file.available() {
        return Err(ResolveFailure::Unavailable(
            "PikPak 还没有缓存这个文件".to_owned(),
        ));
    }
    stage("正在秒传…");
    check_cancelled(cancelled)?;
    match client.instant_save_file(folder_id, file) {
        Ok(InstantSave::Saved { file_id: Some(id) }) => {
            cache.remember_file(file, &id);
            Ok(id)
        }
        Ok(InstantSave::Saved { file_id: None }) => {
            let id = client
                .find_file_id(folder_id, &name)
                .map_err(ResolveFailure::from_error)?
                .ok_or_else(|| {
                    ResolveFailure::Unavailable("PikPak 秒传成功，但没有返回文件 id".to_owned())
                })?;
            cache.remember_file(file, &id);
            Ok(id)
        }
        Ok(InstantSave::Unavailable) => Err(ResolveFailure::Unavailable(
            "PikPak 没有缓存这个文件".to_owned(),
        )),
        // 同一账号的另一端可能刚存过；再查一次即可。
        Err(Error::DuplicateName) => {
            let id = client
                .find_file_id(folder_id, &name)
                .map_err(ResolveFailure::from_error)?
                .ok_or_else(|| {
                    ResolveFailure::Unavailable(
                        "PikPak 临时目录里已有同名文件，但拿不到它的 id".to_owned(),
                    )
                })?;
            cache.remember_file(file, &id);
            Ok(id)
        }
        Err(error) => Err(ResolveFailure::from_error(error)),
    }
}

fn file_no_longer_exists(error: &Error) -> bool {
    matches!(error, Error::InvalidInput(_) | Error::Api { code: 404, .. })
}

fn file_key(file: &MagnetFile) -> Option<String> {
    file.gcid
        .as_deref()
        .map(str::trim)
        .filter(|gcid| !gcid.is_empty())
        .map(|gcid| format!("gcid:{gcid}"))
}

fn resolved_key(magnet: &str, episode: Option<u32>) -> String {
    match episode {
        Some(episode) => format!("{}|ep:{episode}", magnet.trim()),
        None => format!("{}|ep:none", magnet.trim()),
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn default_path() -> PathBuf {
    if let Some(path) = std::env::var_os("ANI_PIKPAK_FILE_IDS_FILE") {
        if !path.is_empty() {
            return PathBuf::from(path);
        }
    }
    let root = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|home| home.join(".local").join("state"))
        })
        .unwrap_or_else(|| PathBuf::from(".ani-qt-state"));
    root.join("ani-qt").join("pikpak").join("file-ids.json")
}

/// 探测某个磁力是否已有「当前集」的缓存文件，供自动选源在开播前比较。
#[cfg(test)]
pub fn cached_for_episode(
    client: &PikPakClient,
    cache: &mut MagnetCache,
    magnet: &str,
    episode: Option<u32>,
) -> Result<bool, Error> {
    let listing = cache.listing(client, magnet)?;
    Ok(listing_has_cached_episode(&listing, episode))
}

pub(crate) fn cached_in_listing(listing: &MagnetListing, episode: Option<u32>) -> bool {
    listing_has_cached_episode(listing, episode)
}

fn listing_has_cached_episode(listing: &MagnetListing, episode: Option<u32>) -> bool {
    if let Some(episode) = episode {
        let matching = listing
            .files
            .iter()
            .filter(|file| is_video(&file.name) && file.size > 0 && !ignored_video(file))
            .filter(|file| episode_number(file) == Some(episode))
            .collect::<Vec<_>>();
        // 合集里其它集有缓存不算命中；否则自动选源会误以为当前集能秒开。
        return matching.iter().any(|file| file.available());
    }
    select_video(listing, episode).is_ok_and(|file| file.available())
}

fn check_cancelled(cancelled: &mut impl FnMut() -> bool) -> Result<(), ResolveFailure> {
    if cancelled() {
        Err(ResolveFailure::Cancelled)
    } else {
        Ok(())
    }
}

fn no_link_reason(detail: &FileInfo) -> String {
    use ani_pikpak::NoLinkReason;
    match detail.no_link_reason() {
        Some(NoLinkReason::ZeroByte) => "PikPak 里的文件是 0 字节".to_owned(),
        Some(NoLinkReason::Restricted) => "PikPak 标记这个文件不可播放".to_owned(),
        None => "PikPak 没有给出可用的播放直链".to_owned(),
    }
}

/// 从磁力清单里选视频：优先当前集；没有集号上下文或只有一个视频时才退回最大文件。
fn select_video(listing: &MagnetListing, episode: Option<u32>) -> Result<&MagnetFile, String> {
    let mut videos: Vec<&MagnetFile> = listing
        .files
        .iter()
        .filter(|file| is_video(&file.name) && file.size > 0 && !ignored_video(file))
        .collect();
    if videos.is_empty() {
        videos = listing
            .files
            .iter()
            .filter(|file| is_video(&file.name) && file.size > 0)
            .collect();
    }

    if let Some(episode) = episode {
        let matching: Vec<&MagnetFile> = videos
            .iter()
            .copied()
            .filter(|file| episode_number(file) == Some(episode))
            .collect();
        if !matching.is_empty() {
            videos = matching;
        } else if videos.len() > 1 {
            return Err(format!("磁力里没有第 {episode} 集的视频文件"));
        }
    }

    videos
        .into_iter()
        .max_by_key(|file| (file.available(), file.size))
        .ok_or_else(|| "磁力里没有可播放的视频文件".to_owned())
}

fn file_path(file: &MagnetFile) -> String {
    if file.folders.is_empty() {
        file.name.clone()
    } else {
        format!("{}/{}", file.folders.join("/"), file.name)
    }
}

fn is_video(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            VIDEO_EXTS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

fn ignored_video(file: &MagnetFile) -> bool {
    const IGNORED: &[&str] = &[
        "sample", "trailer", "preview", "promo", "menu", "ncop", "nced", "pv", "cm", "extra",
        "bonus", "特典", "映像", "预告", "花絮", "广告",
    ];
    let path = file_path(file).to_lowercase();
    path.split('/').any(|component| {
        let tokens = split_tokens(component);
        tokens
            .iter()
            .any(|token| IGNORED.iter().any(|word| token == word))
            || IGNORED
                .iter()
                .filter(|word| !word.is_ascii())
                .any(|word| component.contains(word))
    })
}

fn split_tokens(value: &str) -> Vec<String> {
    value
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn episode_number(file: &MagnetFile) -> Option<u32> {
    let path = file_path(file);
    let lower = path.to_lowercase();
    for regex in episode_patterns() {
        for capture in regex.captures_iter(&lower) {
            if let Some(value) = capture
                .get(1)
                .and_then(|value| value.as_str().parse::<u32>().ok())
                .filter(|value| valid_episode(*value))
            {
                return Some(value);
            }
        }
    }
    None
}

fn episode_patterns() -> &'static [Regex] {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        [
            r"(?i)(?:^|[^a-z0-9])s\d{1,2}e(\d{1,4})(?:[^0-9]|$)",
            r"第\s*(\d{1,4})\s*[话話集]",
            r"(?i)(?:^|[^a-z0-9])ep?(?:isode)?[\s._-]*(\d{1,4})(?:[^0-9]|$)",
            r"\[(\d{1,4})(?:v\d+)?\]",
            r"(?:^|[^a-z0-9])-\s*(\d{1,4})(?:v\d)?(?:[\s._\-\[]|$)",
            r"(?:^|[\s._\-\[])(\d{1,4})(?:v\d)?(?:[\s._\-\]]|$)",
        ]
        .into_iter()
        .map(|pattern| Regex::new(pattern).expect("内置集数正则有效"))
        .collect()
    })
}

fn valid_episode(value: u32) -> bool {
    if value == 0 || value >= 10_000 {
        return false;
    }
    if matches!(
        value,
        264 | 265 | 266 | 480 | 540 | 576 | 720 | 1080 | 1440 | 2160 | 4320
    ) {
        return false;
    }
    !(1900..=2100).contains(&value)
}

fn truncate(text: &str, max_chars: usize) -> String {
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ani_pikpak::{Config, TokenPair};
    use httpmock::prelude::*;
    use serde_json::json;

    fn file(name: &str, size: u64, gcid: Option<&str>) -> MagnetFile {
        MagnetFile {
            name: name.to_owned(),
            folders: Vec::new(),
            size,
            gcid: gcid.map(str::to_owned),
        }
    }

    fn listing(files: Vec<MagnetFile>) -> MagnetListing {
        let total_size = files.iter().map(|file| file.size).sum();
        MagnetListing {
            root_name: "test".to_owned(),
            files,
            total_size,
        }
    }

    fn temp_store_path(label: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "ani-pikpak-{label}-{}-{stamp}.json",
            std::process::id()
        ))
    }

    #[test]
    fn batch_prefers_the_requested_episode() {
        let listing = listing(vec![
            file("Show - 01.mkv", 900, Some("a")),
            file("Show - 02.mkv", 400, Some("b")),
            file("Show - 03.mkv", 700, Some("c")),
        ]);
        assert_eq!(
            select_video(&listing, Some(2)).expect("episode").name,
            "Show - 02.mkv"
        );
    }

    #[test]
    fn bracket_episode_is_not_shadowed_by_the_title_number() {
        let listing = listing(vec![
            file(
                "[GM-Team][国漫][仙剑奇侠传三][Sword and Fairy 3][2026][12][HEVC][GB][4K].mp4",
                900,
                None,
            ),
            file(
                "[GM-Team][国漫][仙剑奇侠传三][Sword and Fairy 3][2026][13][HEVC][GB][4K].mp4",
                947,
                None,
            ),
        ]);
        assert_eq!(
            select_video(&listing, Some(12)).expect("episode").name,
            "[GM-Team][国漫][仙剑奇侠传三][Sword and Fairy 3][2026][12][HEVC][GB][4K].mp4"
        );
    }

    #[test]
    fn a_missing_episode_does_not_fall_back_to_another_file() {
        let listing = listing(vec![
            file("Show - 01.mkv", 900, Some("a")),
            file("Show - 02.mkv", 400, Some("b")),
        ]);
        assert_eq!(
            select_video(&listing, Some(3)).unwrap_err(),
            "磁力里没有第 3 集的视频文件"
        );
    }

    #[test]
    fn a_single_video_plays_when_the_episode_cannot_be_parsed() {
        let listing = listing(vec![file("Show/movie.mkv", 900, Some("a"))]);
        assert_eq!(
            select_video(&listing, Some(3)).expect("video").name,
            "Show/movie.mkv"
        );
    }

    #[test]
    fn cached_file_wins_over_a_larger_uncached_one() {
        let listing = listing(vec![
            file("Show - 02.1080p.mkv", 900, None),
            file("Show - 02.720p.mkv", 500, Some("cached")),
        ]);
        assert_eq!(
            select_video(&listing, Some(2)).expect("episode").name,
            "Show - 02.720p.mkv"
        );
    }

    #[test]
    fn samples_are_skipped() {
        let listing = listing(vec![
            file("Show/Sample/sample.mkv", 900, Some("a")),
            file("Show/Show - 04.mkv", 600, Some("b")),
        ]);
        assert_eq!(
            select_video(&listing, None).expect("video").name,
            "Show/Show - 04.mkv"
        );
    }

    #[test]
    fn cached_probe_is_scoped_to_the_requested_episode() {
        let listing = listing(vec![
            file("Show - 01.mkv", 500, Some("cached-1")),
            file("Show - 02.mkv", 600, None),
        ]);
        assert!(listing_has_cached_episode(&listing, Some(1)));
        assert!(!listing_has_cached_episode(&listing, Some(2)));
    }

    #[test]
    fn cached_probe_ignores_other_episodes_when_the_current_one_is_missing() {
        let listing = listing(vec![file("Show - 01.mkv", 500, Some("cached-1"))]);
        assert!(!listing_has_cached_episode(&listing, Some(2)));
    }

    #[test]
    fn no_video_reports_a_readable_error() {
        let listing = listing(vec![file("readme.txt", 10, None)]);
        assert_eq!(
            select_video(&listing, None).unwrap_err(),
            "磁力里没有可播放的视频文件"
        );
    }

    #[test]
    fn no_link_reason_is_explicit() {
        let detail = FileInfo {
            size: Some(0),
            ..FileInfo::default()
        };
        assert_eq!(no_link_reason(&detail), "PikPak 里的文件是 0 字节");
        assert_eq!(
            no_link_reason(&FileInfo::default()),
            "PikPak 没有给出可用的播放直链"
        );
    }

    fn mock_client(server: &MockServer) -> PikPakClient {
        PikPakClient::from_tokens(
            Config {
                auth_base: server.base_url(),
                drive_base: server.base_url(),
                client_id: "client".to_owned(),
                client_version: "2.0.0".to_owned(),
                package_name: "mypikpak.com".to_owned(),
                user_agent: "ani-qt-test".to_owned(),
            },
            "device",
            "user-1",
            TokenPair {
                access_token: "access".to_owned(),
                refresh_token: "refresh".to_owned(),
                expires_at: 4_000_000_000,
            },
        )
        .expect("测试客户端")
    }

    fn captcha_mock(server: &MockServer) {
        server.mock(|when, then| {
            when.method(POST).path("/v1/shield/captcha/init");
            then.status(200)
                .json_body(json!({"captcha_token": "cap", "expires_in": 3600}));
        });
    }

    #[test]
    fn resolves_the_requested_episode_and_uses_the_tmp_folder() {
        let server = MockServer::start();
        captcha_mock(&server);
        let list_tmp = server.mock(|when, then| {
            when.method(GET)
                .path("/drive/v1/files")
                .query_param("limit", "500");
            then.status(200).json_body(json!({
                "kind": "drive#fileList",
                "files": [
                    { "id": "tmp-folder", "name": "tmp", "kind": "drive#folder" }
                ],
                "next_page_token": ""
            }));
        });
        let resources = server.mock(|when, then| {
            when.method(POST).path("/drive/v1/resource/list");
            then.status(200).json_body(json!({
                "list": { "resources": [
                    { "name": "Show - 01.mkv", "size": 100, "meta": { "hash": "h1" } },
                    { "name": "Show - 02.mkv", "size": 200, "meta": { "hash": "h2" } }
                ]}
            }));
        });
        let save = server.mock(|when, then| {
            when.method(POST)
                .path("/drive/v1/files")
                .body_includes("Show - 02.mkv");
            then.status(200).json_body(json!({
                "upload_type": "UPLOAD_TYPE_UNKNOWN",
                "file": { "id": "file-2", "phase": "PHASE_TYPE_COMPLETE" }
            }));
        });
        let detail = server.mock(|when, then| {
            when.method(GET).path("/drive/v1/files/file-2");
            then.status(200).json_body(json!({
                "id": "file-2",
                "name": "Show - 02.mkv",
                "medias": [{
                    "media_name": "1080P",
                    "is_visible": true,
                    "link": { "url": "https://media.invalid/original" }
                }]
            }));
        });

        let client = mock_client(&server);
        let resolved = resolve(
            &client,
            &mut MagnetCache::new(),
            &ResolveRequest {
                magnet: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_owned(),
                episode: Some(2),
            },
            |_| {},
            || false,
        )
        .expect("取链成功");
        assert_eq!(resolved.candidates[0], "https://media.invalid/original");
        assert_eq!(resolved.label, "1080P");
        assert_eq!(resolved.file_name, "Show - 02.mkv");
        // 目录确认一次，秒传前按文件名查一次 tmp。
        assert_eq!(list_tmp.calls(), 2);
        for mock in [resources, save, detail] {
            assert_eq!(mock.calls(), 1);
        }
    }

    #[test]
    fn a_resolved_tmp_file_is_reused_after_restart() {
        let server = MockServer::start();
        captcha_mock(&server);
        let files = server.mock(|when, then| {
            when.method(GET)
                .path("/drive/v1/files")
                .query_param("limit", "500");
            then.status(200).json_body(json!({
                "kind": "drive#fileList",
                "files": [
                    { "id": "tmp-folder", "name": "tmp", "kind": "drive#folder" },
                ],
                "next_page_token": ""
            }));
        });
        server.mock(|when, then| {
            when.method(POST).path("/drive/v1/resource/list");
            then.status(200).json_body(json!({
                "list": { "resources": [
                    { "name": "Show - 02.mkv", "size": 200, "meta": { "hash": "h2" } }
                ]}
            }));
        });
        let save = server.mock(|when, then| {
            when.method(POST)
                .path("/drive/v1/files")
                .body_includes("Show - 02.mkv");
            then.status(200).json_body(json!({
                "upload_type": "UPLOAD_TYPE_UNKNOWN",
                "file": { "id": "file-2", "phase": "PHASE_TYPE_COMPLETE" }
            }));
        });
        let detail = server.mock(|when, then| {
            when.method(GET).path("/drive/v1/files/file-2");
            then.status(200).json_body(json!({
                "id": "file-2",
                "name": "Show - 02.mkv",
                "medias": [{
                    "media_name": "original",
                    "is_visible": true,
                    "link": { "url": "https://media.invalid/original" }
                }]
            }));
        });

        let client = mock_client(&server);
        let request = ResolveRequest {
            magnet: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_owned(),
            episode: Some(2),
        };
        let path = temp_store_path("restart");
        let first = {
            let mut cache = MagnetCache::at(path.clone());
            cache.bind_account("user-1");
            resolve(&client, &mut cache, &request, |_| {}, || false).expect("首次取链")
        };
        let second = {
            let mut cache = MagnetCache::at(path.clone());
            cache.bind_account("user-1");
            resolve(&client, &mut cache, &request, |_| {}, || false).expect("重启后复用")
        };
        let _ = fs::remove_file(&path);
        assert_eq!(first.candidates[0], "https://media.invalid/original");
        assert_eq!(second.candidates[0], "https://media.invalid/original");
        assert_eq!(files.calls(), 2);
        assert_eq!(save.calls(), 1);
        assert_eq!(detail.calls(), 2);
    }

    #[test]
    fn an_existing_tmp_file_is_reused_before_instant_save() {
        let server = MockServer::start();
        captcha_mock(&server);
        let files = server.mock(|when, then| {
            when.method(GET)
                .path("/drive/v1/files")
                .query_param("limit", "500");
            then.status(200).json_body(json!({
                "kind": "drive#fileList",
                "files": [
                    { "id": "tmp-folder", "name": "tmp", "kind": "drive#folder" },
                    { "id": "existing-2", "name": "Show - 02.mkv", "kind": "drive#file" }
                ],
                "next_page_token": ""
            }));
        });
        server.mock(|when, then| {
            when.method(POST).path("/drive/v1/resource/list");
            then.status(200).json_body(json!({
                "list": { "resources": [
                    { "name": "Show - 02.mkv", "size": 200, "meta": { "hash": "h2" } }
                ]}
            }));
        });
        let save = server.mock(|when, then| {
            when.method(POST).path("/drive/v1/files");
            then.status(200).json_body(json!({
                "upload_type": "UPLOAD_TYPE_UNKNOWN",
                "file": { "id": "new-2", "phase": "PHASE_TYPE_COMPLETE" }
            }));
        });
        let detail = server.mock(|when, then| {
            when.method(GET).path("/drive/v1/files/existing-2");
            then.status(200).json_body(json!({
                "id": "existing-2",
                "name": "Show - 02.mkv",
                "medias": [{
                    "media_name": "1080P",
                    "is_visible": true,
                    "link": { "url": "https://media.invalid/existing" }
                }]
            }));
        });

        let client = mock_client(&server);
        let resolved = resolve(
            &client,
            &mut MagnetCache::new(),
            &ResolveRequest {
                magnet: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_owned(),
                episode: Some(2),
            },
            |_| {},
            || false,
        )
        .expect("复用 tmp 文件");

        assert_eq!(resolved.candidates[0], "https://media.invalid/existing");
        assert_eq!(files.calls(), 2);
        assert_eq!(save.calls(), 0);
        assert_eq!(detail.calls(), 1);
    }

    #[test]
    fn refreshing_links_only_asks_for_the_cached_file_detail() {
        let server = MockServer::start();
        captcha_mock(&server);
        let detail = server.mock(|when, then| {
            when.method(GET).path("/drive/v1/files/file-1");
            then.status(200).json_body(json!({
                "id": "file-1",
                "name": "Show - 01.mkv",
                "medias": [{
                    "media_name": "1080P",
                    "is_visible": true,
                    "link": { "url": "https://media.invalid/fresh" }
                }]
            }));
        });

        let client = mock_client(&server);
        let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567";
        let path = temp_store_path("refresh");
        let mut cache = MagnetCache::at(path.clone());
        cache.bind_account("user-1");
        cache.remember_resolved(magnet, Some(1), "file-1", "Show - 01.mkv", 100);

        let urls = refresh_links(&client, &mut cache, magnet, Some(1)).expect("刷新直链");
        let _ = fs::remove_file(&path);

        assert_eq!(urls[0], "https://media.invalid/fresh");
        assert_eq!(detail.calls(), 1);
    }

    #[test]
    fn refreshing_links_without_a_cached_file_stays_offline() {
        let path = temp_store_path("refresh-miss");
        let mut cache = MagnetCache::at(path.clone());
        cache.bind_account("user-1");

        let failure = {
            let server = MockServer::start();
            let client = mock_client(&server);
            refresh_links(&client, &mut cache, "magnet:?xt=urn:btih:abc", Some(1))
                .expect_err("没有缓存 id 不该联网")
        };
        let _ = fs::remove_file(&path);

        assert!(matches!(failure, ResolveFailure::Unavailable(_)));
    }

    #[test]
    fn persisted_file_ids_are_scoped_to_the_account() {
        let path = temp_store_path("account");
        let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567";
        let file = file("Show - 02.mkv", 200, Some("h2"));
        {
            let mut cache = MagnetCache::at(path.clone());
            cache.bind_account("user-1");
            cache.remember_file(&file, "file-2");
            cache.remember_resolved(magnet, Some(2), "file-2", "Show - 02.mkv", 200);
        }
        {
            let mut cache = MagnetCache::at(path.clone());
            cache.bind_account("user-2");
            assert!(cache.file_id(&file).is_none());
            assert!(cache.resolved_file(magnet, Some(2)).is_none());
        }
        {
            let mut cache = MagnetCache::at(path.clone());
            cache.bind_account("user-1");
            assert_eq!(cache.file_id(&file).as_deref(), Some("file-2"));
            let resolved = cache.resolved_file(magnet, Some(2)).expect("resolved");
            assert_eq!(resolved.file_id, "file-2");
            assert_eq!(resolved.file_name, "Show - 02.mkv");
            assert_eq!(resolved.size, 200);
        }
        let _ = fs::remove_file(path);
    }

    #[test]
    fn the_same_content_from_another_source_reuses_the_file_id() {
        let path = temp_store_path("gcid");
        let mut cache = MagnetCache::at(path.clone());
        cache.bind_account("user-1");
        cache.remember_file(&file("Show - 02.mkv", 200, Some("h2")), "file-2");

        let same_content = file("Show - 02 [other].mkv", 200, Some("h2"));
        assert_eq!(cache.file_id(&same_content).as_deref(), Some("file-2"));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn uncached_magnet_does_not_send_an_instant_save() {
        let server = MockServer::start();
        captcha_mock(&server);
        server.mock(|when, then| {
            when.method(GET)
                .path("/drive/v1/files")
                .query_param("limit", "500");
            then.status(200).json_body(json!({
                "files": [
                    { "id": "tmp-folder", "name": "tmp", "kind": "drive#folder" }
                ]
            }));
        });
        server.mock(|when, then| {
            when.method(POST).path("/drive/v1/resource/list");
            then.status(200).json_body(json!({
                "list": { "resources": [
                    { "name": "Show - 02.mkv", "size": 200 }
                ]}
            }));
        });
        let save = server.mock(|when, then| {
            when.method(POST).path("/drive/v1/files");
            then.status(200);
        });

        let client = mock_client(&server);
        let failure = resolve(
            &client,
            &mut MagnetCache::new(),
            &ResolveRequest {
                magnet: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_owned(),
                episode: Some(2),
            },
            |_| {},
            || false,
        )
        .expect_err("无缓存应回退");
        assert!(matches!(
            failure,
            ResolveFailure::Unavailable(reason) if reason.contains("没有缓存")
        ));
        assert_eq!(save.calls(), 0);
    }

    #[test]
    fn cached_probe_reuses_the_magnet_listing() {
        let server = MockServer::start();
        captcha_mock(&server);
        let resources = server.mock(|when, then| {
            when.method(POST).path("/drive/v1/resource/list");
            then.status(200).json_body(json!({
                "list": { "resources": [
                    { "name": "Show - 02.mkv", "size": 200, "meta": { "hash": "h2" } }
                ]}
            }));
        });
        let client = mock_client(&server);
        let mut cache = MagnetCache::new();
        let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567";

        assert!(cached_for_episode(&client, &mut cache, magnet, Some(2)).expect("probe"));
        assert!(cached_for_episode(&client, &mut cache, magnet, Some(2)).expect("probe"));
        assert_eq!(resources.calls(), 1);
    }

    #[test]
    fn cached_probe_reports_an_uncached_episode_as_false() {
        let server = MockServer::start();
        captcha_mock(&server);
        server.mock(|when, then| {
            when.method(POST).path("/drive/v1/resource/list");
            then.status(200).json_body(json!({
                "list": { "resources": [
                    { "name": "Show - 02.mkv", "size": 200 }
                ]}
            }));
        });
        let client = mock_client(&server);
        let mut cache = MagnetCache::new();
        assert!(!cached_for_episode(
            &client,
            &mut cache,
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567",
            Some(2)
        )
        .expect("probe"));
    }
}
