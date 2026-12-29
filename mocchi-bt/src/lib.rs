//! 按需 BT：磁力 → 选片 → 只下需要的文件 → 本地 HTTP Range 串流。
//!
//! 这个 crate 不碰界面，也不启动 mpv。调用方拿到 [`Event::Streaming`] 里的
//! 本地 URL 后直接交给播放器即可；字幕在后台下载完成后再通过
//! [`Event::Subtitles`] 补挂。
//!
//! 边界：
//! - 只服务一个视频文件，不做网盘式的任务列表；
//! - 只下载选中的视频与匹配字幕，不做整包下载；
//! - 下载完成后不主动停止会话，调用方可以让它继续上传已有分片；不做 RSS、
//!   自动搜源和做种策略，生命周期仍由调用方持有。

mod config;
mod filter;
pub mod range;
mod select;
mod server;
mod session;

pub use config::{default_subtitle_tags, Config};
pub use filter::{set_peer_blacklist, DEFAULT_PEER_BLACKLIST};
pub use session::{
    cache_key, cached_file, cached_ranges, cached_resources, local_cache, set_shared_limits,
    CacheIndex, CacheState, CachedResource, Event, Session, StopToken,
};

/// 种子里的一个文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// librqbit 的文件 id；`stream` 与 `only_files` 都用它。
    pub index: usize,
    /// 种子内的相对路径。
    pub path: std::path::PathBuf,
    pub len: u64,
}

/// 种子里的一个可播放视频，用于合集选集。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFile {
    /// librqbit 的文件 id。
    pub index: usize,
    /// 种子内的相对路径。
    pub path: std::path::PathBuf,
    pub len: u64,
    /// 从文件名解析出的集数；识别不到时为 `None`。
    pub episode: Option<u32>,
}
