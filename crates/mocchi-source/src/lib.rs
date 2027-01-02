//! 番剧资源搜索与流媒体解析：按 Bangumi ID + 集数找到可播放的种子或在线线路。
//!
//! 覆盖公开 RSS / API、Kazumi 声明式规则与 Animeko 数据源订阅；只做搜索、排序、
//! 拼磁力和播放前解析，不下载、不启动播放器、不碰界面。

mod aggregate;
mod anibt;
mod animegarden;
mod bangumi_data;
mod bencode;
mod error;
mod feed;
mod http;
pub mod jsonapi;
mod jsonpath;
pub mod kazumi;
pub mod kazumi_import;
pub mod kazumi_media;
mod magnet;
mod mikan_by_id;
mod rank;
mod rss;
mod site;
pub mod stream;
pub mod subscription;
mod title;
pub mod webselector;

pub use aggregate::{SourceProviders, SourceStatus, SourceStatusKind, Sources};
pub use anibt::{AniBt, AniBtConfig, Provider, SearchOutcome};
pub use animegarden::{AnimeGarden, AnimeGardenConfig};
pub use error::SourceError;
pub use mikan_by_id::MikanById;
pub use rank::{episode_covers, rank};
pub use rss::{parse_feed, Release};
pub use site::{RssSite, Site, SiteConfig};
pub use stream::{
    decode_stream_uri, encode_stream_uri, is_stream_uri, merge_headers, playback_page_request,
    resolve_stream, stream_release, PlaybackPageRequest, StreamRelease, StreamTarget,
};
pub use subscription::{
    build_provider, fetch_subscription, parse_subscription, AnimekoSource, AnimekoSubscription,
    SourceFactory,
};

/// 一次资源搜索的条件。
#[derive(Debug, Clone, Default)]
pub struct SourceQuery {
    /// Bangumi 的 subject id；0 表示未知，跳过按番剧查询。
    pub bgm_id: i32,
    /// Bangumi 侧的目标集数；`None` 表示整季。续作可能是跨季连续的集号。
    pub episode: Option<u32>,
    /// 资源侧按本季重新编号的集数，例如第三季第 1 集对应 `1`。
    ///
    /// 与 `episode` 相同时会被忽略；搜索会同时接受两套编号。
    pub alternate_episode: Option<u32>,
    /// Bangumi 本季第一话的集号减一；非零表示条目沿用跨季连续集号。
    ///
    /// 站点把多季合集放在未标季数的条目里时，只有连续集号能对准其中的本篇集数。
    pub episode_offset: u32,
    /// 备用标题（中文名、原名、别名），只在按 `bgm_id` 查不到时使用。
    pub titles: Vec<String>,
}

impl SourceQuery {
    /// 搜索时接受的所有集号，Bangumi 连续集号在前。
    pub fn episodes(&self) -> Vec<u32> {
        let mut episodes = Vec::with_capacity(2);
        if let Some(episode) = self.episode {
            episodes.push(episode);
        }
        if let Some(episode) = self.alternate_episode {
            if !episodes.contains(&episode) {
                episodes.push(episode);
            }
        }
        episodes
    }

    /// 这个候选在播放时应该用哪个集号去种子 / 磁力里选文件。
    ///
    /// 单集直接取命中的编号；合集同时覆盖两套编号时优先 Bangumi 连续集号，
    /// 因为这种通常是跨季连续编号的整包。只覆盖本季编号的合集则用本季编号。
    pub fn source_episode(&self, release: &Release) -> Option<u32> {
        let episode = self.episode?;
        if release.episode == Some(episode) && !release.is_batch() {
            return Some(episode);
        }
        if let Some(alternate) = self.alternate_episode {
            if release.episode == Some(alternate) && !release.is_batch() {
                return Some(alternate);
            }
        }
        if release.full_collection && release.episode_range().is_none() {
            return self.alternate_episode.or(Some(episode));
        }

        let (start, end) = release.episode_range()?;
        if start <= episode && episode <= end {
            return Some(episode);
        }
        self.alternate_episode
            .filter(|alternate| start <= *alternate && *alternate <= end)
    }
}
