//! Mikan 按 Bangumi ID 查询：先查 bangumi-data 得到 mikan id，再取整季 RSS。

use std::time::{Duration, Instant};

use crate::bangumi_data;
use crate::http;
use crate::rank::{episode_covers_any, rank_for_episodes};
use crate::rss::Release;
use crate::site::{self, Site, SiteConfig};
use crate::title;
use crate::{feed, Provider, SearchOutcome, SourceError, SourceQuery};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(12);

pub struct MikanById {
    config: SiteConfig,
    agent: ureq::Agent,
}

impl MikanById {
    pub fn new(config: SiteConfig) -> Self {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(config.timeout))
            .build()
            .into();
        Self { config, agent }
    }

    pub fn from_env() -> Self {
        let mut config = SiteConfig::new(site::mikan_base());
        config.timeout = DEFAULT_TIMEOUT;
        Self::new(config)
    }

    fn fetch(&self, mikan_id: &str, deadline: Instant) -> Result<Vec<Release>, SourceError> {
        let base = self.config.base.trim_end_matches('/');
        let request = self
            .agent
            .get(&format!("{base}/RSS/Bangumi"))
            .query("bangumiId", mikan_id);
        let request = http::with_deadline(request, self.config.timeout, deadline)?;
        let body = http::get_text(request)?;
        let releases = feed::parse_items(&body)?
            .into_iter()
            .filter_map(|item| site::release_from_item(Site::Mikan, item))
            .collect();
        Ok(releases)
    }

    fn search_inner(
        &self,
        query: &SourceQuery,
        deadline: Instant,
    ) -> Result<SearchOutcome, SourceError> {
        let Some(mikan_id) = (query.bgm_id > 0)
            .then(|| bangumi_data::mikan_id(query.bgm_id))
            .flatten()
        else {
            return Ok(empty());
        };

        let mut releases = match self.fetch(&mikan_id, deadline) {
            Ok(releases) => releases,
            Err(SourceError::Http { status: 404 }) => return Ok(empty()),
            Err(error) => return Err(error),
        };
        dedupe(&mut releases);
        let season = title::query_season(query.titles.iter().map(String::as_str));
        let releases = if let Some(season) = season {
            releases
                .into_iter()
                .filter(|release| title::season_matches(&release.title, season))
                .collect()
        } else {
            releases
        };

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

        Ok(empty())
    }
}

impl Provider for MikanById {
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

fn empty() -> SearchOutcome {
    SearchOutcome {
        releases: Vec::new(),
        note: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed_xml(items: &[(&str, &str)]) -> String {
        let body = items
            .iter()
            .map(|(hash, title)| {
                format!(
                    r#"<item>
<guid isPermaLink="false">{hash}</guid>
<link>https://mikanani.me/Home/Episode/{hash}</link>
<title>{title}</title>
<description>test</description>
<torrent xmlns="https://mikanani.me/0.1/">
<contentLength>600000000</contentLength>
<pubDate>2026-11-20T23:42:00</pubDate>
</torrent>
<enclosure type="application/x-bittorrent" length="600000000" url="https://mikanani.me/Download/20261120/{hash}.torrent" />
</item>"#
                )
            })
            .collect::<Vec<_>>()
            .join("");
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?><rss version="2.0"><channel><title>Mikan Project</title>{body}</channel></rss>"#
        )
    }

    fn query(bgm_id: i32, episode: u32) -> SourceQuery {
        SourceQuery {
            bgm_id,
            episode: Some(episode),
            alternate_episode: None,
            titles: vec!["上伊那牡丹，酒醉身姿似百合花般".to_owned()],
        }
    }

    #[test]
    fn fetches_whole_bangumi_feed_by_mikan_id_and_filters_episode() {
        bangumi_data::inject_mikan_id(543360, "3905");
        let server = httpmock::MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(httpmock::Method::GET)
                .path("/RSS/Bangumi")
                .query_param("bangumiId", "3905");
            then.status(200).body(feed_xml(&[
                (
                    "1111111111111111111111111111111111111111",
                    "[北宇治字幕组] 上伊那牡丹，酒醉身姿似百合花般 [12][WebRip][1080p][简繁日内封]",
                ),
                (
                    "2222222222222222222222222222222222222222",
                    "[北宇治字幕组] 上伊那牡丹，酒醉身姿似百合花般 [11][WebRip][1080p][简繁日内封]",
                ),
            ]));
        });
        let mut config = SiteConfig::new(server.base_url());
        config.timeout = Duration::from_secs(3);
        let provider = MikanById::new(config);

        let outcome = provider.search(&query(543360, 12)).expect("search");
        mock.assert();

        assert_eq!(outcome.releases.len(), 1);
        assert_eq!(
            outcome.releases[0].infohash,
            "1111111111111111111111111111111111111111"
        );
        assert_eq!(outcome.releases[0].source, "Mikan");
        assert_eq!(outcome.releases[0].file_size, 600_000_000);
        assert!(outcome.releases[0].torrent_url.ends_with(".torrent"));
    }

    #[test]
    fn unknown_bangumi_id_skips_request() {
        let server = httpmock::MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(httpmock::Method::GET).path("/RSS/Bangumi");
            then.status(200).body(feed_xml(&[]));
        });
        let mut config = SiteConfig::new(server.base_url());
        config.timeout = Duration::from_secs(3);
        let provider = MikanById::new(config);

        let outcome = provider.search(&query(999999, 12)).expect("search");

        assert!(outcome.releases.is_empty());
        mock.assert_calls(0);
    }
}
