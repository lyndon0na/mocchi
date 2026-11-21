//! 动漫花园、Mikan、Nyaa 的公开 RSS provider。
//!
//! 这三站都只能按标题搜索，集数由本地解析标题得到。每站先找单集，
//! 没有单集时再找包含目标集的合集。

use std::time::{Duration, Instant};

use crate::feed::{self, RawItem};
use crate::http;
use crate::rank::{episode_covers_any, rank_for_episodes};
use crate::rss::Release;
use crate::title;
use crate::{Provider, SearchOutcome, SourceError, SourceQuery};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Site {
    Dmhy,
    Mikan,
    Nyaa,
}

impl Site {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dmhy => "动漫花园",
            Self::Mikan => "Mikan",
            Self::Nyaa => "Nyaa",
        }
    }

    fn env_base(self) -> &'static str {
        match self {
            Self::Dmhy => "ANI_SOURCE_DMHY_BASE",
            Self::Mikan => "ANI_SOURCE_MIKAN_BASE",
            Self::Nyaa => "ANI_SOURCE_NYAA_BASE",
        }
    }

    fn default_base(self) -> &'static str {
        match self {
            Self::Dmhy => "https://share.dmhy.org",
            Self::Mikan => "https://mikanani.me",
            Self::Nyaa => "https://nyaa.si",
        }
    }
}

pub(crate) fn mikan_base() -> String {
    let base = std::env::var("ANI_SOURCE_MIKAN_BASE")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "https://mikanani.me".to_owned());
    base
}

#[derive(Debug, Clone)]
pub struct SiteConfig {
    pub base: String,
    pub timeout: Duration,
}

impl SiteConfig {
    pub fn new(base: impl Into<String>) -> Self {
        Self {
            base: base.into(),
            timeout: DEFAULT_TIMEOUT,
        }
    }
}

pub struct RssSite {
    site: Site,
    config: SiteConfig,
    agent: ureq::Agent,
}

impl RssSite {
    pub fn new(site: Site, config: SiteConfig) -> Self {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(config.timeout))
            .build()
            .into();
        Self {
            site,
            config,
            agent,
        }
    }

    pub fn from_env(site: Site) -> Self {
        let base = std::env::var(site.env_base())
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| site.default_base().to_owned());
        Self::new(site, SiteConfig::new(base))
    }

    pub fn dmhy() -> Self {
        Self::from_env(Site::Dmhy)
    }

    pub fn mikan() -> Self {
        Self::from_env(Site::Mikan)
    }

    pub fn nyaa() -> Self {
        Self::from_env(Site::Nyaa)
    }

    pub fn config(&self) -> &SiteConfig {
        &self.config
    }

    fn fetch(&self, title: &str, deadline: Instant) -> Result<Vec<Release>, SourceError> {
        let base = self.config.base.trim_end_matches('/');
        let url = match self.site {
            Site::Dmhy => format!("{base}/topics/rss/rss.xml"),
            Site::Mikan => format!("{base}/RSS/Search"),
            Site::Nyaa => format!("{base}/"),
        };
        let request = self.agent.get(&url);
        let request = match self.site {
            Site::Dmhy => request.query("keyword", title),
            Site::Mikan => request.query("searchstr", title),
            Site::Nyaa => request
                .query("page", "rss")
                .query("q", title)
                .query("c", "1_0")
                .query("f", "0"),
        };
        let request = http::with_deadline(request, self.config.timeout, deadline)?;
        let body = http::get_text(request)?;
        let releases = feed::parse_items(&body)?
            .into_iter()
            .filter_map(|item| release_from_item(self.site, item))
            .collect();
        Ok(releases)
    }
}

