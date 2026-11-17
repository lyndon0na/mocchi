use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use librqbit::{
    AddTorrent, AddTorrentOptions, DhtSessionConfig, ListenerOptions, Magnet,
    Session as RqbitSession, SessionOptions,
};
use tokio::io::AsyncReadExt;

use crate::config::Config;
use crate::select::{auto_video, safe_file_name, selection, video_files, video_title};
use crate::server::StreamServer;
use crate::{Entry, VideoFile};

const SUBTITLE_DOWNLOAD_LIMIT: u64 = 16 * 1024 * 1024;
const META_FILE_LIMIT: u64 = 16 * 1024 * 1024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
const META_CACHE_LIMIT: usize = 256;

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

/// 检查某个资源在本地 BT 缓存里的完整程度。
///
/// 只读缓存的 `.torrent` 元数据和目标文件已分配的磁盘块，不启动 BT、
/// 不联网。续播用它优先复用完整缓存；部分缓存仍交给原来的播放方式决定。
pub fn local_cache(config: &Config, source: &str, episode: Option<u32>) -> CacheState {
    let source = source.trim();
    if source.is_empty() {
        return CacheState::Missing;
    }
    let Some(bytes) = read_cached_torrent(&config.meta_dir, &meta_key(source)) else {
        return CacheState::Missing;
    };
    let Ok(torrent) = librqbit::torrent_from_bytes(&bytes) else {
        return CacheState::Missing;
    };
    let infohash = torrent.info_hash.as_string();
    let Ok(info) = torrent.info.data.validate() else {
        return CacheState::Missing;
    };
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
    let selected = episode
        .and_then(|episode| read_cached_selection(&config.meta_dir, &infohash, episode))
        .and_then(|index| videos.iter().find(|video| video.index == index).cloned())
        .or_else(|| auto_video(&videos, episode));
    let Some(video) = selected else {
        return CacheState::Missing;
    };

    let direct = config.download_dir.join(&video.path);
    let nested = info
        .name()
        .map(|name| config.download_dir.join(name.as_ref()).join(&video.path))
        .unwrap_or_else(|| direct.clone());
    let path = if nested.is_file() { nested } else { direct };
    match allocated_bytes(&path) {
        Some(allocated) if allocated >= video.len => CacheState::Complete,
        Some(allocated) if allocated > 0 => CacheState::Partial,
        _ => CacheState::Missing,
    }
}

#[cfg(unix)]
fn allocated_bytes(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;

    let metadata = fs::metadata(path).ok()?;
    Some(metadata.blocks().saturating_mul(512))
}

#[cfg(not(unix))]
fn allocated_bytes(path: &Path) -> Option<u64> {
    fs::metadata(path).ok().map(|metadata| metadata.len())
}

