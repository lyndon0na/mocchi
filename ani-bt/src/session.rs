use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use librqbit::{
    AddTorrent, AddTorrentOptions, DhtSessionConfig, ListenerOptions, Session as RqbitSession,
    SessionOptions,
};
use tokio::io::AsyncReadExt;

use crate::config::Config;
use crate::select::{auto_video, safe_file_name, selection, video_files, video_title};
use crate::server::StreamServer;
use crate::{Entry, VideoFile};

const SUBTITLE_DOWNLOAD_LIMIT: u64 = 16 * 1024 * 1024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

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
        notify(Event::Resolving);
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

        let added = tokio::select! {
            result = session.add_torrent(
                AddTorrent::from_url(source),
                Some(AddTorrentOptions {
                    paused: true,
                    overwrite: true,
                    ..AddTorrentOptions::default()
                }),
            ) => result.map_err(|err| format!("添加种子失败：{err}"))?,
            _ = wait_stopped(&stop) => {
                session.stop().await;
                return Ok(());
            }
        };
        let handle = added
            .into_handle()
            .ok_or_else(|| "磁力没有返回可管理的种子".to_owned())?;

        tokio::select! {
            result = handle.wait_until_initialized() => {
                result.map_err(|err| format!("获取种子信息失败：{err}"))?;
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
        let video = match auto_video(&candidates, episode) {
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
                candidates
                    .into_iter()
                    .find(|video| video.index == index)
                    .ok_or_else(|| "所选文件不在种子中".to_owned())?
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

    fn config() -> Config {
        let dir = std::env::temp_dir().join("ani-bt-session-test");
        Config {
            download_dir: dir.join("bt"),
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