impl Provider for RssSite {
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

impl RssSite {
    fn search_inner(
        &self,
        query: &SourceQuery,
        deadline: Instant,
    ) -> Result<SearchOutcome, SourceError> {
        let titles: Vec<&str> = query
            .titles
            .iter()
            .map(|title| title.trim())
            .filter(|title| !title.is_empty())
            .collect();
        if titles.is_empty() {
            return Ok(empty("没有找到本集资源"));
        }

        // 明确季数以标题为准；普通第一季标题没有季数，按第一季过滤其它季，
        // 但「最终季」「Part 2」等歧义标题仍然不猜。
        let season = title::query_season(titles.iter().copied());
        let episodes = query.episodes();
        let mut first_error = None;
        let mut any_success = false;
        let mut season_filtered = false;
        let mut timed_out = false;
        let mut releases = Vec::new();
        let mut exact = Vec::new();
        let mut covering = Vec::new();
        for title in ordered_titles(self.site, &titles) {
            if deadline.saturating_duration_since(Instant::now()).is_zero() {
                timed_out = true;
                break;
            }
            let found = match self.fetch(title, deadline) {
                Ok(releases) => {
                    any_success = true;
                    releases
                        .into_iter()
                        .filter(|release| {
                            title::matches_titles(&release.title, titles.iter().copied())
                        })
                        .collect()
                }
                Err(error) => {
                    let fatal = matches!(
                        &error,
                        SourceError::Timeout | SourceError::RateLimited { .. }
                    );
                    timed_out |= matches!(&error, SourceError::Timeout);
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                    if fatal {
                        break;
                    }
                    continue;
                }
            };
            let found = match season {
                Some(season) => {
                    let (found, skipped) = filter_season(found, season, &episodes);
                    season_filtered |= skipped;
                    found
                }
                None => found,
            };

            if episodes.is_empty() {
                releases.extend(found);
                continue;
            }

            exact.extend(
                found
                    .iter()
                    .filter(|release| episodes.iter().any(|episode| is_exact(release, *episode)))
                    .cloned(),
            );
            covering.extend(
                found
                    .iter()
                    .filter(|release| episode_covers_any(&release.episode_key, &episodes))
                    .cloned(),
            );
        }

        dedupe_releases(&mut releases);
        dedupe_releases(&mut exact);
        dedupe_releases(&mut covering);

        if episodes.is_empty() {
            if !releases.is_empty() {
                return Ok(finish(releases, &[], query, timeout_note(None, timed_out)));
            }
        } else if !exact.is_empty() {
            return Ok(finish(
                exact,
                &episodes,
                query,
                timeout_note(None, timed_out),
            ));
        } else if !covering.is_empty() {
            return Ok(finish(
                covering,
                &episodes,
                query,
                timeout_note(Some("没有单集发布，显示包含本集的合集"), timed_out),
            ));
        }

        if timed_out {
            return Ok(empty("资源搜索超时，显示部分结果"));
        }
        if any_success {
            return Ok(empty(if season_filtered {
                "没有找到本集资源（已过滤其它季数）"
            } else {
                "没有找到本集资源"
            }));
        }
        Err(first_error.unwrap_or_else(|| SourceError::Network("资源搜索失败".to_owned())))
    }
}

fn dedupe_releases(releases: &mut Vec<Release>) {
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

fn timeout_note(base: Option<&str>, timed_out: bool) -> Option<String> {
    match (base, timed_out) {
        (Some(base), true) => Some(format!("{base}；资源搜索超时，显示部分结果")),
        (Some(base), false) => Some(base.to_owned()),
        (None, true) => Some("资源搜索超时，显示部分结果".to_owned()),
        (None, false) => None,
    }
}

fn is_exact(release: &Release, episode: u32) -> bool {
    release.episode == Some(episode) && !release.is_batch()
}

fn filter_season(releases: Vec<Release>, season: u32, episodes: &[u32]) -> (Vec<Release>, bool) {
    let mut skipped = false;
    let releases = releases
        .into_iter()
        .filter(|release| {
            if title::season_matches(&release.title, season) {
                return true;
            }
            // 只有本来可能被选中的候选才值得提示，避免把无关集数也算进来。
            if episodes.is_empty()
                || episodes.iter().any(|episode| is_exact(release, *episode))
                || episode_covers_any(&release.episode_key, episodes)
            {
                skipped = true;
            }
            false
        })
        .collect();
    (releases, skipped)
}

/// Nyaa 的索引以罗马音 / 英文为主，先试拉丁字母标题，避免中文标题白跑一次。
fn ordered_titles<'a>(site: Site, titles: &[&'a str]) -> Vec<&'a str> {
    if site != Site::Nyaa {
        return titles.to_vec();
    }
    let mut titles = titles.to_vec();
    titles.sort_by_key(|title| !title.chars().any(|ch| ch.is_ascii_alphabetic()));
    titles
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

pub(crate) fn release_from_item(site: Site, item: RawItem) -> Option<Release> {
    if item.title.trim().is_empty() {
        return None;
    }

    let infohash = match site {
        Site::Dmhy => infohash_from_magnet(&item.enclosure_url)
            .or_else(|| infohash_from_url(&item.link))
            .unwrap_or_default(),
        Site::Mikan => infohash_from_url(&item.link)
            .or_else(|| infohash_from_url(&item.torrent_link))
            .unwrap_or_default(),
        Site::Nyaa => normalize_hash(&item.info_hash).unwrap_or_default(),
    };
    let magnet_url = if item.enclosure_url.trim().starts_with("magnet:") {
        normalize_magnet(&item.enclosure_url)
    } else {
        String::new()
    };
    let torrent_url = match site {
        Site::Dmhy | Site::Mikan => http_url(&item.enclosure_url),
        Site::Nyaa => http_url(&item.link).or_else(|| http_url(&item.torrent_link)),
    }
    .unwrap_or_default();

    if infohash.is_empty() && magnet_url.is_empty() && torrent_url.is_empty() {
        return None;
    }

    let (episode, episode_key) = title::parse_episode(&item.title);
    let mut file_size = item.enclosure_length;
    if file_size < 1024 * 1024 {
        file_size = item.content_length;
    }
    if file_size == 0 {
        file_size = title::parse_size(&item.size_text);
    }
    let published_at = if item.pub_date.is_empty() {
        item.torrent_pub_date
    } else {
        item.pub_date
    };
    let release_id = if !item.guid.is_empty() && item.guid != item.title {
        item.guid.clone()
    } else if !item.link.is_empty() {
        item.link.clone()
    } else {
        torrent_url.clone()
    };

    Some(Release {
        release_id,
        title: item.title.clone(),
        infohash,
        source: site.label().to_owned(),
        magnet_url,
        torrent_url,
        page_url: item.link,
        bgm_id: None,
        anime_title: String::new(),
        episode,
        episode_key,
        source_episode: None,
        group: title::group(&item.title),
        group_slug: String::new(),
        resolution: title::resolution(&item.title),
        languages: title::languages(&item.title),
        subtitle: title::subtitle(&item.title),
        format: title::format(&item.title),
        file_size,
        published_at,
        tags: title::tags(&item.title),
        score: 0,
    })
}

