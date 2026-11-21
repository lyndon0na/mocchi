//! AnimeGarden 聚合站：按 Bangumi subject id 直接取动漫花园 / 萌番组的资源。
//!
//! AnimeGarden 的 `feed.xml?subject=…` 已经在服务端按 subject 归好，并补全了
//! tracker，因此这里不需要再按标题匹配，只需在本地按集数筛选。

use std::time::{Duration, Instant};

use crate::feed;
use crate::http;
use crate::rank::{episode_covers_any, rank_for_episodes};
use crate::rss::Release;
use crate::site;
use crate::title;
use crate::{Provider, SearchOutcome, SourceError, SourceQuery};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(12);
const PAGE_SIZE: usize = 300;

#[derive(Debug, Clone)]
pub struct AnimeGardenConfig {
    pub base: String,
    pub timeout: Duration,
}

impl AnimeGardenConfig {
    pub fn new(base: impl Into<String>) -> Self {
        Self {
            base: base.into(),
            timeout: DEFAULT_TIMEOUT,
        }
    }
}

impl Default for AnimeGardenConfig {
    fn default() -> Self {
        Self::new(
            std::env::var("ANI_SOURCE_ANIMEGARDEN_BASE")
                .ok()
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(|| "https://api.animes.garden".to_owned()),
        )
    }
}

pub struct AnimeGarden {
    config: AnimeGardenConfig,
    agent: ureq::Agent,
}

impl AnimeGarden {
    pub fn new(config: AnimeGardenConfig) -> Self {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(config.timeout))
            .build()
            .into();
        Self { config, agent }
    }

    pub fn from_env() -> Self {
        Self::new(AnimeGardenConfig::default())
    }

    pub fn config(&self) -> &AnimeGardenConfig {
        &self.config
    }

    fn fetch(&self, bgm_id: i32, deadline: Instant) -> Result<Vec<Release>, SourceError> {
        let base = self.config.base.trim_end_matches('/');
        let request = self
            .agent
            .get(&format!("{base}/feed.xml"))
            .query("subject", bgm_id.to_string())
            .query("pageSize", PAGE_SIZE.to_string());
        let request = http::with_deadline(request, self.config.timeout, deadline)?;
        let body = http::get_text(request)?;
        let releases = feed::parse_items(&body)?
            .into_iter()
            .filter_map(|item| release_from_item(item, bgm_id))
            .collect();
        Ok(releases)
    }

    fn search_inner(
        &self,
        query: &SourceQuery,
        deadline: Instant,
    ) -> Result<SearchOutcome, SourceError> {
        if query.bgm_id <= 0 {
            return Ok(SearchOutcome {
                releases: Vec::new(),
                note: None,
            });
        }

        let mut releases = match self.fetch(query.bgm_id, deadline) {
            Ok(releases) => releases,
            Err(SourceError::Http { status: 404 }) => return Ok(empty("没有找到本集资源")),
            Err(error) => return Err(error),
        };
        dedupe(&mut releases);

        let episodes = query.episodes();
        if episodes.is_empty() {
            return Ok(finish(releases, &[], query, None));
        }

        let exact: Vec<Release> = releases
            .iter()
            .filter(|release| {
                !release.is_batch()
                    && release
                        .episode
                        .is_some_and(|episode| episodes.contains(&episode))
            })
            .cloned()
            .collect();
        if !exact.is_empty() {
            return Ok(finish(exact, &episodes, query, None));
        }

        let covering: Vec<Release> = releases
            .into_iter()
            .filter(|release| episode_covers_any(&release.episode_key, &episodes))
            .collect();
        if !covering.is_empty() {
            return Ok(finish(
                covering,
                &episodes,
                query,
                Some("没有单集发布，显示包含本集的合集".to_owned()),
            ));
        }

        Ok(empty("没有找到本集资源"))
    }
}

impl Provider for AnimeGarden {
    fn search(&self, query: &SourceQuery) -> Result<SearchOutcome, SourceError> {
        self.search_inner(query, Instant::now() + Duration::from_secs(120))
    }

    fn search_with_deadline(
        &self,
        query: &SourceQuery,
        deadline: Instant,
    ) -> Result<SearchOutcome, SourceError> {
        self.search_inner(query, deadline)
    }

    fn magnet(&self, release: &Release) -> Result<String, SourceError> {
        crate::magnet::for_release(release)
    }
}

fn release_from_item(item: feed::RawItem, bgm_id: i32) -> Option<Release> {
    let title = item.title.trim();
    if title.is_empty() {
        return None;
    }

    let magnet_url = if item.enclosure_url.trim().starts_with("magnet:") {
        site::normalize_magnet(&item.enclosure_url)
    } else {
        String::new()
    };
    let infohash = site::infohash_from_magnet(&magnet_url).unwrap_or_default();
    if infohash.is_empty() && magnet_url.is_empty() {
        return None;
    }

    let (episode, episode_key) = title::parse_episode(title);
    let file_size = if item.enclosure_length > 0 {
        item.enclosure_length
    } else {
        title::parse_size(&item.size_text)
    };
    let source = source_label(&item.link);

    Some(Release {
        release_id: item.guid,
        title: title.to_owned(),
        infohash,
        source: source.to_owned(),
        magnet_url,
        torrent_url: String::new(),
        page_url: item.link,
        bgm_id: Some(bgm_id),
        anime_title: String::new(),
        episode,
        episode_key,
        source_episode: None,
        group: title::group(title),
        group_slug: String::new(),
        resolution: title::resolution(title),
        languages: title::languages(title),
        subtitle: title::subtitle(title),
        format: title::format(title),
        file_size,
        published_at: item.pub_date,
        tags: title::tags(title),
        score: 0,
    })
}

fn source_label(link: &str) -> &'static str {
    if link.contains("/detail/dmhy/") {
        "动漫花园"
    } else if link.contains("/detail/moe/") {
        "萌番组"
    } else {
        "AnimeGarden"
    }
}

fn dedupe(releases: &mut Vec<Release>) {
    let mut seen = std::collections::HashSet::new();
    releases.retain(|release| {
        let key = if release.infohash.is_empty() {
            release.release_id.clone()
        } else {
            release.infohash.clone()
        };
        key.is_empty() || seen.insert(key)
    });
}

fn finish(
    mut releases: Vec<Release>,
    episodes: &[u32],
    query: &SourceQuery,
    note: Option<String>,
) -> SearchOutcome {
    for release in &mut releases {
        release.source_episode = query.source_episode(release);
    }
    rank_for_episodes(&mut releases, episodes);
    SearchOutcome { releases, note }
}

fn empty(note: &str) -> SearchOutcome {
    SearchOutcome {
        releases: Vec::new(),
        note: Some(note.to_owned()),
    }
}
