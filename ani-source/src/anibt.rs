use std::sync::Mutex;
use std::time::Duration;

use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};

use crate::bencode;
use crate::error::SourceError;
use crate::rank::{episode_covers, rank};
use crate::rss::{parse_feed, Release};
use crate::SourceQuery;

const RSS_LIMIT: u32 = 100;
const TRACKER_LIMIT: usize = 8;

#[derive(Debug, Clone)]
pub struct AniBtConfig {
    pub base: String,
    pub timeout: Duration,
}

impl Default for AniBtConfig {
    fn default() -> Self {
        Self {
            base: std::env::var("ANI_SOURCE_ANIBT_BASE")
                .ok()
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(|| "https://anibt.net".to_owned()),
            timeout: Duration::from_secs(15),
        }
    }
}

pub struct AniBt {
    config: AniBtConfig,
    agent: ureq::Agent,
    magnet_cache: Mutex<Vec<(String, String)>>,
}

#[derive(Debug)]
pub struct SearchOutcome {
    pub releases: Vec<Release>,
    pub note: Option<String>,
}

pub trait Provider {
    fn search(&self, query: &SourceQuery) -> Result<SearchOutcome, SourceError>;
    fn magnet(&self, release: &Release) -> Result<String, SourceError>;
}

impl AniBt {
    pub fn new(config: AniBtConfig) -> Self {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(config.timeout))
            .build()
            .into();
        Self {
            config,
            agent,
            magnet_cache: Mutex::new(Vec::new()),
        }
    }

    pub fn from_env() -> Self {
        Self::new(AniBtConfig::default())
    }

    pub fn config(&self) -> &AniBtConfig {
        &self.config
    }

    fn fetch_anime(&self, bgm_id: i32, episode: Option<u32>) -> Result<Vec<Release>, SourceError> {
        let mut request = self
            .agent
            .get(&format!("{}/rss/anime.xml", self.config.base))
            .query("bgmId", bgm_id.to_string())
            .query("limit", RSS_LIMIT.to_string());
        if let Some(episode) = episode {
            request = request.query("episode", episode.to_string());
        }
        let body = self.call(request)?;
        parse_feed(&body)
    }

    fn fetch_magnets(
        &self,
        title: &str,
        episode: Option<u32>,
    ) -> Result<Vec<Release>, SourceError> {
        let mut request = self
            .agent
            .get(&format!("{}/rss/magnets.xml", self.config.base))
            .query("q", title)
            .query("limit", RSS_LIMIT.to_string());
        if let Some(episode) = episode {
            request = request.query("episode", episode.to_string());
        }
        let body = self.call(request)?;
        parse_feed(&body)
    }

    fn call(
        &self,
        request: ureq::RequestBuilder<ureq::typestate::WithoutBody>,
    ) -> Result<String, SourceError> {
        let mut response = request
            .call()
            .map_err(|err| SourceError::Network(err.to_string()))?;
        let status = response.status().as_u16();
        if status == 429 {
            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.trim().parse().ok());
            return Err(SourceError::RateLimited { retry_after });
        }
        if !(200..300).contains(&status) {
            return Err(SourceError::Http { status });
        }
        response
            .body_mut()
            .read_to_string()
            .map_err(|err| SourceError::Network(err.to_string()))
    }

    fn fetch_bytes(&self, url: &str) -> Result<Vec<u8>, SourceError> {
        let mut response = self
            .agent
            .get(url)
            .call()
            .map_err(|err| SourceError::Network(err.to_string()))?;
        let status = response.status().as_u16();
        if status == 429 {
            return Err(SourceError::RateLimited { retry_after: None });
        }
        if !(200..300).contains(&status) {
            return Err(SourceError::Http { status });
        }
        response
            .body_mut()
            .read_to_vec()
            .map_err(|err| SourceError::Network(err.to_string()))
    }
}

impl Provider for AniBt {
    fn search(&self, query: &SourceQuery) -> Result<SearchOutcome, SourceError> {
        if query.bgm_id > 0 {
            if let Some(episode) = query.episode {
                let exact = self.fetch_anime(query.bgm_id, Some(episode))?;
                if !exact.is_empty() {
                    return Ok(finish(exact, query.episode, None));
                }
                let all = self.fetch_anime(query.bgm_id, None)?;
                let covering = filter_episode(&all, episode);
                if !covering.is_empty() {
                    return Ok(finish(
                        covering,
                        query.episode,
                        Some("没有单集发布，显示包含本集的合集".to_owned()),
                    ));
                }
            } else {
                let all = self.fetch_anime(query.bgm_id, None)?;
                if !all.is_empty() {
                    return Ok(finish(all, query.episode, None));
                }
            }
        }

        for title in query.titles.iter().filter(|title| !title.trim().is_empty()) {
            let mut found = self.fetch_magnets(title, query.episode)?;
            if found.is_empty() {
                if let Some(episode) = query.episode {
                    let all = self.fetch_magnets(title, None)?;
                    found = filter_episode(&all, episode);
                }
            }
            if !found.is_empty() {
                return Ok(finish(
                    found,
                    query.episode,
                    Some("按番剧标题搜索".to_owned()),
                ));
            }
        }

        Ok(SearchOutcome {
            releases: Vec::new(),
            note: Some("没有找到本集资源".to_owned()),
        })
    }

    fn magnet(&self, release: &Release) -> Result<String, SourceError> {
        if let Ok(cache) = self.magnet_cache.lock() {
            if let Some((_, magnet)) = cache
                .iter()
                .find(|(release_id, _)| release_id == &release.release_id)
            {
                return Ok(magnet.clone());
            }
        }
        if release.infohash.len() != 40 || !release.infohash.chars().all(|c| c.is_ascii_hexdigit())
        {
            return Err(SourceError::Parse("种子缺少有效的信息哈希".to_owned()));
        }
        if release.torrent_url.is_empty() {
            return Err(SourceError::Parse("种子缺少下载地址".to_owned()));
        }

        let bytes = self.fetch_bytes(&release.torrent_url)?;
        let trackers = bencode::trackers(&bytes)?;
        let name = utf8_percent_encode(&release.title, NON_ALPHANUMERIC);
        let mut magnet = format!(
            "magnet:?xt=urn:btih:{}&dn={name}",
            release.infohash.to_ascii_lowercase()
        );
        for tracker in trackers.iter().take(TRACKER_LIMIT) {
            let tracker = utf8_percent_encode(tracker, NON_ALPHANUMERIC);
            magnet.push_str("&tr=");
            magnet.push_str(&tracker.to_string());
        }

        if let Ok(mut cache) = self.magnet_cache.lock() {
            if cache.len() >= 32 {
                cache.remove(0);
            }
            cache.push((release.release_id.clone(), magnet.clone()));
        }
        Ok(magnet)
    }
}

fn filter_episode(releases: &[Release], episode: u32) -> Vec<Release> {
    releases
        .iter()
        .filter(|release| {
            release.episode == Some(episode) || episode_covers(&release.episode_key, episode)
        })
        .cloned()
        .collect()
}

fn finish(mut releases: Vec<Release>, episode: Option<u32>, note: Option<String>) -> SearchOutcome {
    rank(&mut releases, episode);
    SearchOutcome { releases, note }
}