fn http_url(value: &str) -> Option<String> {
    let value = value.trim();
    (value.starts_with("http://") || value.starts_with("https://")).then(|| value.to_owned())
}

pub(crate) fn infohash_from_magnet(link: &str) -> Option<String> {
    let link = link.trim();
    let query = link.strip_prefix("magnet:?")?;
    for part in query.split('&') {
        let lower = part.to_ascii_lowercase();
        if let Some(index) = lower.find("xt=urn:btih:") {
            let value = &part[index + "xt=urn:btih:".len()..];
            if let Some(hash) = normalize_hash(value) {
                return Some(hash);
            }
        }
    }
    None
}

/// 把动漫花园的 base32 BTIH 换成 40 位十六进制，保留 dn / tracker。
pub(crate) fn normalize_magnet(link: &str) -> String {
    let link = link.trim();
    let Some(query) = link.strip_prefix("magnet:?") else {
        return link.to_owned();
    };
    let mut parts = Vec::new();
    for part in query.split('&') {
        let lower = part.to_ascii_lowercase();
        if let Some(index) = lower.find("xt=urn:btih:") {
            let value = &part[index + "xt=urn:btih:".len()..];
            if let Some(hash) = normalize_hash(value) {
                parts.push(format!("xt=urn:btih:{hash}"));
                continue;
            }
        }
        parts.push(part.to_owned());
    }
    format!("magnet:?{}", parts.join("&"))
}

fn infohash_from_url(url: &str) -> Option<String> {
    let segment = url.rsplit('/').next()?;
    let segment = segment.split(['?', '#']).next()?;
    normalize_hash(segment.trim_end_matches(".torrent"))
}

fn normalize_hash(value: &str) -> Option<String> {
    let value = value.trim();
    if value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Some(value.to_ascii_lowercase())
    } else if value.len() == 32 {
        base32_hash(value)
    } else {
        None
    }
}

fn base32_hash(value: &str) -> Option<String> {
    let value = value.to_ascii_uppercase();
    let mut buffer = 0_u32;
    let mut bits = 0_u32;
    let mut bytes = Vec::with_capacity(20);
    for byte in value.bytes() {
        let digit = match byte {
            b'A'..=b'Z' => u32::from(byte - b'A'),
            b'2'..=b'7' => u32::from(byte - b'2') + 26,
            _ => return None,
        };
        buffer = (buffer << 5) | digit;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    (bytes.len() == 20).then(|| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_base32_infohash() {
        assert_eq!(
            normalize_hash("RZHII4NSE3RRD233HN3UO3XMPA2AKLN5").as_deref(),
            Some("8e4e8471b226e311eb7b3b77476eec7834052dbd")
        );
    }

    #[test]
    fn extracts_infohash_from_mikan_episode_url() {
        assert_eq!(
            infohash_from_url(
                "https://mikanani.me/Home/Episode/8e4e8471b226e311eb7b3b77476eec7834052dbd"
            )
            .as_deref(),
            Some("8e4e8471b226e311eb7b3b77476eec7834052dbd")
        );
    }

    #[test]
    fn rewrites_base32_magnet_to_hex_and_keeps_trackers() {
        let magnet = normalize_magnet(
            "magnet:?xt=urn:btih:RZHII4NSE3RRD233HN3UO3XMPA2AKLN5&dn=test&tr=udp%3A%2F%2Ftracker",
        );
        assert!(magnet.contains("xt=urn:btih:8e4e8471b226e311eb7b3b77476eec7834052dbd"));
        assert!(magnet.contains("dn=test"));
        assert!(magnet.contains("tr=udp"));
    }

    #[test]
    fn nyaa_tries_latin_titles_first_without_reordering_other_sites() {
        let titles = vec!["葬送的芙莉莲", "Sousou no Frieren", "葬送のフリーレン"];
        assert_eq!(
            ordered_titles(Site::Nyaa, &titles),
            vec!["Sousou no Frieren", "葬送的芙莉莲", "葬送のフリーレン"]
        );
        assert_eq!(
            ordered_titles(Site::Dmhy, &titles),
            vec!["葬送的芙莉莲", "Sousou no Frieren", "葬送のフリーレン"]
        );
    }
}
