//! AniBT RSS 解析。字段说明见 <https://wiki.anibt.net/docs/open-api/rss-anime>。

use serde::{Deserialize, Serialize};

use crate::SourceError;

/// RSS 里的一条发布。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Release {
    pub release_id: String,
    pub title: String,
    /// 信息哈希（40 位十六进制），拼磁力用。
    pub infohash: String,
    /// 候选来源站点，界面展示用。
    pub source: String,
    /// RSS 自带的完整磁力（含 tracker），有则优先于裸信息哈希。
    pub magnet_url: String,
    pub torrent_url: String,
    pub page_url: String,
    pub bgm_id: Option<i32>,
    pub anime_title: String,
    pub episode: Option<u32>,
    /// 如 `3`、`3-4`、`1-28+SPx11`。
    pub episode_key: String,
    /// 标题明确标注合集、但没写出集数区间。
    #[serde(default)]
    pub full_collection: bool,
    /// 播放时用来在种子 / 磁力里选文件的集号。
    ///
    /// 续作可能同时接受 Bangumi 连续集号和本季集号，这里记录候选实际命中的
    /// 那一套；搜索层之外的播放代码不必再猜。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_episode: Option<u32>,
    pub group: String,
    pub group_slug: String,
    pub resolution: String,
    pub languages: Vec<String>,
    /// `INTERNAL` / `EXTERNAL` / `NONE`。
    pub subtitle: String,
    pub format: String,
    pub file_size: u64,
    pub published_at: String,
    pub tags: Vec<String>,
    /// 流媒体候选（RSS/BT 候选为 `None`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<crate::StreamRelease>,
    /// 排序分，仅本地使用。
    #[serde(skip)]
    pub score: i32,
}

impl Release {
    pub fn is_batch(&self) -> bool {
        self.full_collection || self.episode_key.contains('-') || self.episode_key.contains('+')
    }

    /// `1-28` → `(1, 28)`；单集或无法解析时返回 `None`。
    pub fn episode_range(&self) -> Option<(u32, u32)> {
        let first = self.episode_key.split('+').next().unwrap_or("");
        let (start, end) = first.split_once('-')?;
        let start = start.trim().parse::<u32>().ok()?;
        let end = end.trim().parse::<u32>().ok()?;
        (start <= end).then_some((start, end))
    }

    /// 字幕是否含中文轨。
    pub fn has_chinese_subtitle(&self) -> bool {
        self.languages.iter().any(|language| {
            matches!(
                language.to_ascii_uppercase().as_str(),
                "CHS" | "CHT" | "CHI" | "SC" | "TC" | "ZH" | "ZH-HANS" | "ZH-HANT"
            )
        })
    }
}

pub fn parse_feed(xml: &str) -> Result<Vec<Release>, SourceError> {
    let document =
        roxmltree::Document::parse(xml).map_err(|err| SourceError::Parse(err.to_string()))?;
    let mut releases = Vec::new();

    for item in document
        .descendants()
        .filter(|node| node.tag_name().name() == "item")
    {
        let torrent = item
            .children()
            .find(|node| node.tag_name().name() == "torrent");
        let release_id = child_text(&item, "releaseId")
            .or_else(|| child_text(&item, "guid"))
            .unwrap_or_default();
        let title = child_text(&item, "title").unwrap_or_default();
        let infohash = torrent
            .and_then(|node| child_text(&node, "infohash"))
            .unwrap_or_default();
        let torrent_url = child_text(&item, "torrentUrl")
            .or_else(|| enclosure_url(&item))
            .unwrap_or_default();
        let page_url = child_text(&item, "releasePageUrl")
            .or_else(|| child_text(&item, "link"))
            .unwrap_or_default();
        let file_size = child_text(&item, "fileSize")
            .and_then(|value| value.parse::<u64>().ok())
            .or_else(|| {
                item.children()
                    .find(|node| node.tag_name().name() == "enclosure")
                    .and_then(|node| node.attribute("length"))
                    .and_then(|value| value.parse::<u64>().ok())
            })
            .unwrap_or(0);

        if infohash.is_empty() && torrent_url.is_empty() {
            continue;
        }

        let episode_key = child_text(&item, "episodeKey").unwrap_or_default();
        let full_collection = episode_key.is_empty() && crate::title::is_full_collection(&title);
        releases.push(Release {
            release_id,
            title,
            infohash: infohash.to_ascii_lowercase(),
            source: "AniBT".to_owned(),
            magnet_url: String::new(),
            torrent_url,
            page_url,
            bgm_id: child_text(&item, "bgmId").and_then(|value| value.parse().ok()),
            anime_title: child_text(&item, "animeTitle").unwrap_or_default(),
            episode: child_text(&item, "episode").and_then(|value| value.parse().ok()),
            episode_key,
            full_collection,
            source_episode: None,
            group: child_text(&item, "groupName").unwrap_or_default(),
            group_slug: child_text(&item, "groupSlug").unwrap_or_default(),
            resolution: child_text(&item, "resolution").unwrap_or_default(),
            languages: child_texts(&item, "language"),
            subtitle: child_text(&item, "subtitle").unwrap_or_default(),
            format: child_text(&item, "format").unwrap_or_default(),
            file_size,
            published_at: child_text(&item, "pubDate").unwrap_or_default(),
            tags: child_texts(&item, "customTag"),
            stream: None,
            score: 0,
        });
    }

    dedupe(&mut releases);
    Ok(releases)
}

fn child_text(node: &roxmltree::Node<'_, '_>, name: &str) -> Option<String> {
    node.children()
        .find(|child| child.tag_name().name() == name && child.is_element())
        .and_then(|child| child.text())
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

fn child_texts(node: &roxmltree::Node<'_, '_>, name: &str) -> Vec<String> {
    node.children()
        .filter(|child| child.tag_name().name() == name && child.is_element())
        .filter_map(|child| child.text())
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .collect()
}

fn enclosure_url(node: &roxmltree::Node<'_, '_>) -> Option<String> {
    node.children()
        .find(|child| child.tag_name().name() == "enclosure")
        .and_then(|child| child.attribute("url"))
        .map(str::to_owned)
}

fn dedupe(releases: &mut Vec<Release>) {
    let mut seen = std::collections::HashSet::new();
    releases.retain(|release| {
        let key = if release.infohash.is_empty() {
            release.release_id.clone()
        } else {
            release.infohash.clone()
        };
        !key.is_empty() && seen.insert(key)
    });
}
