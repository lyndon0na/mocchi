//! 番剧片源搜索：按 Bangumi ID + 集数找到可播放的种子。
//!
//! 只做「搜索、排序、拼磁力」三件事，不下载、不解析视频、不碰界面。
//! 第一版 provider 是 AniBT 的公开 RSS；失败时由调用方回退到手动磁力。

mod aggregate;
mod anibt;
mod bencode;
mod error;
mod feed;
mod http;
mod magnet;
mod rank;
mod rss;
mod site;
mod title;

pub use aggregate::Sources;
pub use anibt::{AniBt, AniBtConfig, Provider, SearchOutcome};
pub use error::SourceError;
pub use rank::{episode_covers, rank};
pub use rss::{parse_feed, Release};
pub use site::{RssSite, Site, SiteConfig};

/// 一次片源搜索的条件。
#[derive(Debug, Clone, Default)]
pub struct SourceQuery {
    /// Bangumi 的 subject id；0 表示未知，跳过按番剧查询。
    pub bgm_id: i32,
    /// 目标集数；`None` 表示整季。
    pub episode: Option<u32>,
    /// 备用标题（中文名、原名、别名），只在按 `bgm_id` 查不到时使用。
    pub titles: Vec<String>,
}
