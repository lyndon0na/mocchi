//! Animeko 数据源订阅（schemaVersion ≤ 2）的解析与源归一化。
//!
//! 说明：真实的订阅 JSON 是第三方数据，测试 fixture 必须自己构造，不要复制社区订阅内容。

use std::collections::HashSet;
use std::time::{Duration, Instant};

use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde::{Deserialize, Serialize};

use crate::feed::{self, RawItem};
use crate::http;
use crate::rank::{rank_for_episodes, release_covers_any};
use crate::rss::Release;
use crate::title;
use crate::{Provider, SearchOutcome, SourceError, SourceQuery};

pub const CURRENT_SCHEMA_VERSION: u32 = 2;

const SUBSCRIPTION_TIMEOUT: Duration = Duration::from_secs(15);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_SUBSCRIPTION_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AnimekoSubscription {
    pub schema_version: u32,
    pub name: Option<String>,
    pub description: Option<String>,
    pub website_url: Option<String>,
    pub icon_url: Option<String>,
    pub media_sources: Vec<AnimekoSource>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AnimekoSource {
    pub id: String,
    pub factory_id: String,
    pub version: i64,
    pub arguments: serde_json::Value,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceFactory {
    Rss,
    JsonApi,
    WebSelector,
    Unsupported,
}

impl AnimekoSource {
    pub fn factory(&self) -> SourceFactory {
        match self.factory_id.as_str() {
            "rss" => SourceFactory::Rss,
            "json-api" => SourceFactory::JsonApi,
            "web-selector" => SourceFactory::WebSelector,
            _ => SourceFactory::Unsupported,
        }
    }

    pub fn name(&self) -> &str {
        self.arguments
            .get("name")
            .and_then(serde_json::Value::as_str)
            .filter(|name| !name.trim().is_empty())
            .unwrap_or(&self.id)
    }

    pub fn description(&self) -> &str {
        self.arguments
            .get("description")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
    }

    pub fn icon_url(&self) -> &str {
        self.arguments
            .get("iconUrl")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
    }

    pub fn tier(&self) -> i64 {
        self.arguments
            .get("tier")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(4)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSubscription {
    #[serde(default = "default_schema_version")]
    schema_version: u32,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    website_url: Option<String>,
    #[serde(default)]
    icon_url: Option<String>,
    #[serde(default)]
    media_sources: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    exported_media_source_data_list: Option<RawLegacyMediaSourceList>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLegacyMediaSourceList {
    #[serde(default)]
    media_sources: Option<Vec<serde_json::Value>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawMediaSource {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    factory_id: String,
    #[serde(default)]
    version: Option<i64>,
    #[serde(default)]
    arguments: serde_json::Value,
    #[serde(default)]
    tags: Option<Vec<String>>,
}

fn default_schema_version() -> u32 {
    1
}

/// 解析订阅文件：拒绝比本客户端更新的 `schemaVersion`，兼容旧格式
/// `exportedMediaSourceDataList.mediaSources`。
pub fn parse_subscription(text: &str) -> Result<AnimekoSubscription, SourceError> {
    let value: serde_json::Value = serde_json::from_str(text)
        .map_err(|error| SourceError::Parse(format!("订阅 JSON 无效：{error}")))?;
    let schema_version = value
        .get("schemaVersion")
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(i64::from(default_schema_version()));
    if schema_version > i64::from(CURRENT_SCHEMA_VERSION) {
        return Err(SourceError::Parse(format!(
            "订阅需要更新版本的 Mocchi（schemaVersion {}）",
            schema_version
        )));
    }

    let raw: RawSubscription = serde_json::from_value(value)
        .map_err(|error| SourceError::Parse(format!("订阅 JSON 无效：{error}")))?;

    let RawSubscription {
        schema_version,
        name,
        description,
        website_url,
        icon_url,
        media_sources,
        exported_media_source_data_list,
    } = raw;

    let entries = match media_sources.filter(|sources| !sources.is_empty()) {
        Some(sources) => sources,
        None => exported_media_source_data_list
            .and_then(|legacy| legacy.media_sources)
            .ok_or_else(|| SourceError::Parse("订阅缺少 mediaSources".to_owned()))?,
    };

    let mut sources = Vec::new();
    let mut seen = HashSet::new();
    for value in entries {
        let Some(source) = parse_media_source(value) else {
            continue;
        };
        if !seen.insert(source.id.clone()) {
            continue;
        }
        sources.push(source);
    }

    Ok(AnimekoSubscription {
        schema_version,
        name,
        description,
        website_url,
        icon_url,
        media_sources: sources,
    })
}

fn parse_media_source(value: serde_json::Value) -> Option<AnimekoSource> {
    let raw: RawMediaSource = serde_json::from_value(value).ok()?;
    let factory_id = raw.factory_id.trim().to_owned();
    if factory_id.is_empty() || !raw.arguments.is_object() {
        return None;
    }
    let explicit_id = raw
        .id
        .map(|id| id.trim().to_owned())
        .filter(|id| !id.is_empty());
    let id = match explicit_id {
        Some(id) => id,
        None => {
            let name = raw
                .arguments
                .get("name")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())?;
            auto_source_id(&factory_id, name, &raw.arguments)
        }
    };
    Some(AnimekoSource {
        id,
        factory_id,
        version: raw.version.unwrap_or(0),
        arguments: raw.arguments,
        tags: raw.tags.unwrap_or_default(),
    })
}

fn auto_source_id(factory_id: &str, name: &str, arguments: &serde_json::Value) -> String {
    let fingerprint = serde_json::to_string(arguments).unwrap_or_default();
    let mut hash = 0xcbf29ce484222325u64;
    for byte in factory_id
        .bytes()
        .chain(std::iter::once(0))
        .chain(fingerprint.bytes())
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{name}-{hash:016x}")
}

/// 拉取并解析订阅（超时 15 秒）。
pub fn fetch_subscription(url: &str) -> Result<AnimekoSubscription, SourceError> {
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(SourceError::Parse(
            "订阅链接必须以 http:// 或 https:// 开头".to_owned(),
        ));
    }

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(SUBSCRIPTION_TIMEOUT))
        .build()
        .into();
    let mut response = agent
        .get(url)
        .call()
        .map_err(|error| SourceError::Network(error.to_string()))?;

    let status = response.status().as_u16();
    if status == 429 {
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok());
        return Err(SourceError::RateLimited { retry_after });
    }
    if !(200..300).contains(&status) {
        return Err(SourceError::Http { status });
    }
    if let Some(length) = response
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
    {
        if length > MAX_SUBSCRIPTION_BYTES {
            return Err(SourceError::Parse("订阅文件过大".to_owned()));
        }
    }
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_SUBSCRIPTION_BYTES)
        .read_to_string()
        .map_err(|error| match error {
            ureq::Error::BodyExceedsLimit(_) => SourceError::Parse("订阅文件过大".to_owned()),
            other => SourceError::Network(other.to_string()),
        })?;
    parse_subscription(&body)
}

/// 为订阅源构建搜索 provider；`source_ref` 是本地稳定 key
/// （`sub:<subscription-id>:<source-id>`），会写进流媒体候选的 `source_ref`。
pub fn build_provider(
    source_ref: &str,
    source: &AnimekoSource,
) -> Result<Box<dyn Provider>, SourceError> {
    match source.factory() {
        SourceFactory::Rss => {
            build_rss_provider(source).map(|provider| Box::new(provider) as Box<dyn Provider>)
        }
        SourceFactory::JsonApi => crate::jsonapi::build_provider(source_ref, source),
        SourceFactory::WebSelector => crate::webselector::build_provider(source_ref, source),
        SourceFactory::Unsupported => Err(SourceError::Parse(format!(
            "不支持的订阅源类型：{}",
            source.factory_id
        ))),
    }
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RssArguments {
    search_config: Option<RssSearchConfig>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RssSearchConfig {
    search_url: String,
    filter_by_episode_sort: bool,
    filter_by_subject_name: bool,
}

impl Default for RssSearchConfig {
    fn default() -> Self {
        Self {
            search_url: String::new(),
            filter_by_episode_sort: true,
            filter_by_subject_name: true,
        }
    }
}

fn build_rss_provider(source: &AnimekoSource) -> Result<RssSubscriptionProvider, SourceError> {
    if source.version > 1 {
        return Err(SourceError::Parse(
            "订阅源版本过高，需要更新 Mocchi".to_owned(),
        ));
    }
    let arguments: RssArguments = serde_json::from_value(source.arguments.clone())
        .map_err(|error| SourceError::Parse(format!("RSS 订阅源参数无效：{error}")))?;
    let config = arguments.search_config.unwrap_or_default();
    let search_url = config.search_url.trim().to_owned();
    if search_url.is_empty() {
        return Err(SourceError::Parse(
            "RSS 订阅源缺少 searchConfig.searchUrl".to_owned(),
        ));
    }
    let name = source.name().trim();
    let name = if name.is_empty() {
        source.id.clone()
    } else {
        name.to_owned()
    };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(REQUEST_TIMEOUT))
        .build()
        .into();
    Ok(RssSubscriptionProvider {
        name,
        search_url,
        filter_by_episode_sort: config.filter_by_episode_sort,
        filter_by_subject_name: config.filter_by_subject_name,
        agent,
    })
}

pub struct RssSubscriptionProvider {
    name: String,
    search_url: String,
    filter_by_episode_sort: bool,
    filter_by_subject_name: bool,
    agent: ureq::Agent,
}

impl Provider for RssSubscriptionProvider {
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

impl RssSubscriptionProvider {
    fn fetch(&self, title: &str, deadline: Instant) -> Result<Vec<Release>, SourceError> {
        let url = build_search_url(&self.search_url, title, 0);
        let request = self.agent.get(&url);
        let request = http::with_deadline(request, REQUEST_TIMEOUT, deadline)?;
        let body = http::get_text(request)?;
        Ok(feed::parse_items(&body)?
            .into_iter()
            .filter_map(|item| release_from_item(&self.name, item))
            .collect())
    }

    fn search_inner(
        &self,
        query: &SourceQuery,
        deadline: Instant,
    ) -> Result<SearchOutcome, SourceError> {
        let mut titles: Vec<&str> = Vec::new();
        for title in &query.titles {
            let title = title.trim();
            if !title.is_empty() && !titles.contains(&title) {
                titles.push(title);
            }
        }
        if titles.is_empty() {
            return Ok(empty_outcome("没有找到本集资源"));
        }

        let season = title::query_season(titles.iter().copied());
        let episodes = query.episodes();
        let mut first_error = None;
        let mut any_success = false;
        let mut timed_out = false;
        let mut releases = Vec::new();

        for title in titles.iter().copied() {
            if Instant::now() >= deadline {
                timed_out = true;
                if first_error.is_none() {
                    first_error = Some(SourceError::Timeout);
                }
                break;
            }
            match self.fetch(title, deadline) {
                Ok(found) => {
                    any_success = true;
                    for release in found {
                        if self.accepts(&release, &titles, season, &episodes) {
                            releases.push(release);
                        }
                    }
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
                }
            }
        }

        if !any_success {
            return Err(
                first_error.unwrap_or_else(|| SourceError::Network("资源搜索失败".to_owned()))
            );
        }

        dedupe_releases(&mut releases);
        for release in &mut releases {
            release.source_episode = query.source_episode(release);
        }
        rank_for_episodes(&mut releases, &episodes);

        let note = if timed_out {
            Some("资源搜索超时，显示部分结果".to_owned())
        } else if releases.is_empty() {
            Some("没有找到本集资源".to_owned())
        } else {
            None
        };
        Ok(SearchOutcome { releases, note })
    }

    fn accepts(
        &self,
        release: &Release,
        titles: &[&str],
        season: Option<u32>,
        episodes: &[u32],
    ) -> bool {
        if self.filter_by_subject_name
            && !title::matches_titles(&release.title, titles.iter().copied())
        {
            return false;
        }
        if season.is_some_and(|season| !title::season_matches(&release.title, season)) {
            return false;
        }
        if self.filter_by_episode_sort
            && !episodes.is_empty()
            && !release_covers_any(release, episodes)
        {
            return false;
        }
        true
    }
}

fn empty_outcome(note: &str) -> SearchOutcome {
    SearchOutcome {
        releases: Vec::new(),
        note: Some(note.to_owned()),
    }
}

fn dedupe_releases(releases: &mut Vec<Release>) {
    let mut seen = HashSet::new();
    releases.retain(|release| {
        let key = if release.infohash.is_empty() {
            release.release_id.clone()
        } else {
            release.infohash.clone()
        };
        key.is_empty() || seen.insert(key)
    });
}

fn build_search_url(template: &str, keyword: &str, page: u32) -> String {
    let encoded = utf8_percent_encode(keyword, NON_ALPHANUMERIC).to_string();
    let url = template
        .replace("{keyword}", &encoded)
        .replace("{page}", &page.to_string());
    encode_query(&url)
}

/// 订阅模板的查询串里可能内嵌 JSON（未转义的引号、方括号、中文），直接交给
/// HTTP 客户端会报 invalid uri character。只编码查询串里不属于合法 query
/// 的字节，保留分隔符与已有的百分号转义。
fn encode_query(url: &str) -> String {
    let Some((head, rest)) = url.split_once('?') else {
        return url.to_owned();
    };
    let (query, fragment) = match rest.split_once('#') {
        Some((query, fragment)) => (query, Some(fragment)),
        None => (rest, None),
    };
    let mut out = String::with_capacity(url.len() + 16);
    out.push_str(head);
    out.push('?');
    for byte in query.bytes() {
        let keep = byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'.'
                    | b'_'
                    | b'~'
                    | b'!'
                    | b'$'
                    | b'&'
                    | b'\''
                    | b'('
                    | b')'
                    | b'*'
                    | b'+'
                    | b','
                    | b';'
                    | b'='
                    | b':'
                    | b'@'
                    | b'/'
                    | b'?'
                    | b'%'
            );
        if keep {
            out.push(byte as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    if let Some(fragment) = fragment {
        out.push('#');
        out.push_str(fragment);
    }
    out
}

fn release_from_item(source_name: &str, item: RawItem) -> Option<Release> {
    let title = item.title.trim();
    if title.is_empty() {
        return None;
    }

    let magnet_link = [
        item.enclosure_url.as_str(),
        item.torrent_link.as_str(),
        item.link.as_str(),
    ]
    .into_iter()
    .map(str::trim)
    .find(|value| value.starts_with("magnet:"));
    let magnet_url = magnet_link
        .map(crate::site::normalize_magnet)
        .unwrap_or_default();

    let torrent_url = http_url(&item.enclosure_url)
        .or_else(|| http_url(&item.torrent_link))
        .or_else(|| {
            http_url(&item.link).filter(|url| url.to_ascii_lowercase().contains(".torrent"))
        })
        .unwrap_or_default();

    let infohash = normalize_hash(&item.info_hash)
        .or_else(|| magnet_link.and_then(crate::site::infohash_from_magnet))
        .or_else(|| infohash_from_url(&item.enclosure_url))
        .or_else(|| infohash_from_url(&item.torrent_link))
        .or_else(|| infohash_from_url(&item.link))
        .unwrap_or_default();

    if infohash.is_empty() && magnet_url.is_empty() && torrent_url.is_empty() {
        return None;
    }

    let (episode, episode_key) = title::parse_episode(title);
    let full_collection = episode_key.is_empty() && title::is_full_collection(title);
    let mut file_size = item.enclosure_length;
    if file_size < 1024 * 1024 {
        file_size = item.content_length;
    }
    if file_size == 0 {
        file_size = title::parse_size(&item.size_text);
    }
    let published_at = if item.pub_date.is_empty() {
        item.torrent_pub_date.clone()
    } else {
        item.pub_date.clone()
    };
    let release_id = if !item.guid.is_empty() && item.guid != item.title {
        item.guid.clone()
    } else if !item.link.is_empty() {
        item.link.clone()
    } else if !torrent_url.is_empty() {
        torrent_url.clone()
    } else {
        magnet_url.clone()
    };

    Some(Release {
        release_id,
        title: title.to_owned(),
        infohash,
        source: source_name.to_owned(),
        magnet_url,
        torrent_url,
        page_url: item.link.clone(),
        bgm_id: None,
        anime_title: String::new(),
        episode,
        episode_key,
        full_collection,
        source_episode: None,
        group: title::group(title),
        group_slug: String::new(),
        resolution: title::resolution(title),
        languages: title::languages(title),
        subtitle: title::subtitle(title),
        format: title::format(title),
        file_size,
        published_at,
        tags: title::tags(title),
        stream: None,
        score: 0,
    })
}

fn http_url(value: &str) -> Option<String> {
    let value = value.trim();
    (value.starts_with("http://") || value.starts_with("https://")).then(|| value.to_owned())
}

fn infohash_from_url(url: &str) -> Option<String> {
    let url = http_url(url)?;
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
    use std::time::{Duration, Instant};

    use httpmock::prelude::*;
    use serde_json::json;

    use super::*;
    use crate::SourceQuery;

    fn query(titles: &[&str], episode: Option<u32>) -> SourceQuery {
        SourceQuery {
            bgm_id: 400602,
            episode,
            alternate_episode: None,
            episode_offset: 0,
            titles: titles.iter().map(|title| (*title).to_owned()).collect(),
        }
    }

    fn rss_source(
        search_url: String,
        filter_by_episode_sort: bool,
        filter_by_subject_name: bool,
    ) -> AnimekoSource {
        AnimekoSource {
            id: "test-rss".to_owned(),
            factory_id: "rss".to_owned(),
            version: 1,
            arguments: json!({
                "name": "测试 RSS",
                "description": "合成测试源",
                "iconUrl": "https://example.com/icon.png",
                "tier": 3,
                "searchConfig": {
                    "searchUrl": search_url,
                    "filterByEpisodeSort": filter_by_episode_sort,
                    "filterBySubjectName": filter_by_subject_name,
                }
            }),
            tags: vec![],
        }
    }

    fn synthetic_feed() -> String {
        r#"<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0">
<channel>
<title>Synthetic RSS</title>
<item>
<title>[Group] 葬送的芙莉莲 - 03 [1080p][BDRip][简日内封]</title>
<link>https://example.com/episodes/03</link>
<guid isPermaLink="false">release-03</guid>
<pubDate>Sat, 12 Sep 2026 15:45:00 -0000</pubDate>
<infoHash>1111111111111111111111111111111111111111</infoHash>
<enclosure url="https://example.com/downloads/release-03.torrent" length="600000000" type="application/x-bittorrent" />
</item>
<item>
<title>[Group] 葬送的芙莉莲 - 04 [1080p][BDRip]</title>
<link>https://example.com/episodes/04</link>
<guid isPermaLink="false">release-04</guid>
<pubDate>Sat, 19 Sep 2026 15:45:00 -0000</pubDate>
<infoHash>2222222222222222222222222222222222222222</infoHash>
<enclosure url="https://example.com/downloads/release-04.torrent" length="600000000" type="application/x-bittorrent" />
</item>
<item>
<title>[Group] 无职转生 - 03 [1080p][BDRip]</title>
<link>https://example.com/episodes/other-03</link>
<guid isPermaLink="false">release-other</guid>
<pubDate>Sat, 12 Sep 2026 15:45:00 -0000</pubDate>
<infoHash>3333333333333333333333333333333333333333</infoHash>
<enclosure url="https://example.com/downloads/other-03.torrent" length="600000000" type="application/x-bittorrent" />
</item>
<item>
<title>[Group] 葬送的芙莉莲 [03][1080p][BDRip]</title>
<link>https://example.com/episodes/magnet-03</link>
<guid isPermaLink="false">release-magnet</guid>
<pubDate>Fri, 11 Sep 2026 15:45:00 -0000</pubDate>
<enclosure url="magnet:?xt=urn:btih:RZHII4NSE3RRD233HN3UO3XMPA2AKLN5&amp;dn=test&amp;tr=udp%3A%2F%2Ftracker.example%3A8000%2Fannounce" length="1" type="application/x-bittorrent" />
</item>
<item>
<title>[Group] 葬送的芙莉莲 [01-12][1080p][BDRip]</title>
<link>https://example.com/episodes/batch</link>
<guid isPermaLink="false">release-batch</guid>
<pubDate>Mon, 07 Sep 2026 15:45:00 -0000</pubDate>
<infoHash>4444444444444444444444444444444444444444</infoHash>
<torrent>
<link>https://example.com/downloads/release-batch.torrent</link>
<pubDate>Mon, 07 Sep 2026 15:45:00 -0000</pubDate>
<contentLength>700000000</contentLength>
</torrent>
<size>6.6 GiB</size>
</item>
</channel>
</rss>"#
        .to_owned()
    }

    #[test]
    fn parses_schema_v2_subscription_and_skips_invalid_sources() {
        let text = r#"{
            "schemaVersion": 2,
            "name": "合成订阅",
            "description": "仅用于测试",
            "websiteUrl": "https://example.com",
            "iconUrl": "https://example.com/icon.png",
            "mediaSources": [
                {
                    "id": "rss-one",
                    "factoryId": "rss",
                    "version": 1,
                    "arguments": {"name": "RSS 源", "searchConfig": {"searchUrl": "https://example.com/rss?q={keyword}"}},
                    "tags": ["bt", "test"]
                },
                {
                    "id": "unknown-one",
                    "factoryId": "mystery",
                    "version": 7,
                    "arguments": {"name": "未知源"}
                },
                {"id": "bad-args", "factoryId": "rss", "arguments": []},
                {"id": "   ", "factoryId": "rss", "arguments": {"name": "   "}},
                {"id": "rss-one", "factoryId": "rss", "version": 1, "arguments": {"name": "重复"}},
                42,
                {
                    "factoryId": "json-api",
                    "version": 1,
                    "arguments": {"name": "  按名称回退  "}
                }
            ],
            "exportedMediaSourceDataList": {
                "mediaSources": [
                    {"id": "legacy-one", "factoryId": "rss", "version": 1, "arguments": {"name": "旧格式"}}
                ]
            }
        }"#;

        let subscription = parse_subscription(text).expect("schema 2 订阅应解析成功");
        assert_eq!(subscription.schema_version, 2);
        assert_eq!(subscription.name.as_deref(), Some("合成订阅"));
        assert_eq!(subscription.description.as_deref(), Some("仅用于测试"));
        assert_eq!(
            subscription.website_url.as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            subscription.icon_url.as_deref(),
            Some("https://example.com/icon.png")
        );
        let ids: Vec<&str> = subscription
            .media_sources
            .iter()
            .map(|source| source.id.as_str())
            .collect();
        assert_eq!(ids[0], "rss-one");
        assert_eq!(ids[1], "unknown-one");
        assert!(ids[2].starts_with("按名称回退-"));
        assert_eq!(subscription.media_sources[0].factory(), SourceFactory::Rss);
        assert_eq!(subscription.media_sources[0].tags, vec!["bt", "test"]);
        assert_eq!(subscription.media_sources[0].name(), "RSS 源");
        assert_eq!(
            subscription.media_sources[1].factory(),
            SourceFactory::Unsupported
        );
        assert_eq!(subscription.media_sources[1].version, 7);
        assert_eq!(
            subscription.media_sources[2].factory(),
            SourceFactory::JsonApi
        );
        assert_eq!(subscription.media_sources[2].name().trim(), "按名称回退");
    }

    #[test]
    fn keeps_same_name_sources_without_ids_apart() {
        let text = r#"{
            "exportedMediaSourceDataList": {
                "mediaSources": [
                    {
                        "factoryId": "web-selector",
                        "version": 2,
                        "arguments": {
                            "name": "第一动漫",
                            "searchConfig": {"searchUrl": "https://a.example/search?wd={keyword}"}
                        }
                    },
                    {
                        "factoryId": "web-selector",
                        "version": 2,
                        "arguments": {
                            "name": "第一动漫",
                            "searchConfig": {"searchUrl": "https://b.example/search?wd={keyword}"}
                        }
                    }
                ]
            }
        }"#;
        let first = parse_subscription(text).expect("订阅应解析成功");
        let second = parse_subscription(text).expect("重复解析应稳定");
        assert_eq!(first.media_sources.len(), 2);
        assert_ne!(first.media_sources[0].id, first.media_sources[1].id);
        let first_ids: Vec<&str> = first
            .media_sources
            .iter()
            .map(|source| source.id.as_str())
            .collect();
        let second_ids: Vec<&str> = second
            .media_sources
            .iter()
            .map(|source| source.id.as_str())
            .collect();
        assert_eq!(first_ids, second_ids);
    }

    #[test]
    fn falls_back_to_legacy_media_sources() {
        let legacy = r#"{
            "name": "旧订阅",
            "exportedMediaSourceDataList": {
                "mediaSources": [
                    {"id": "legacy-rss", "factoryId": "rss", "version": 1, "arguments": {"name": "旧 RSS"}}
                ]
            }
        }"#;
        let subscription = parse_subscription(legacy).expect("旧格式订阅应解析成功");
        assert_eq!(subscription.schema_version, 1);
        assert_eq!(subscription.name.as_deref(), Some("旧订阅"));
        assert_eq!(subscription.media_sources.len(), 1);
        assert_eq!(subscription.media_sources[0].id, "legacy-rss");

        let empty_new = r#"{
            "schemaVersion": 2,
            "mediaSources": [],
            "exportedMediaSourceDataList": {
                "mediaSources": [
                    {"id": "legacy-rss", "factoryId": "rss", "version": 1, "arguments": {"name": "旧 RSS"}}
                ]
            }
        }"#;
        let subscription = parse_subscription(empty_new).expect("空 mediaSources 应回退旧格式");
        assert_eq!(subscription.schema_version, 2);
        assert_eq!(subscription.media_sources.len(), 1);
        assert_eq!(subscription.media_sources[0].id, "legacy-rss");
    }

    #[test]
    fn rejects_newer_schema_and_missing_media_sources() {
        let newer = parse_subscription(r#"{"schemaVersion": 3, "mediaSources": []}"#).unwrap_err();
        match newer {
            SourceError::Parse(message) => {
                assert!(message.contains("schemaVersion 3"), "{message}")
            }
            other => panic!("应返回 Parse 错误，实际为 {other:?}"),
        }

        let missing = parse_subscription(r#"{"schemaVersion": 2, "name": "空订阅"}"#).unwrap_err();
        match missing {
            SourceError::Parse(message) => assert!(message.contains("mediaSources"), "{message}"),
            other => panic!("应返回 Parse 错误，实际为 {other:?}"),
        }

        assert!(matches!(
            parse_subscription("not json").unwrap_err(),
            SourceError::Parse(_)
        ));
    }

    #[test]
    fn serialized_subscription_round_trips_through_parser() {
        let text = r#"{
            "schemaVersion": 2,
            "name": "回环",
            "mediaSources": [
                {
                    "id": "rss-one",
                    "factoryId": "rss",
                    "version": 1,
                    "arguments": {"name": "RSS 源", "searchConfig": {"searchUrl": "https://example.com/rss?q={keyword}"}}
                }
            ]
        }"#;
        let subscription = parse_subscription(text).expect("解析应成功");
        let serialized = serde_json::to_string(&subscription).expect("序列化应成功");
        let reparsed = parse_subscription(&serialized).expect("快照应能重新解析");
        assert_eq!(reparsed, subscription);
    }

    #[test]
    fn fetches_subscription_over_http() {
        let server = MockServer::start();
        let body = r#"{"schemaVersion":2,"name":"HTTP 订阅","mediaSources":[{"id":"rss-one","factoryId":"rss","version":1,"arguments":{"name":"RSS 源","searchConfig":{"searchUrl":"https://example.com/rss?q={keyword}"}}}]}"#;
        let mock = server.mock(|when, then| {
            when.method(GET).path("/subscription.json");
            then.status(200)
                .header("content-type", "application/json")
                .body(body);
        });

        let subscription = fetch_subscription(&format!("{}/subscription.json", server.base_url()))
            .expect("拉取订阅应成功");
        mock.assert();
        assert_eq!(subscription.name.as_deref(), Some("HTTP 订阅"));
        assert_eq!(subscription.media_sources.len(), 1);

        let not_found = server.mock(|when, then| {
            when.method(GET).path("/missing.json");
            then.status(404).body("not found");
        });
        let error = fetch_subscription(&format!("{}/missing.json", server.base_url())).unwrap_err();
        not_found.assert();
        assert_eq!(error, SourceError::Http { status: 404 });

        let limited = server.mock(|when, then| {
            when.method(GET).path("/limited.json");
            then.status(429).header("retry-after", "7").body("");
        });
        let error = fetch_subscription(&format!("{}/limited.json", server.base_url())).unwrap_err();
        limited.assert();
        assert_eq!(
            error,
            SourceError::RateLimited {
                retry_after: Some(7)
            }
        );

        let error = fetch_subscription("ftp://example.com/subscription.json").unwrap_err();
        assert!(matches!(error, SourceError::Parse(_)));
    }

    #[test]
    fn builds_rss_provider_and_rejects_bad_source_config() {
        let source = rss_source("https://example.com/rss?q={keyword}".to_owned(), true, true);
        assert!(build_provider("sub:test:rss", &source).is_ok());

        let minimal = AnimekoSource {
            id: "minimal".to_owned(),
            factory_id: "rss".to_owned(),
            version: 1,
            arguments: json!({
                "name": "极简",
                "searchConfig": {"searchUrl": "https://example.com/rss?q={keyword}"}
            }),
            tags: vec![],
        };
        assert!(build_provider("sub:test:minimal", &minimal).is_ok());

        let mut too_new = source.clone();
        too_new.version = 2;
        let error = build_provider("sub:test:rss", &too_new)
            .err()
            .expect("版本过高应失败");
        match error {
            SourceError::Parse(message) => assert!(message.contains("版本过高"), "{message}"),
            other => panic!("应返回 Parse 错误，实际为 {other:?}"),
        }

        let blank = rss_source("   ".to_owned(), true, true);
        let error = build_provider("sub:test:rss", &blank)
            .err()
            .expect("空地址应失败");
        match error {
            SourceError::Parse(message) => {
                assert!(message.contains("searchConfig.searchUrl"), "{message}")
            }
            other => panic!("应返回 Parse 错误，实际为 {other:?}"),
        }

        let invalid_arguments = AnimekoSource {
            id: "bad-args".to_owned(),
            factory_id: "rss".to_owned(),
            version: 1,
            arguments: json!([1, 2, 3]),
            tags: vec![],
        };
        let error = build_provider("sub:test:bad-args", &invalid_arguments)
            .err()
            .expect("非法参数应失败");
        assert!(matches!(error, SourceError::Parse(_)));

        let unsupported = AnimekoSource {
            id: "mystery".to_owned(),
            factory_id: "mystery".to_owned(),
            version: 1,
            arguments: json!({"name": "未知"}),
            tags: vec![],
        };
        let error = build_provider("sub:test:mystery", &unsupported)
            .err()
            .expect("未知类型应失败");
        match error {
            SourceError::Parse(message) => assert!(message.contains("mystery"), "{message}"),
            other => panic!("应返回 Parse 错误，实际为 {other:?}"),
        }
    }

    #[test]
    fn encodes_search_url_keyword_and_page() {
        assert_eq!(
            build_search_url(
                "https://example.com/rss?q={keyword}&page={page}",
                "葬送的芙莉莲",
                0
            ),
            "https://example.com/rss?q=%E8%91%AC%E9%80%81%E7%9A%84%E8%8A%99%E8%8E%89%E8%8E%B2&page=0"
        );
        assert_eq!(
            build_search_url(
                "https://example.com/feed.xml?q={keyword}",
                "Sousou no Frieren",
                2
            ),
            "https://example.com/feed.xml?q=Sousou%20no%20Frieren"
        );
    }

    #[test]
    fn encodes_unsafe_characters_in_json_query_templates() {
        assert_eq!(
            build_search_url(
                r#"https://example.com/feed.xml?filter=[{"kind":"video","search":["{keyword}"]}]"#,
                "芙莉莲",
                1
            ),
            "https://example.com/feed.xml?filter=%5B%7B%22kind%22:%22video%22,%22search%22:%5B%22%E8%8A%99%E8%8E%89%E8%8E%B2%22%5D%7D%5D"
        );
    }

    #[test]
    fn rss_search_maps_items_and_filters_title_episode_and_batch() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET)
                .path("/feed.xml")
                .query_param("q", "葬送的芙莉莲");
            then.status(200).body(synthetic_feed());
        });
        let source = rss_source(
            format!("{}/feed.xml?q={{keyword}}", server.base_url()),
            true,
            true,
        );
        let provider = build_provider("sub:test:rss", &source).expect("应构建 RSS provider");
        let outcome = provider
            .search(&query(&["葬送的芙莉莲"], Some(3)))
            .expect("搜索应成功");
        mock.assert();

        assert_eq!(outcome.releases.len(), 3);
        assert!(outcome
            .releases
            .iter()
            .all(|release| release.source == "测试 RSS"));

        let ep03 = outcome
            .releases
            .iter()
            .find(|release| release.release_id == "release-03")
            .expect("应保留第 3 集");
        assert_eq!(ep03.infohash, "1111111111111111111111111111111111111111");
        assert_eq!(
            ep03.torrent_url,
            "https://example.com/downloads/release-03.torrent"
        );
        assert_eq!(ep03.page_url, "https://example.com/episodes/03");
        assert_eq!(ep03.episode, Some(3));
        assert_eq!(ep03.episode_key, "3");
        assert_eq!(ep03.file_size, 600_000_000);
        assert_eq!(ep03.resolution, "1080p");
        assert_eq!(ep03.group, "Group");
        assert_eq!(ep03.languages, vec!["CHS"]);
        assert_eq!(ep03.subtitle, "INTERNAL");
        assert_eq!(ep03.tags, vec!["BDRip"]);
        assert_eq!(ep03.source_episode, Some(3));
        let magnet_link = provider.magnet(ep03).expect("应能拼出磁力");
        assert!(
            magnet_link.starts_with("magnet:?xt=urn:btih:1111111111111111111111111111111111111111")
        );

        let magnet = outcome
            .releases
            .iter()
            .find(|release| release.release_id == "release-magnet")
            .expect("应保留磁力源");
        assert_eq!(magnet.infohash, "8e4e8471b226e311eb7b3b77476eec7834052dbd");
        assert!(magnet
            .magnet_url
            .contains("xt=urn:btih:8e4e8471b226e311eb7b3b77476eec7834052dbd"));
        assert!(magnet.magnet_url.contains("dn=test"));
        assert!(magnet.magnet_url.contains("tr="));

        let batch = outcome
            .releases
            .iter()
            .find(|release| release.release_id == "release-batch")
            .expect("应保留合集");
        assert_eq!(batch.episode_key, "1-12");
        assert_eq!(
            batch.torrent_url,
            "https://example.com/downloads/release-batch.torrent"
        );
        assert_eq!(batch.file_size, 700_000_000);
        assert_eq!(batch.source_episode, Some(3));

        assert!(outcome
            .releases
            .iter()
            .all(|release| release.release_id != "release-04"));
        assert!(outcome
            .releases
            .iter()
            .all(|release| release.release_id != "release-other"));
        assert!(outcome.note.is_none());
    }

    #[test]
    fn rss_respects_filter_switches() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET)
                .path("/feed.xml")
                .query_param("q", "葬送的芙莉莲");
            then.status(200).body(synthetic_feed());
        });

        let episode_filter_off = rss_source(
            format!("{}/feed.xml?q={{keyword}}", server.base_url()),
            false,
            true,
        );
        let provider =
            build_provider("sub:test:rss", &episode_filter_off).expect("应构建 RSS provider");
        let outcome = provider
            .search(&query(&["葬送的芙莉莲"], Some(3)))
            .expect("搜索应成功");
        assert_eq!(outcome.releases.len(), 4);
        let ep04 = outcome
            .releases
            .iter()
            .find(|release| release.release_id == "release-04")
            .expect("关闭集数过滤后应保留第 4 集");
        assert_eq!(ep04.source_episode, None);
        assert!(outcome
            .releases
            .iter()
            .all(|release| release.release_id != "release-other"));

        let subject_filter_off = rss_source(
            format!("{}/feed.xml?q={{keyword}}", server.base_url()),
            true,
            false,
        );
        let provider =
            build_provider("sub:test:rss", &subject_filter_off).expect("应构建 RSS provider");
        let outcome = provider
            .search(&query(&["葬送的芙莉莲"], Some(3)))
            .expect("搜索应成功");
        mock.assert_calls(2);
        assert_eq!(outcome.releases.len(), 4);
        assert!(outcome
            .releases
            .iter()
            .any(|release| release.release_id == "release-other"));
    }

    #[test]
    fn rss_reports_expired_deadline_as_timeout() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET).path("/feed.xml");
            then.status(200).body(synthetic_feed());
        });
        let source = rss_source(
            format!("{}/feed.xml?q={{keyword}}", server.base_url()),
            true,
            true,
        );
        let provider = build_provider("sub:test:rss", &source).expect("应构建 RSS provider");
        let error = provider
            .search_with_deadline(
                &query(&["葬送的芙莉莲"], Some(3)),
                Instant::now() - Duration::from_secs(1),
            )
            .expect_err("超时应失败");
        assert_eq!(error, SourceError::Timeout);
        mock.assert_calls(0);
    }

    #[test]
    fn rss_maps_rate_limit_with_retry_after() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET)
                .path("/feed.xml")
                .query_param("q", "葬送的芙莉莲");
            then.status(429).header("retry-after", "7").body("");
        });
        let source = rss_source(
            format!("{}/feed.xml?q={{keyword}}", server.base_url()),
            true,
            true,
        );
        let provider = build_provider("sub:test:rss", &source).expect("应构建 RSS provider");
        let error = provider
            .search(&query(&["葬送的芙莉莲"], Some(3)))
            .expect_err("限流应失败");
        mock.assert();
        assert_eq!(
            error,
            SourceError::RateLimited {
                retry_after: Some(7)
            }
        );
    }

    #[test]
    fn rss_empty_titles_return_empty_without_request() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET).path("/feed.xml");
            then.status(200).body(synthetic_feed());
        });
        let source = rss_source(
            format!("{}/feed.xml?q={{keyword}}", server.base_url()),
            true,
            true,
        );
        let provider = build_provider("sub:test:rss", &source).expect("应构建 RSS provider");
        let outcome = provider
            .search(&query(&["  "], Some(3)))
            .expect("空标题应返回空结果");
        mock.assert_calls(0);
        assert!(outcome.releases.is_empty());
        assert_eq!(outcome.note.as_deref(), Some("没有找到本集资源"));
    }
}