/// BT 会话句柄。`stop` 只置位，不等后台线程收尾。
pub struct Session {
    stop: Arc<StopToken>,
    choice: Arc<Choice>,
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
        let notify = Arc::new(notify);
        std::thread::Builder::new()
            .name("ani-qt-bt".to_owned())
            .spawn(move || run(source, config, episode, thread_stop, thread_choice, notify))
            .map_err(|err| format!("无法启动 BT 后台线程：{err}"))?;
        Ok(Self { stop, choice })
    }

    pub fn stop(&self) {
        self.stop.stop();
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

fn run(
    source: String,
    config: Config,
    episode: Option<u32>,
    stop: Arc<StopToken>,
    choice: Arc<Choice>,
    notify: Arc<dyn Fn(Event) + Send + Sync>,
) {
    let result = run_inner(
        &source,
        config,
        episode,
        Arc::clone(&stop),
        Arc::clone(&choice),
        Arc::clone(&notify),
    );
    if let Err(reason) = result {
        if !stop.is_stopped() {
            notify(Event::Failed(reason));
        }
    }
    notify(Event::Stopped);
}

fn run_inner(
    source: &str,
    config: Config,
    episode: Option<u32>,
    stop: Arc<StopToken>,
    choice: Arc<Choice>,
    notify: Arc<dyn Fn(Event) + Send + Sync>,
) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("ani-qt-bt-io")
        .build()
        .map_err(|err| format!("无法启动 BT 运行时：{err}"))?;

    let result = runtime.block_on(async {
        let meta_key = meta_key(source);
        let cached = read_cached_torrent(&config.meta_dir, &meta_key);
        let cached_hit = cached.is_some();
        if !cached_hit {
            notify(Event::Resolving);
        }
        let session = Arc::new(
            RqbitSession::new_with_opts(
                config.download_dir.clone(),
                SessionOptions {
                    dht: Some(DhtSessionConfig {
                        persistence: None,
                        ..DhtSessionConfig::default()
                    }),
                    listen: Some(ListenerOptions::default()),
                    ..SessionOptions::default()
                },
            )
            .await
            .map_err(|err| format!("BT 会话启动失败：{err}"))?,
        );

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
                    eprintln!("[ani-qt] 种子元数据缓存不可用，重新解析：{err}");
                    let _ = fs::remove_file(meta_path(&config.meta_dir, &meta_key));
                    tokio::select! {
                        result = session.add_torrent(
                            AddTorrent::from_url(source),
                            Some(add_options()),
                        ) => result.map_err(|err| format!("添加种子失败：{err}"))?,
                        _ = wait_stopped(&stop) => {
                            session.stop().await;
                            return Ok(());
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
                _ = wait_stopped(&stop) => {
                    session.stop().await;
                    return Ok(());
                }
            }
        };
        let handle = added
            .into_handle()
            .ok_or_else(|| "磁力没有返回可管理的种子".to_owned())?;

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
                session.stop().await;
                return Ok(());
            }
        }
        if stop.is_stopped() {
            session.stop().await;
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
                    session.stop().await;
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
        session
            .update_only_files(&handle, &only_files)
            .await
            .map_err(|err| format!("设置按需下载文件失败：{err}"))?;
        session
            .unpause(&handle)
            .await
            .map_err(|err| format!("启动 BT 下载失败：{err}"))?;
        if stop.is_stopped() {
            session.stop().await;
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
        let server = StreamServer::start(
            Arc::clone(&handle),
            selection.video.index,
            video_bytes,
            &selection.video.path,
            Arc::clone(&stop),
        )
        .await?;
        if stop.is_stopped() {
            server.shutdown();
            session.stop().await;
            return Ok(());
        }
        notify(Event::Streaming {
            url: server.url.clone(),
            title,
            file_name,
            video_bytes,
            subtitle_count,
        });

        let (subtitle_tx, mut subtitle_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut subtitles_done = selection.subtitles.is_empty();
        if !selection.subtitles.is_empty() {
            let handle = Arc::clone(&handle);
            let dir = config.subtitle_dir.clone();
            let token = random_suffix();
            let subtitles = selection.subtitles.clone();
            tokio::spawn(async move {
                let result = fetch_subtitles(handle, subtitles, dir, token).await;
                let _ = subtitle_tx.send(result);
            });
        }

        let mut interval = tokio::time::interval(PROGRESS_INTERVAL);
        loop {
            if stop.is_stopped() {
                break;
            }
            tokio::select! {
                _ = interval.tick() => {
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
                    notify(Event::Progress {
                        bytes: stats.progress_bytes.min(selected_bytes),
                        total_bytes: selected_bytes,
                        bytes_per_second: speed,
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

        server.shutdown();
        session.stop().await;
        Ok(())
    });

    runtime.shutdown_timeout(Duration::from_secs(2));
    result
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
        let dir = std::env::temp_dir().join(format!("ani-bt-{tag}-{}", random_suffix()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn config() -> Config {
        let dir = std::env::temp_dir().join("ani-bt-session-test");
        Config {
            download_dir: dir.join("bt"),
            meta_dir: dir.join("meta"),
            subtitle_dir: dir.join("subs"),
            subtitle_tags: vec!["chs".to_owned()],
        }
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

        std::fs::write(&video, vec![0x5au8; 1024]).unwrap();
        assert_eq!(local_cache(&config, source, Some(1)), CacheState::Partial);

        std::fs::write(&video, vec![0x5au8; 64 * 1024]).unwrap();
        assert_eq!(local_cache(&config, source, Some(1)), CacheState::Complete);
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
        let thread = std::thread::spawn(move || {
            run(
                source.to_owned(),
                config,
                None,
                thread_stop,
                Arc::new(Choice::default()),
                Arc::new(move |event| {
                    let _ = tx.lock().unwrap().send(event);
                }),
            )
        });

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
        thread.join().unwrap();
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
