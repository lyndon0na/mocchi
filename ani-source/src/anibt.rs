use std::sync::Mutex;
use std::time::{Duration, Instant};

use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde::Deserialize;

use crate::bencode;
use crate::error::SourceError;
use crate::http;
use crate::rank::{episode_covers_any, rank_for_episodes};
use crate::rss::{parse_feed, Release};
use crate::title;
use crate::SourceQuery;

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

#[derive(Debug, Clone)]
pub struct SearchOutcome {
    pub releases: Vec<Release>,
    pub note: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct AnimeGroupsResponse {
    ok: bool,
    data: Option<AnimeGroupsData>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct AnimeGroupsData {
    title: CatalogTitle,
    groups: Vec<AnimeGroup>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct CatalogTitle {
    primary: String,
    chinese: String,
    chinese_traditional: String,
    romaji: String,
    english: String,
    japanese: String,
}

impl CatalogTitle {
    fn display(&self) -> String {
        [
            &self.primary,
            &self.chinese,
            &self.chinese_traditional,
            &self.romaji,
            &self.english,
            &self.japanese,
        ]
        .into_iter()
        .map(|value| value.trim())
        .find(|value| !value.is_empty())
        .unwrap_or_default()
        .to_owned()
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct AnimeGroup {
    slug: String,
    name: String,
    items: Vec<AnimeGroupRelease>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct AnimeGroupRelease {
    release_id: String,
    title: String,
    size: Option<u64>,
    magnet: Option<String>,
    episode_key: Option<String>,
    resolution: Option<String>,
    format: Option<String>,
    language: Vec<String>,
    subtitle: Option<String>,
    custom_tags: Vec<String>,
    published_at: Option<u64>,
}

pub trait Provider: Send + Sync {
    fn search(&self, query: &SourceQuery) -> Result<SearchOutcome, SourceError>;
    fn search_with_deadline(
        &self,
        query: &SourceQuery,
        _deadline: Instant,
    ) -> Result<SearchOutcome, SourceError> {
        self.search(query)
    }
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

    fn fetch_anime(&self, bgm_id: i32, deadline: Instant) -> Result<Vec<Release>, SourceError> {
        // 公开 API 直接以 Bangumi subject id 查询，内部 animeId 由服务端映射。
        // 一次取回各字幕组的最近资源后在本地按集筛选，避免按集重复请求。
        let base = self.config.base.trim_end_matches('/');
        let request = self
            .agent
            .get(&format!("{base}/api/anime/groups"))
            .query("bgmId", bgm_id.to_string());
        let request = http::with_deadline(request, self.config.timeout, deadline)?;
        let body = http::get_text(request)?;
        parse_groups(&body, base, bgm_id)
    }

    fn fetch_magnets(
        &self,
        title: &str,
        episode: Option<u32>,
        deadline: Instant,
    ) -> Result<Vec<Release>, SourceError> {
        // 全站磁力 RSS 的 limit 默认就是 100，显式传 limit=100 可能被 308。
        let base = self.config.base.trim_end_matches('/');
        let mut request = self
            .agent
            .get(&format!("{base}/rss/magnets.xml"))
            .query("q", title);
        if let Some(episode) = episode {
            request = request.query("episode", episode.to_string());
        }
        let request = http::with_deadline(request, self.config.timeout, deadline)?;
        let body = http::get_text(request)?;
        parse_feed(&body)
    }

    fn fetch_bytes(&self, url: &str) -> Result<Vec<u8>, SourceError> {
        http::get_bytes(self.agent.get(url))
    }

    fn search_inner(
        &self,
        query: &SourceQuery,
        deadline: Instant,
    ) -> Result<SearchOutcome, SourceError> {
        let episodes = query.episodes();
        if query.bgm_id > 0 {
            let all = match self.fetch_anime(query.bgm_id, deadline) {
                Ok(all) => Some(all),
                // AniBT 未收录、隐藏或标记 NSFW 的番剧返回 404；继续按标题兜底。
                Err(SourceError::Http { status: 404 }) => None,
                Err(error) => return Err(error),
            };
            if let Some(all) = all {
                if !episodes.is_empty() {
                    let exact: Vec<Release> = all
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
                    let covering = filter_episodes(&all, &episodes);
                    if !covering.is_empty() {
                        return Ok(finish(
                            covering,
                            &episodes,
                            query,
                            Some("没有单集发布，显示包含本集的合集".to_owned()),
                        ));
                    }
                } else if !all.is_empty() {
                    return Ok(finish(all, &[], query, None));
                }
            }
        }

        let season = crate::title::query_season(query.titles.iter().map(String::as_str));
        let mut releases = Vec::new();
        let mut first_error = None;
        let mut any_success = false;
        let mut timed_out = false;
        for title in query.titles.iter().filter(|title| !title.trim().is_empty()) {
            if deadline.saturating_duration_since(Instant::now()).is_zero() {
                timed_out = true;
                break;
            }
            let mut found = Vec::new();
            let mut title_success = false;
            let mut title_timed_out = false;
            let mut title_error = None;

            if episodes.is_empty() {
                match self.fetch_magnets(title, None, deadline) {
                    Ok(items) => {
                        title_success = true;
                        found = items;
                    }
                    Err(error) => title_error = Some(error),
                }
            } else {
                for episode in &episodes {
                    match self.fetch_magnets(title, Some(*episode), deadline) {
                        Ok(items) => {
                            title_success = true;
                            found.extend(items);
                        }
                        Err(error) => {
                            title_timed_out = matches!(error, SourceError::Timeout);
                            title_error = Some(error);
                            break;
                        }
                    }
                }
                if found.is_empty() && !title_timed_out {
                    match self.fetch_magnets(title, None, deadline) {
                        Ok(items) => {
                            title_success = true;
                            found = filter_episodes(&items, &episodes);
                        }
                        Err(error) => {
                            title_timed_out = matches!(error, SourceError::Timeout);
                            if title_error.is_none() {
                                title_error = Some(error);
                            }
                        }
                    }
                }
            }

            any_success |= title_success;
            releases.extend(found);
            timed_out |= title_timed_out;
            if let Some(error) = title_error {
                let fatal = matches!(
                    &error,
                    SourceError::Timeout | SourceError::RateLimited { .. }
                );
                if first_error.is_none() {
                    first_error = Some(error);
                }
                if fatal {
                    break;
                }
            }
            if timed_out {
                break;
            }
        }

        dedupe(&mut releases);
        let mut releases = retain_matches(releases, query);
        releases = retain_season(releases, season, query.bgm_id);

        if episodes.is_empty() {
            if !releases.is_empty() {
                return Ok(finish(
                    releases,
                    &[],
                    query,
                    search_note(&["按番剧标题搜索"], timed_out),
                ));
            }
        } else {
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
                return Ok(finish(
                    exact,
                    &episodes,
                    query,
                    search_note(&["按番剧标题搜索"], timed_out),
                ));
            }
            let covering = filter_episodes(&releases, &episodes);
            if !covering.is_empty() {
                return Ok(finish(
                    covering,
                    &episodes,
                    query,
                    search_note(
                        &["按番剧标题搜索", "没有单集发布，显示包含本集的合集"],
                        timed_out,
                    ),
                ));
            }
        }

        if any_success || timed_out {
            let note = if timed_out {
                "资源搜索超时，显示部分结果"
            } else {
                "没有找到本集资源"
            };
            return Ok(SearchOutcome {
                releases: Vec::new(),
                note: Some(note.to_owned()),
            });
        }

        Err(first_error.unwrap_or(SourceError::Timeout))
    }
}

impl Provider for AniBt {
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
        let magnet = release.magnet_url.trim();
        if magnet.starts_with("magnet:") {
            return Ok(magnet.to_owned());
        }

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

fn parse_groups(body: &str, base: &str, bgm_id: i32) -> Result<Vec<Release>, SourceError> {
    let response: AnimeGroupsResponse = serde_json::from_str(body)
        .map_err(|error| SourceError::Parse(format!("AniBT 字幕组数据无法解析：{error}")))?;
    if !response.ok {
        return Err(SourceError::Parse(
            "AniBT 字幕组接口返回 ok=false".to_owned(),
        ));
    }
    let data = response
        .data
        .ok_or_else(|| SourceError::Parse("AniBT 字幕组数据缺少 data".to_owned()))?;
    let anime_title = data.title.display();
    let mut releases = Vec::new();

    for group in data.groups {
        let group_name = if group.name.trim().is_empty() {
            group.slug.clone()
        } else {
            group.name.clone()
        };
        for item in group.items {
            if let Some(release) =
                release_from_group(base, bgm_id, &anime_title, &group_name, &group.slug, item)
            {
                releases.push(release);
            }
        }
    }

    dedupe(&mut releases);
    Ok(releases)
}

fn release_from_group(
    base: &str,
    bgm_id: i32,
    anime_title: &str,
    group: &str,
    group_slug: &str,
    item: AnimeGroupRelease,
) -> Option<Release> {
    let title = item.title.trim().to_owned();
    if title.is_empty() {
        return None;
    }

    let release_id = item.release_id.trim().to_owned();
    let magnet = item.magnet.unwrap_or_default().trim().to_owned();
    if magnet.is_empty() && release_id.is_empty() {
        return None;
    }

    let (fallback_episode, fallback_key) = title::parse_episode(&title);
    let key = item
        .episode_key
        .as_deref()
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_owned)
        .unwrap_or(fallback_key);
    let episode = episode_from_key(&key).or(fallback_episode);
    let infohash = crate::site::infohash_from_magnet(&magnet).unwrap_or_default();
    let (torrent_url, page_url) = if release_id.is_empty() {
        (String::new(), String::new())
    } else {
        (
            format!("{base}/api/torrent/{release_id}.torrent"),
            format!("{base}/release/{release_id}"),
        )
    };

    Some(Release {
        release_id,
        title,
        infohash,
        source: "AniBT".to_owned(),
        magnet_url: magnet,
        torrent_url,
        page_url,
        bgm_id: Some(bgm_id),
        anime_title: anime_title.to_owned(),
        episode,
        episode_key: key,
        source_episode: None,
        group: group.to_owned(),
        group_slug: group_slug.to_owned(),
        resolution: item.resolution.unwrap_or_default(),
        languages: item.language,
        subtitle: item.subtitle.unwrap_or_default(),
        format: item.format.unwrap_or_default(),
        file_size: item.size.unwrap_or(0),
        published_at: item.published_at.map(format_date).unwrap_or_default(),
        tags: item.custom_tags,
        score: 0,
    })
}

fn episode_from_key(key: &str) -> Option<u32> {
    let first = key.split('+').next().unwrap_or("").trim();
    if let Some((start, _)) = first.split_once('-') {
        return start.trim().parse().ok().filter(|episode| *episode > 0);
    }
    first.parse().ok().filter(|episode| *episode > 0)
}

fn format_date(millis: u64) -> String {
    let days = (millis / 86_400_000) as i64;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// 把 Unix 纪元起的天数换算成公历年月日，避免为排序日期引入日期库。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        if month <= 2 { year + 1 } else { year },
        month as u32,
        day as u32,
    )
}

fn filter_episodes(releases: &[Release], episodes: &[u32]) -> Vec<Release> {
    releases
        .iter()
        .filter(|release| episode_covers_any(&release.episode_key, episodes))
        .cloned()
        .collect()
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

fn retain_matches(releases: Vec<Release>, query: &SourceQuery) -> Vec<Release> {
    releases
        .into_iter()
        .filter(|release| match (query.bgm_id, release.bgm_id) {
            (id, Some(release_id)) if id > 0 => release_id == id,
            _ => crate::title::matches_titles(
                &release.title,
                query.titles.iter().map(String::as_str),
            ),
        })
        .collect()
}

fn retain_season(releases: Vec<Release>, season: Option<u32>, bgm_id: i32) -> Vec<Release> {
    let Some(season) = season else {
        return releases;
    };
    releases
        .into_iter()
        .filter(|release| {
            (bgm_id > 0 && release.bgm_id == Some(bgm_id))
                || crate::title::season_matches(&release.title, season)
        })
        .collect()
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

fn search_note(parts: &[&str], timed_out: bool) -> Option<String> {
    let mut note = parts
        .iter()
        .filter(|part| !part.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("；");
    if timed_out {
        if !note.is_empty() {
            note.push('；');
        }
        note.push_str("资源搜索超时，显示部分结果");
    }
    (!note.is_empty()).then_some(note)
}
