//! Animeko `web-selector` factory 的 HTTP + CSS/JSONPath 子集。
//!
//! 本模块只实现静态页面解析：不运行 JavaScript、不处理验证码、不登录；播放页
//! 静态解析失败时由应用层按需启动的 `mocchi-sniff` 无头 WebView 嗅探兜底。
//! 支持三种条目格式（`a` / `indexed` / `json-path-indexed`）和两种线路格式
//! （`no-channel` / `index-grouped`），以及播放页中的直接视频地址和一层到两层嵌套页。

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use fancy_regex::Regex;
use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};
use scraper::{ElementRef, Html, Selector};
use serde::Deserialize;
use serde_json::{json, Value};
use url::Url;

use crate::jsonpath;
use crate::stream::{merge_headers, stream_release, PlaybackPageRequest};
use crate::subscription::AnimekoSource;
use crate::{
    Provider, Release, SearchOutcome, SourceError, SourceQuery, StreamRelease, StreamTarget,
};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const SEARCH_OVERALL_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_SUBJECTS_TO_TRY: usize = 3;
const MAX_NESTED_PAGES: usize = 3;
const MAX_NESTED_DEPTH: usize = 2;
const DEFAULT_BROWSER_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/58.0.3029.110 Safari/537.3";

const QUERY_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'!')
    .add(b'"')
    .add(b'#')
    .add(b'$')
    .add(b'%')
    .add(b'&')
    .add(b'\'')
    .add(b'(')
    .add(b')')
    .add(b'*')
    .add(b'+')
    .add(b',')
    .add(b'/')
    .add(b':')
    .add(b';')
    .add(b'<')
    .add(b'=')
    .add(b'>')
    .add(b'?')
    .add(b'@')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');

#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct WebSelectorArguments {
    name: String,
    description: String,
    icon_url: String,
    tier: i64,
    channel_tiers: HashMap<String, i64>,
    search_config: SelectorSearchConfig,
}

impl Default for WebSelectorArguments {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            icon_url: String::new(),
            tier: 4,
            channel_tiers: HashMap::new(),
            search_config: SelectorSearchConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SelectorSearchConfig {
    search_url: String,
    raw_base_url: String,
    request_interval: u64,
    #[allow(dead_code)]
    search_cache_ttl: u64,
    user_agent: String,
    subject_format_id: String,
    selector_subject_format_a: SubjectFormatAConfig,
    selector_subject_format_indexed: SubjectFormatIndexedConfig,
    selector_subject_format_json_path_indexed: SubjectFormatJsonPathIndexedConfig,
    channel_format_id: String,
    selector_channel_format_flattened: IndexGroupedConfig,
    selector_channel_format_no_channel: NoChannelConfig,
    default_resolution: String,
    default_subtitle_language: String,
    #[allow(dead_code)]
    select_media: SelectMediaConfig,
    match_video: MatchVideoConfig,
    auto_match: Option<AutoMatchConfig>,
    search_use_only_first_word: bool,
    search_remove_special: bool,
    search_use_subject_names_count: i32,
    filter_by_episode_sort: bool,
}

impl Default for SelectorSearchConfig {
    fn default() -> Self {
        Self {
            search_url: String::new(),
            raw_base_url: String::new(),
            request_interval: 3_000,
            search_cache_ttl: 7_200_000,
            user_agent: String::new(),
            subject_format_id: "a".to_owned(),
            selector_subject_format_a: SubjectFormatAConfig::default(),
            selector_subject_format_indexed: SubjectFormatIndexedConfig::default(),
            selector_subject_format_json_path_indexed: SubjectFormatJsonPathIndexedConfig::default(
            ),
            channel_format_id: "no-channel".to_owned(),
            selector_channel_format_flattened: IndexGroupedConfig::default(),
            selector_channel_format_no_channel: NoChannelConfig::default(),
            default_resolution: "1080P".to_owned(),
            default_subtitle_language: "CHS".to_owned(),
            select_media: SelectMediaConfig::default(),
            match_video: MatchVideoConfig::default(),
            auto_match: None,
            search_use_only_first_word: true,
            search_remove_special: true,
            search_use_subject_names_count: 1,
            filter_by_episode_sort: true,
        }
    }
}

impl SelectorSearchConfig {
    fn effective_auto_match(&self) -> AutoMatchConfig {
        if let Some(auto_match) = &self.auto_match {
            return auto_match.clone();
        }
        let prefer_shorter_name = match self.subject_format_id.trim() {
            "indexed" => self.selector_subject_format_indexed.prefer_shorter_name,
            "json-path-indexed" => {
                self.selector_subject_format_json_path_indexed
                    .prefer_shorter_name
            }
            _ => self.selector_subject_format_a.prefer_shorter_name,
        };
        AutoMatchConfig {
            enabled: true,
            search_use_only_first_word: self.search_use_only_first_word,
            search_remove_special: self.search_remove_special,
            search_use_subject_names_count: self.search_use_subject_names_count,
            prefer_shorter_name,
            filter_by_episode_sort: self.filter_by_episode_sort,
        }
    }

    fn final_base_url(&self) -> String {
        let raw = self.raw_base_url.trim();
        if raw.is_empty() {
            guess_base_url(&self.search_url)
        } else {
            raw.trim_end_matches('/').to_owned()
        }
    }

    fn search_user_agent(&self) -> String {
        let configured = self.user_agent.trim();
        if configured.is_empty() {
            DEFAULT_BROWSER_USER_AGENT.to_owned()
        } else {
            configured.to_owned()
        }
    }

    fn playback_user_agent(&self) -> String {
        let configured = self.user_agent.trim();
        if !configured.is_empty() {
            return configured.to_owned();
        }
        let legacy = self.match_video.add_headers_to_video.user_agent.trim();
        if legacy.is_empty() {
            DEFAULT_BROWSER_USER_AGENT.to_owned()
        } else {
            legacy.to_owned()
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SubjectFormatAConfig {
    select_lists: String,
    link_template: Option<String>,
    prefer_shorter_name: bool,
}

impl Default for SubjectFormatAConfig {
    fn default() -> Self {
        Self {
            select_lists: "div.video-info-header > a".to_owned(),
            link_template: None,
            prefer_shorter_name: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SubjectFormatIndexedConfig {
    select_names: String,
    select_links: String,
    link_template: Option<String>,
    prefer_shorter_name: bool,
}

impl Default for SubjectFormatIndexedConfig {
    fn default() -> Self {
        Self {
            select_names: ".search-box .thumb-content > .thumb-txt".to_owned(),
            select_links: ".search-box .thumb-menu > a".to_owned(),
            link_template: None,
            prefer_shorter_name: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SubjectFormatJsonPathIndexedConfig {
    select_names: String,
    select_links: String,
    link_template: Option<String>,
    prefer_shorter_name: bool,
}

impl Default for SubjectFormatJsonPathIndexedConfig {
    fn default() -> Self {
        Self {
            select_names: "$[*]['title', 'name']".to_owned(),
            select_links: "$[*]['url', 'link']".to_owned(),
            link_template: None,
            prefer_shorter_name: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct IndexGroupedConfig {
    select_channel_names: String,
    match_channel_name: String,
    select_episode_lists: String,
    select_episodes_from_list: String,
    select_episode_links_from_list: String,
    match_episode_sort_from_name: String,
}

impl Default for IndexGroupedConfig {
    fn default() -> Self {
        Self {
            select_channel_names: ".anthology-tab > .swiper-wrapper a".to_owned(),
            match_channel_name: "^(?<ch>.+?)(\\d+)?$".to_owned(),
            select_episode_lists: ".anthology-list-box".to_owned(),
            select_episodes_from_list: "a".to_owned(),
            select_episode_links_from_list: String::new(),
            match_episode_sort_from_name: "第\\s*(?<ep>.+)\\s*[话集]".to_owned(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct NoChannelConfig {
    select_episodes: String,
    select_episode_links: String,
    match_episode_sort_from_name: String,
}

impl Default for NoChannelConfig {
    fn default() -> Self {
        Self {
            select_episodes: "#glist-1 > div.module-blocklist.scroll-box.scroll-box-y > div > a"
                .to_owned(),
            select_episode_links: String::new(),
            match_episode_sort_from_name: "第\\s*(?<ep>.+)\\s*[话集]".to_owned(),
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SelectMediaConfig {
    distinguish_subject_name: bool,
    distinguish_channel_name: bool,
}

impl Default for SelectMediaConfig {
    fn default() -> Self {
        Self {
            distinguish_subject_name: true,
            distinguish_channel_name: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct MatchVideoConfig {
    enable_nested_url: bool,
    match_nested_url: String,
    match_video_url: String,
    cookies: String,
    add_headers_to_video: VideoHeadersConfig,
}

impl Default for MatchVideoConfig {
    fn default() -> Self {
        Self {
            enable_nested_url: true,
            match_nested_url: r"^.+(m3u8|vip|xigua\.php).+\?".to_owned(),
            // 该正则含负向前瞻，Rust regex 不保存时会在运行时按 `None` 处理。
            match_video_url: r"(^http(s)?:\/\/(?!.*http(s)?:\/\/).+((\.mp4)|(\.mkv)|(m3u8)).*(\?.+)?)|(akamaized)|(bilivideo.com)".to_owned(),
            cookies: "quality=1080".to_owned(),
            add_headers_to_video: VideoHeadersConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct VideoHeadersConfig {
    referer: String,
    user_agent: String,
}

impl Default for VideoHeadersConfig {
    fn default() -> Self {
        Self {
            referer: String::new(),
            user_agent: DEFAULT_BROWSER_USER_AGENT.to_owned(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct AutoMatchConfig {
    enabled: bool,
    search_use_only_first_word: bool,
    search_remove_special: bool,
    search_use_subject_names_count: i32,
    prefer_shorter_name: bool,
    filter_by_episode_sort: bool,
}

impl Default for AutoMatchConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            search_use_only_first_word: true,
            search_remove_special: true,
            search_use_subject_names_count: 1,
            prefer_shorter_name: true,
            filter_by_episode_sort: true,
        }
    }
}

pub fn build_provider(
    source_ref: &str,
    source: &AnimekoSource,
) -> Result<Box<dyn Provider>, SourceError> {
    if source.version > 2 {
        return Err(SourceError::Parse(
            "订阅源版本过高，需要更新 Mocchi".to_owned(),
        ));
    }
    let arguments = parse_arguments(&source.arguments)?;
    validate_search_config(&arguments.search_config)?;
    let WebSelectorArguments {
        channel_tiers,
        search_config,
        ..
    } = arguments;
    Ok(Box::new(WebSelectorProvider {
        source_ref: source_ref.to_owned(),
        source_name: source.name().to_owned(),
        icon_url: source.icon_url().to_owned(),
        config: search_config,
        channel_tiers,
        agent: make_agent(),
        last_request: Mutex::new(None),
    }))
}

/// 提取一次流媒体播放请求需要的播放页地址与请求头。
pub fn playback_page_request(
    arguments: &Value,
    stream: &StreamRelease,
) -> Result<PlaybackPageRequest, SourceError> {
    let arguments = parse_arguments(arguments)?;
    let config = arguments.search_config;
    let page_url = episode_url_from_token(stream)?;
    let mut headers = build_video_headers(&config);
    merge_headers(&mut headers, &stream.headers);
    Ok(PlaybackPageRequest { page_url, headers })
}

fn episode_url_from_token(stream: &StreamRelease) -> Result<String, SourceError> {
    stream
        .token
        .get("episode_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| SourceError::Parse("流媒体候选缺少 episode_url".to_owned()))
}

pub fn resolve_stream(
    arguments: &Value,
    stream: &StreamRelease,
) -> Result<StreamTarget, SourceError> {
    let arguments = parse_arguments(arguments)?;
    let config = arguments.search_config;
    let episode_url = episode_url_from_token(stream)?;
    let mut video_headers = build_video_headers(&config);
    merge_headers(&mut video_headers, &stream.headers);

    let agent = make_agent();
    let user_agent = config.playback_user_agent();
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    let body = fetch_text(&agent, &episode_url, &user_agent, deadline)?;
    let video_regex = compile_optional_regex(
        &config.match_video.match_video_url,
        "matchVideo.matchVideoUrl",
    )?;
    let direct_candidates = extract_direct_candidates(&body, &episode_url);
    if let Some(url) = find_video_url(&direct_candidates, video_regex.as_ref()) {
        return Ok(StreamTarget {
            url,
            headers: video_headers.clone(),
        });
    }

    if !config.match_video.enable_nested_url {
        return Err(video_not_found());
    }
    let nested_regex = compile_optional_regex(
        &config.match_video.match_nested_url,
        "matchVideo.matchNestedUrl",
    )?;

    let mut seen_fetched = HashSet::new();
    seen_fetched.insert(episode_url.clone());
    let mut queued = HashSet::new();
    let mut queue = VecDeque::new();
    for candidate in extract_iframe_candidates(&body, &episode_url, &seen_fetched, &mut queued) {
        queue.push_back((candidate, 1usize));
    }
    if let Some(nested_regex) = nested_regex.as_ref() {
        for candidate in extract_nested_candidates(
            &body,
            &episode_url,
            nested_regex,
            &seen_fetched,
            &mut queued,
        ) {
            queue.push_back((candidate, 1usize));
        }
    }

    let mut first_error = None;
    let mut fetched = 0usize;
    while let Some((url, depth)) = queue.pop_front() {
        if depth > MAX_NESTED_DEPTH {
            continue;
        }
        if fetched >= MAX_NESTED_PAGES {
            break;
        }
        if !seen_fetched.insert(url.clone()) {
            continue;
        }
        fetched += 1;
        let nested_body = match fetch_text(&agent, &url, &user_agent, deadline) {
            Ok(body) => body,
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }
                continue;
            }
        };
        let candidates = extract_direct_candidates(&nested_body, &url);
        if let Some(video_url) = find_video_url(&candidates, video_regex.as_ref()) {
            return Ok(StreamTarget {
                url: video_url,
                headers: video_headers.clone(),
            });
        }
        if depth < MAX_NESTED_DEPTH {
            for candidate in
                extract_iframe_candidates(&nested_body, &url, &seen_fetched, &mut queued)
            {
                queue.push_back((candidate, depth + 1));
            }
            if let Some(nested_regex) = nested_regex.as_ref() {
                for candidate in extract_nested_candidates(
                    &nested_body,
                    &url,
                    nested_regex,
                    &seen_fetched,
                    &mut queued,
                ) {
                    queue.push_back((candidate, depth + 1));
                }
            }
        }
    }

    if let Some(error) = first_error {
        return Err(error);
    }
    Err(video_not_found())
}

struct WebSelectorProvider {
    source_ref: String,
    source_name: String,
    icon_url: String,
    config: SelectorSearchConfig,
    channel_tiers: HashMap<String, i64>,
    agent: ureq::Agent,
    last_request: Mutex<Option<Instant>>,
}

impl WebSelectorProvider {
    fn search_inner(
        &self,
        query: &SourceQuery,
        deadline: Instant,
    ) -> Result<SearchOutcome, SourceError> {
        let auto_match = self.config.effective_auto_match();
        if !auto_match.enabled {
            return Ok(SearchOutcome {
                releases: Vec::new(),
                note: Some("该源仅支持手动浏览，Mocchi 暂不支持".to_owned()),
            });
        }

        let titles: Vec<&str> = query
            .titles
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .collect();
        if titles.is_empty() {
            return Ok(SearchOutcome {
                releases: Vec::new(),
                note: Some("缺少番剧标题，无法搜索网页源".to_owned()),
            });
        }

        let episodes = query.episodes();
        let season = crate::title::query_season(titles.iter().copied());
        let name_count = auto_match.search_use_subject_names_count.max(1) as usize;
        let search_user_agent = self.config.search_user_agent();
        let mut first_error = None;
        let mut any_success = false;
        let mut seen_keywords = HashSet::new();
        let mut seen_subjects = HashSet::new();
        let mut subjects_tried = 0usize;

        let mut search_keywords = Vec::new();
        for title in titles.iter().take(name_count).copied() {
            search_keywords.push(search_keyword(
                title,
                auto_match.search_remove_special,
                auto_match.search_use_only_first_word,
            ));
            if season.is_some() {
                if let Some(base) = crate::title::base_title(title) {
                    search_keywords.push(search_keyword(
                        &base,
                        auto_match.search_remove_special,
                        auto_match.search_use_only_first_word,
                    ));
                }
            }
        }

        for keyword in search_keywords {
            if deadline.saturating_duration_since(Instant::now()).is_zero() {
                return Err(SourceError::Timeout);
            }
            let keyword = keyword.trim();
            if keyword.is_empty() {
                continue;
            }
            let encoded = utf8_percent_encode(keyword, QUERY_ENCODE_SET).to_string();
            if !seen_keywords.insert(encoded.clone()) {
                continue;
            }
            let search_url = build_search_url(&self.config.search_url, &encoded);
            let body = match self.fetch(&search_url, &search_user_agent, deadline) {
                Ok(body) => {
                    any_success = true;
                    body
                }
                Err(error) => {
                    let fatal = is_fatal_error(&error);
                    if first_error.is_none() {
                        first_error = Some(error.clone());
                    }
                    if fatal {
                        return Err(error);
                    }
                    continue;
                }
            };
            let entries = parse_search_entries(&body, &self.config)?;
            let mut matched: Vec<(u8, &SearchSubject)> = entries
                .iter()
                .filter_map(|entry| {
                    if !title_matches(&entry.name, &titles) {
                        return None;
                    }
                    let rank =
                        crate::title::season_rank(&entry.name, season, query.episode_offset)?;
                    Some((rank, entry))
                })
                .collect();
            let Some(best_rank) = matched.iter().map(|(rank, _)| *rank).max() else {
                continue;
            };
            matched.retain(|(rank, _)| *rank == best_rank);
            if auto_match.prefer_shorter_name {
                matched.sort_by_key(|(_, entry)| entry.name.chars().count());
            }

            for (_, subject) in matched.into_iter().take(MAX_SUBJECTS_TO_TRY) {
                if subjects_tried >= MAX_SUBJECTS_TO_TRY {
                    break;
                }
                if !seen_subjects.insert(subject.url.clone()) {
                    continue;
                }
                if deadline.saturating_duration_since(Instant::now()).is_zero() {
                    return Err(SourceError::Timeout);
                }
                subjects_tried += 1;
                let detail = match self.fetch(&subject.url, &search_user_agent, deadline) {
                    Ok(detail) => {
                        any_success = true;
                        detail
                    }
                    Err(error) => {
                        let fatal = is_fatal_error(&error);
                        if first_error.is_none() {
                            first_error = Some(error.clone());
                        }
                        if fatal {
                            return Err(error);
                        }
                        continue;
                    }
                };
                let groups = parse_episodes(&detail, &subject.url, &self.config)?;
                let target_episodes: &[u32] = if auto_match.filter_by_episode_sort {
                    &episodes
                } else {
                    &[]
                };
                let releases = self.build_releases(subject, groups, target_episodes);
                if !releases.is_empty() {
                    return Ok(SearchOutcome {
                        releases,
                        note: None,
                    });
                }
            }
        }

        if !any_success {
            return Err(first_error.unwrap_or(SourceError::Timeout));
        }
        Ok(SearchOutcome {
            releases: Vec::new(),
            note: Some("没有找到匹配的网页视频资源".to_owned()),
        })
    }

    fn fetch(&self, url: &str, user_agent: &str, deadline: Instant) -> Result<String, SourceError> {
        self.wait_for_interval(deadline)?;
        fetch_text(&self.agent, url, user_agent, deadline)
    }

    fn wait_for_interval(&self, deadline: Instant) -> Result<(), SourceError> {
        if deadline.saturating_duration_since(Instant::now()).is_zero() {
            return Err(SourceError::Timeout);
        }
        let interval = Duration::from_millis(self.config.request_interval);
        if interval.is_zero() {
            return Ok(());
        }
        let mut last_request = self
            .last_request
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(last) = *last_request {
            let now = Instant::now();
            let next = last.checked_add(interval).unwrap_or(now);
            if next > now {
                let wait = next - now;
                let remaining = deadline.saturating_duration_since(now);
                if wait >= remaining {
                    return Err(SourceError::Timeout);
                }
                std::thread::sleep(wait);
            }
        }
        if deadline.saturating_duration_since(Instant::now()).is_zero() {
            return Err(SourceError::Timeout);
        }
        *last_request = Some(Instant::now());
        Ok(())
    }

    fn build_releases(
        &self,
        subject: &SearchSubject,
        mut groups: Vec<ChannelEpisodes>,
        target_episodes: &[u32],
    ) -> Vec<Release> {
        groups.sort_by_key(|group| {
            self.channel_tiers
                .get(&group.channel)
                .copied()
                .unwrap_or(i64::MAX)
        });
        let resolution = self.config.default_resolution.trim().to_owned();
        let subtitle = self.config.default_subtitle_language.trim();
        let languages = if subtitle.is_empty() {
            Vec::new()
        } else {
            vec![subtitle.to_owned()]
        };
        let mut seen_urls = HashSet::new();
        let mut releases = Vec::new();
        let subject_url = subject_page_url(&self.config.final_base_url(), &subject.url);

        for group in groups {
            for episode in group.episodes {
                if !target_episodes.is_empty() && !target_episodes.contains(&episode.episode) {
                    continue;
                }
                if !seen_urls.insert(episode.play_url.clone()) {
                    continue;
                }
                let channel = episode.channel.clone();
                let token = json!({
                    "episode_url": episode.play_url.clone(),
                    "channel": episode.channel.clone(),
                    "episode_name": episode.name.clone(),
                    "episode_sort": episode.episode,
                    "subject_name": subject.name.clone(),
                    "subject_url": subject.url.clone(),
                });
                let stream = StreamRelease {
                    source_ref: self.source_ref.clone(),
                    factory_id: "web-selector".to_owned(),
                    token,
                    channel: channel.clone(),
                    icon_url: self.icon_url.clone(),
                    subject_url: subject_url.clone(),
                    resolution: resolution.clone(),
                    languages: languages.clone(),
                    url: String::new(),
                    headers: Vec::new(),
                };
                let title = format!("{} · {}", subject.name, episode.name);
                let mut release = stream_release(
                    &self.source_name,
                    &title,
                    Some(episode.episode),
                    &channel,
                    stream,
                );
                release.source_episode = Some(episode.episode);
                release.anime_title = subject.name.clone();
                release.page_url = episode.play_url.clone();
                releases.push(release);
            }
        }
        releases
    }
}

impl Provider for WebSelectorProvider {
    fn search(&self, query: &SourceQuery) -> Result<SearchOutcome, SourceError> {
        self.search_inner(query, Instant::now() + SEARCH_OVERALL_TIMEOUT)
    }

    fn search_with_deadline(
        &self,
        query: &SourceQuery,
        deadline: Instant,
    ) -> Result<SearchOutcome, SourceError> {
        self.search_inner(query, deadline)
    }

    fn magnet(&self, _release: &Release) -> Result<String, SourceError> {
        Err(SourceError::Parse("流媒体资源没有磁力".to_owned()))
    }
}

fn parse_arguments(value: &Value) -> Result<WebSelectorArguments, SourceError> {
    serde_json::from_value(value.clone())
        .map_err(|error| SourceError::Parse(format!("web-selector 配置无效：{error}")))
}

fn validate_search_config(config: &SelectorSearchConfig) -> Result<(), SourceError> {
    if config.search_url.trim().is_empty() {
        return Err(SourceError::Parse("web-selector 缺少 searchUrl".to_owned()));
    }
    match config.subject_format_id.trim() {
        "a" => {
            if config
                .selector_subject_format_a
                .select_lists
                .trim()
                .is_empty()
            {
                return Err(SourceError::Parse(
                    "selectorSubjectFormatA.selectLists 不能为空".to_owned(),
                ));
            }
        }
        "indexed" => {
            if config
                .selector_subject_format_indexed
                .select_names
                .trim()
                .is_empty()
                || config
                    .selector_subject_format_indexed
                    .select_links
                    .trim()
                    .is_empty()
            {
                return Err(SourceError::Parse(
                    "selectorSubjectFormatIndexed 的选择器不能为空".to_owned(),
                ));
            }
        }
        "json-path-indexed" => {
            if config
                .selector_subject_format_json_path_indexed
                .select_names
                .trim()
                .is_empty()
                || config
                    .selector_subject_format_json_path_indexed
                    .select_links
                    .trim()
                    .is_empty()
            {
                return Err(SourceError::Parse(
                    "selectorSubjectFormatJsonPathIndexed 的路径不能为空".to_owned(),
                ));
            }
        }
        other => {
            return Err(SourceError::Parse(format!(
                "不支持的 web-selector 条目格式：{other}"
            )));
        }
    }
    match config.channel_format_id.trim() {
        "no-channel" => {
            if config
                .selector_channel_format_no_channel
                .select_episodes
                .trim()
                .is_empty()
            {
                return Err(SourceError::Parse(
                    "selectorChannelFormatNoChannel.selectEpisodes 不能为空".to_owned(),
                ));
            }
        }
        "index-grouped" => {
            let grouped = &config.selector_channel_format_flattened;
            if grouped.select_channel_names.trim().is_empty()
                || grouped.select_episode_lists.trim().is_empty()
                || grouped.select_episodes_from_list.trim().is_empty()
            {
                return Err(SourceError::Parse(
                    "selectorChannelFormatFlattened 的选择器不能为空".to_owned(),
                ));
            }
        }
        other => {
            return Err(SourceError::Parse(format!(
                "不支持的 web-selector 线路格式：{other}"
            )));
        }
    }
    Ok(())
}

fn make_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(REQUEST_TIMEOUT))
        .build()
        .into()
}

fn fetch_text(
    agent: &ureq::Agent,
    url: &str,
    user_agent: &str,
    deadline: Instant,
) -> Result<String, SourceError> {
    if deadline.saturating_duration_since(Instant::now()).is_zero() {
        return Err(SourceError::Timeout);
    }
    let request = agent.get(url).header("User-Agent", user_agent).header(
        "Accept",
        "text/html,application/xhtml+xml,application/json;q=0.9,*/*;q=0.8",
    );
    let request = crate::http::with_deadline(request, REQUEST_TIMEOUT, deadline)?;
    crate::http::get_text(request)
}

fn is_fatal_error(error: &SourceError) -> bool {
    matches!(
        error,
        SourceError::Timeout | SourceError::RateLimited { .. }
    )
}

fn build_search_url(template: &str, encoded_keyword: &str) -> String {
    template
        .replace("{keyword}", encoded_keyword)
        .replace("{page}", "1")
}

fn search_keyword(subject_name: &str, remove_special: bool, use_only_first_word: bool) -> String {
    let subject_name = subject_name.trim();
    if subject_name.is_empty() {
        return String::new();
    }
    if !remove_special {
        if !use_only_first_word {
            return subject_name.to_owned();
        }
        let words: Vec<&str> = subject_name.split_whitespace().collect();
        return first_search_word(&words);
    }

    let cleaned: String = subject_name
        .chars()
        .map(|character| {
            if character.is_alphanumeric() {
                character
            } else {
                ' '
            }
        })
        .collect();
    let raw_tokens: Vec<&str> = cleaned.split_whitespace().collect();
    let mut tokens = Vec::new();
    let mut index = 0usize;
    while index < raw_tokens.len() {
        let token = raw_tokens[index];
        let lower = token.to_lowercase();
        if matches!(lower.as_str(), "season" | "part" | "vol" | "volume" | "s")
            && index + 1 < raw_tokens.len()
            && raw_tokens[index + 1]
                .chars()
                .all(|character| character.is_ascii_digit())
        {
            index += 2;
            continue;
        }
        if is_season_marker(token, false) {
            index += 1;
            continue;
        }
        tokens.push(token);
        index += 1;
    }
    while tokens
        .last()
        .is_some_and(|token| is_season_marker(token, true))
    {
        tokens.pop();
    }
    if tokens.is_empty() {
        tokens = raw_tokens;
    }
    if !use_only_first_word {
        return tokens.join(" ");
    }
    first_search_word(&tokens)
}

fn first_search_word(words: &[&str]) -> String {
    if words.is_empty() {
        return String::new();
    }
    let mut start = 0usize;
    if words.len() > 1 && words[0].chars().count() == 1 && !words[0].is_ascii() {
        start = 1;
    }
    let first = words[start];
    if is_ascii_latin_word(first) && first.len() < 4 {
        let mut run = Vec::new();
        for word in &words[start..] {
            if is_ascii_latin_word(word) && !is_season_marker(word, true) {
                run.push(*word);
            } else {
                break;
            }
        }
        if run.len() > 1 {
            return run.join(" ");
        }
    }
    first.to_owned()
}

fn is_ascii_latin_word(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric())
}

fn is_season_marker(token: &str, include_ordinals: bool) -> bool {
    let lower = token.to_lowercase();
    if matches!(
        lower.as_str(),
        "season"
            | "part"
            | "vol"
            | "volume"
            | "movie"
            | "剧场版"
            | "劇場版"
            | "电影版"
            | "電影版"
            | "最终季"
            | "最终章"
            | "最终篇"
            | "完结篇"
            | "完結篇"
            | "终章"
            | "終章"
    ) {
        return true;
    }
    if lower.starts_with('第')
        && (lower.ends_with('季')
            || lower.ends_with('期')
            || lower.ends_with('部')
            || lower.ends_with('章'))
    {
        return true;
    }
    for prefix in ["season", "part", "volume", "vol", "s"] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            if !rest.is_empty() && rest.chars().all(|character| character.is_ascii_digit()) {
                return true;
            }
        }
    }
    if !include_ordinals {
        return false;
    }
    let is_ordinal = ["st", "nd", "rd", "th"].iter().any(|suffix| {
        lower.strip_suffix(suffix).is_some_and(|number| {
            !number.is_empty() && number.chars().all(|character| character.is_ascii_digit())
        })
    });
    if is_ordinal {
        return true;
    }
    matches!(
        lower.as_str(),
        "ii" | "iii" | "iv" | "v" | "vi" | "vii" | "viii" | "ix"
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SearchSubject {
    name: String,
    url: String,
}

#[derive(Debug, Clone)]
struct ParsedEpisode {
    channel: String,
    name: String,
    episode: u32,
    play_url: String,
}

#[derive(Debug, Clone)]
struct ChannelEpisodes {
    channel: String,
    episodes: Vec<ParsedEpisode>,
}

fn parse_search_entries(
    body: &str,
    config: &SelectorSearchConfig,
) -> Result<Vec<SearchSubject>, SourceError> {
    let base_url = config.final_base_url();
    match config.subject_format_id.trim() {
        "a" => parse_subject_a(body, &base_url, &config.selector_subject_format_a),
        "indexed" => {
            parse_subject_indexed(body, &base_url, &config.selector_subject_format_indexed)
        }
        "json-path-indexed" => parse_subject_json_path_indexed(
            body,
            &base_url,
            &config.selector_subject_format_json_path_indexed,
        ),
        other => Err(SourceError::Parse(format!(
            "不支持的 web-selector 条目格式：{other}"
        ))),
    }
}

fn parse_subject_a(
    body: &str,
    base_url: &str,
    config: &SubjectFormatAConfig,
) -> Result<Vec<SearchSubject>, SourceError> {
    let selector = parse_css(&config.select_lists, "selectorSubjectFormatA.selectLists")?;
    let document = Html::parse_document(body);
    let mut subjects = Vec::new();
    for element in document.select(&selector) {
        let title = element.value().attr("title").unwrap_or("");
        let name = if title.trim().is_empty() {
            text_of(&element)
        } else {
            title.to_owned()
        };
        let raw_href = element.value().attr("href").unwrap_or("");
        if let Some(subject) =
            make_subject(name, raw_href, base_url, config.link_template.as_deref())
        {
            subjects.push(subject);
        }
    }
    Ok(subjects)
}

fn parse_subject_indexed(
    body: &str,
    base_url: &str,
    config: &SubjectFormatIndexedConfig,
) -> Result<Vec<SearchSubject>, SourceError> {
    let names_selector = parse_css(
        &config.select_names,
        "selectorSubjectFormatIndexed.selectNames",
    )?;
    let links_selector = parse_css(
        &config.select_links,
        "selectorSubjectFormatIndexed.selectLinks",
    )?;
    let document = Html::parse_document(body);
    let names: Vec<String> = document
        .select(&names_selector)
        .filter_map(|element| {
            let text = text_of(&element);
            (!text.trim().is_empty()).then_some(text)
        })
        .collect();
    let links: Vec<String> = document
        .select(&links_selector)
        .filter_map(|element| {
            let href = element.value().attr("href").unwrap_or("").trim();
            (!href.is_empty()).then(|| href.to_owned())
        })
        .collect();
    Ok(names
        .into_iter()
        .zip(links)
        .filter_map(|(name, raw_href)| {
            make_subject(name, &raw_href, base_url, config.link_template.as_deref())
        })
        .collect())
}

fn parse_subject_json_path_indexed(
    body: &str,
    base_url: &str,
    config: &SubjectFormatJsonPathIndexedConfig,
) -> Result<Vec<SearchSubject>, SourceError> {
    if config.select_names.trim().is_empty() || config.select_links.trim().is_empty() {
        return Err(SourceError::Parse(
            "selectorSubjectFormatJsonPathIndexed 的路径不能为空".to_owned(),
        ));
    }
    if !config.select_names.trim().starts_with('$') || !config.select_links.trim().starts_with('$')
    {
        return Err(SourceError::Parse(
            "selectorSubjectFormatJsonPathIndexed 的路径必须以 $ 开头".to_owned(),
        ));
    }
    let root: Value = match serde_json::from_str(body) {
        Ok(root) => root,
        Err(_) => return Ok(Vec::new()),
    };
    let names: Vec<String> = jsonpath::select(&root, &config.select_names)
        .into_iter()
        .filter_map(json_single_string)
        .filter(|name| !name.trim().is_empty())
        .collect();
    let links: Vec<String> = jsonpath::select(&root, &config.select_links)
        .into_iter()
        .filter_map(json_single_string)
        .filter(|link| !link.trim().is_empty())
        .collect();
    Ok(names
        .into_iter()
        .zip(links)
        .filter_map(|(name, raw_href)| {
            make_subject(name, &raw_href, base_url, config.link_template.as_deref())
        })
        .collect())
}

fn json_single_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Array(items) => items.first().and_then(json_single_string),
        Value::Object(map) => map.values().next().and_then(json_single_string),
        Value::Null => None,
    }
}

fn make_subject(
    name: String,
    raw_href: &str,
    base_url: &str,
    link_template: Option<&str>,
) -> Option<SearchSubject> {
    if name.trim().is_empty() || raw_href.trim().is_empty() {
        return None;
    }
    let href = apply_link_template(link_template, raw_href);
    if href.trim().is_empty() {
        return None;
    }
    let url = resolve_with_base(base_url, &href);
    if !is_http_url(&url) {
        return None;
    }
    Some(SearchSubject { name, url })
}

fn apply_link_template(link_template: Option<&str>, raw_href: &str) -> String {
    match link_template {
        Some(template) if !template.trim().is_empty() => {
            template.replace("{value}", raw_href.trim())
        }
        _ => raw_href.trim().to_owned(),
    }
}

fn normalize_title_for_match(value: &str) -> String {
    value
        .chars()
        .flat_map(|character| character.to_lowercase())
        .filter(|character| character.is_alphanumeric())
        .collect()
}

fn title_matches(entry_name: &str, titles: &[&str]) -> bool {
    let entry_name = normalize_title_for_match(entry_name);
    if entry_name.is_empty() {
        return false;
    }
    titles.iter().any(|title| {
        let title = normalize_title_for_match(title);
        if title.is_empty() {
            return false;
        }
        entry_name == title || entry_name.contains(&title) || title.contains(&entry_name)
    })
}

fn parse_episodes(
    body: &str,
    subject_url: &str,
    config: &SelectorSearchConfig,
) -> Result<Vec<ChannelEpisodes>, SourceError> {
    match config.channel_format_id.trim() {
        "index-grouped" => {
            parse_index_grouped(body, subject_url, &config.selector_channel_format_flattened)
        }
        "no-channel" => parse_no_channel(
            body,
            subject_url,
            &config.selector_channel_format_no_channel,
        ),
        other => Err(SourceError::Parse(format!(
            "不支持的 web-selector 线路格式：{other}"
        ))),
    }
}

fn parse_index_grouped(
    body: &str,
    subject_url: &str,
    config: &IndexGroupedConfig,
) -> Result<Vec<ChannelEpisodes>, SourceError> {
    let names_selector = parse_css(
        &config.select_channel_names,
        "selectorChannelFormatFlattened.selectChannelNames",
    )?;
    let lists_selector = parse_css(
        &config.select_episode_lists,
        "selectorChannelFormatFlattened.selectEpisodeLists",
    )?;
    let episodes_selector = parse_css(
        &config.select_episodes_from_list,
        "selectorChannelFormatFlattened.selectEpisodesFromList",
    )?;
    let links_selector = if config.select_episode_links_from_list.trim().is_empty() {
        None
    } else {
        Some(parse_css(
            &config.select_episode_links_from_list,
            "selectorChannelFormatFlattened.selectEpisodeLinksFromList",
        )?)
    };
    let channel_regex = if config.match_channel_name.trim().is_empty() {
        None
    } else {
        Some(parse_required_regex(
            &config.match_channel_name,
            "selectorChannelFormatFlattened.matchChannelName",
        )?)
    };
    let episode_regex = if config.match_episode_sort_from_name.trim().is_empty() {
        None
    } else {
        Some(parse_required_regex(
            &config.match_episode_sort_from_name,
            "selectorChannelFormatFlattened.matchEpisodeSortFromName",
        )?)
    };

    let document = Html::parse_document(body);
    let labels: Vec<Option<(String, String)>> = document
        .select(&names_selector)
        .map(|element| {
            let label = text_of(&element).trim().to_owned();
            if label.is_empty() {
                return None;
            }
            let channel_name = match channel_regex.as_ref() {
                None => label.clone(),
                Some(regex) => {
                    let captures = regex.captures(&label).ok().flatten()?;
                    let name = captures
                        .name("ch")
                        .map(|capture| capture.as_str().to_owned())
                        .unwrap_or_else(|| label.clone());
                    if name.trim().is_empty() {
                        label.clone()
                    } else {
                        name
                    }
                }
            };
            Some((label, channel_name))
        })
        .collect();
    let lists: Vec<ElementRef<'_>> = document.select(&lists_selector).collect();
    let mut groups = Vec::new();

    for (label, list) in labels.into_iter().zip(lists) {
        let Some((_label, channel_name)) = label else {
            continue;
        };
        let links: Option<Vec<String>> = links_selector.as_ref().map(|selector| {
            list.select(selector)
                .filter_map(|element| {
                    let href = element.value().attr("href").unwrap_or("").trim();
                    (!href.is_empty()).then(|| href.to_owned())
                })
                .collect()
        });
        let mut episodes = Vec::new();
        for (index, element) in list.select(&episodes_selector).enumerate() {
            let name = text_of(&element);
            let href = links
                .as_ref()
                .and_then(|links| links.get(index))
                .map(String::as_str)
                .filter(|href| !href.trim().is_empty())
                .unwrap_or_else(|| element.value().attr("href").unwrap_or(""));
            if href.trim().is_empty() {
                continue;
            }
            let Some(episode) = parse_episode_sort(&name, episode_regex.as_ref()) else {
                continue;
            };
            let play_url = resolve_document_url(subject_url, href);
            if !is_http_url(&play_url) {
                continue;
            }
            episodes.push(ParsedEpisode {
                channel: channel_name.clone(),
                name,
                episode,
                play_url,
            });
        }
        groups.push(ChannelEpisodes {
            channel: channel_name,
            episodes,
        });
    }
    Ok(groups)
}

fn parse_no_channel(
    body: &str,
    subject_url: &str,
    config: &NoChannelConfig,
) -> Result<Vec<ChannelEpisodes>, SourceError> {
    let episodes_selector = parse_css(
        &config.select_episodes,
        "selectorChannelFormatNoChannel.selectEpisodes",
    )?;
    let links_selector = if config.select_episode_links.trim().is_empty() {
        None
    } else {
        Some(parse_css(
            &config.select_episode_links,
            "selectorChannelFormatNoChannel.selectEpisodeLinks",
        )?)
    };
    let episode_regex = if config.match_episode_sort_from_name.trim().is_empty() {
        None
    } else {
        Some(parse_required_regex(
            &config.match_episode_sort_from_name,
            "selectorChannelFormatNoChannel.matchEpisodeSortFromName",
        )?)
    };
    let document = Html::parse_document(body);
    let links: Option<Vec<String>> = links_selector.as_ref().map(|selector| {
        document
            .select(selector)
            .filter_map(|element| {
                let href = element.value().attr("href").unwrap_or("").trim();
                (!href.is_empty()).then(|| href.to_owned())
            })
            .collect()
    });
    let mut episodes = Vec::new();
    for (index, element) in document.select(&episodes_selector).enumerate() {
        let name = text_of(&element);
        let href = links
            .as_ref()
            .and_then(|links| links.get(index))
            .map(String::as_str)
            .filter(|href| !href.trim().is_empty())
            .unwrap_or_else(|| element.value().attr("href").unwrap_or(""));
        if href.trim().is_empty() {
            continue;
        }
        let Some(episode) = parse_episode_sort(&name, episode_regex.as_ref()) else {
            continue;
        };
        let play_url = resolve_document_url(subject_url, href);
        if !is_http_url(&play_url) {
            continue;
        }
        episodes.push(ParsedEpisode {
            channel: String::new(),
            name,
            episode,
            play_url,
        });
    }
    Ok(vec![ChannelEpisodes {
        channel: String::new(),
        episodes,
    }])
}

fn parse_episode_sort(name: &str, regex: Option<&Regex>) -> Option<u32> {
    let captured = regex.and_then(|regex| {
        regex.captures(name).ok().flatten().map(|captures| {
            captures
                .name("ep")
                .map(|capture| capture.as_str().to_owned())
                .or_else(|| captures.get(0).map(|capture| capture.as_str().to_owned()))
                .unwrap_or_default()
        })
    });
    let parsed = captured
        .as_deref()
        .and_then(parse_episode_number)
        .or_else(|| parse_episode_number(name));
    if let Some(episode) = parsed {
        return if episode == 0 { None } else { Some(episode) };
    }
    if is_possibly_movie(name) {
        Some(1)
    } else {
        None
    }
}

fn parse_episode_number(value: &str) -> Option<u32> {
    value.trim().parse::<u32>().ok()
}

fn is_possibly_movie(title: &str) -> bool {
    let title = title.trim();
    if title == "正片" || title == "高清版" {
        return true;
    }
    ["2160P", "1440P", "2K", "4K", "1080P", "720P"]
        .iter()
        .any(|marker| title.contains(marker))
}

fn text_of(element: &ElementRef<'_>) -> String {
    element.text().collect::<Vec<_>>().join("")
}

fn parse_css(selector: &str, context: &str) -> Result<Selector, SourceError> {
    if selector.trim().is_empty() {
        return Err(SourceError::Parse(format!("{context} 不能为空")));
    }
    Selector::parse(selector)
        .map_err(|error| SourceError::Parse(format!("{context} 无效：{error}")))
}

fn parse_required_regex(pattern: &str, context: &str) -> Result<Regex, SourceError> {
    Regex::new(pattern).map_err(|error| SourceError::Parse(format!("{context} 无效：{error}")))
}

fn compile_optional_regex(pattern: &str, context: &str) -> Result<Option<Regex>, SourceError> {
    if pattern.trim().is_empty() {
        Ok(None)
    } else {
        Regex::new(pattern)
            .map(Some)
            .map_err(|error| SourceError::Parse(format!("{context} 无效：{error}")))
    }
}

/// 本番剧详情页；解析不到时回退到站点根地址，仍不可用则留空。
fn subject_page_url(base_url: &str, subject_url: &str) -> String {
    let valid = |value: &str| {
        Url::parse(value.trim()).ok().is_some_and(|parsed| {
            matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
        })
    };
    let detail = subject_url.trim();
    if valid(detail) {
        return detail.to_owned();
    }
    let base = base_url.trim();
    if valid(base) {
        base.to_owned()
    } else {
        String::new()
    }
}

fn guess_base_url(search_url: &str) -> String {
    if let Ok(mut url) = Url::parse(search_url) {
        url.set_path("/");
        url.set_query(None);
        url.set_fragment(None);
        return url.to_string().trim_end_matches('/').to_owned();
    }
    let search_url = search_url.trim();
    if let Some(scheme_index) = search_url.find("//") {
        let start = scheme_index + 2;
        return match search_url[start..].find('/') {
            Some(slash_index) => search_url[..start + slash_index].to_owned(),
            None => search_url.trim_end_matches('/').to_owned(),
        };
    }
    search_url
        .split('?')
        .next()
        .unwrap_or("")
        .trim_end_matches('/')
        .to_owned()
}

fn resolve_with_base(base_url: &str, href: &str) -> String {
    let href = href.trim();
    if href.is_empty() {
        return String::new();
    }
    if Url::parse(href).is_ok() {
        return href.to_owned();
    }
    let normalized_base = if base_url.ends_with('/') {
        base_url.to_owned()
    } else {
        format!("{base_url}/")
    };
    match Url::parse(&normalized_base).and_then(|base| base.join(href)) {
        Ok(url) => url.to_string(),
        Err(_) => href.to_owned(),
    }
}

fn resolve_document_url(document_url: &str, href: &str) -> String {
    let href = href.trim();
    if href.is_empty() {
        return String::new();
    }
    if let Ok(base) = Url::parse(document_url) {
        if let Ok(url) = base.join(href) {
            return url.to_string();
        }
    }
    resolve_with_base(document_url, href)
}

fn is_http_url(value: &str) -> bool {
    matches!(
        Url::parse(value),
        Ok(url) if matches!(url.scheme(), "http" | "https")
    )
}

fn unescape_html(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(index) = rest.find('&') {
        output.push_str(&rest[..index]);
        let tail = &rest[index..];
        let decoded = tail.find(';').and_then(|semicolon| {
            if semicolon <= 1 || semicolon > 12 {
                return None;
            }
            let entity = &tail[1..semicolon];
            let character = match entity {
                "amp" => Some('&'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "nbsp" => Some(' '),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => {
                    entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            }?;
            Some((semicolon, character))
        });
        if let Some((semicolon, character)) = decoded {
            output.push(character);
            rest = &tail[semicolon + 1..];
            continue;
        }
        output.push('&');
        rest = &tail[1..];
    }
    output.push_str(rest);
    output
}

fn decode_script_escapes(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = String::with_capacity(input.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] != b'\\' {
            let character = input[index..].chars().next().unwrap_or_default();
            output.push(character);
            index += character.len_utf8();
            continue;
        }
        if index + 1 >= bytes.len() {
            output.push('\\');
            index += 1;
            continue;
        }
        match bytes[index + 1] {
            b'/' => {
                output.push('/');
                index += 2;
            }
            b'u' if index + 6 <= bytes.len() => {
                let hex = &input[index + 2..index + 6];
                match u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) {
                    Some(character) => {
                        output.push(character);
                        index += 6;
                    }
                    None => {
                        output.push('\\');
                        index += 1;
                    }
                }
            }
            b'x' if index + 4 <= bytes.len() => {
                let hex = &input[index + 2..index + 4];
                match u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) {
                    Some(character) => {
                        output.push(character);
                        index += 4;
                    }
                    None => {
                        output.push('\\');
                        index += 1;
                    }
                }
            }
            _ => {
                output.push('\\');
                index += 1;
            }
        }
    }
    output
}

fn normalize_url_candidate(raw: &str) -> String {
    let trimmed = raw
        .trim()
        .trim_matches(|character| character == '"' || character == '\'');
    trimmed
        .trim_end_matches(|character| {
            matches!(character, '"' | '\'' | '<' | '>' | ')' | ';' | ',' | '\\')
        })
        .trim()
        .to_owned()
}

fn extract_direct_candidates(body: &str, page_url: &str) -> Vec<String> {
    let decoded = decode_script_escapes(&unescape_html(body));
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    if let Ok(url_regex) = Regex::new(r#"https?://[^\s"'<>\\]+"#) {
        for found in url_regex.find_iter(&decoded).flatten() {
            let candidate = normalize_url_candidate(found.as_str());
            if !candidate.is_empty() && is_http_url(&candidate) && seen.insert(candidate.clone()) {
                candidates.push(candidate);
            }
        }
    }
    let document = Html::parse_document(body);
    for (selector_text, attribute) in [
        ("video[src]", "src"),
        ("source[src]", "src"),
        ("a[href]", "href"),
        ("iframe[src]", "src"),
    ] {
        let Ok(selector) = Selector::parse(selector_text) else {
            continue;
        };
        for element in document.select(&selector) {
            let Some(raw) = element.value().attr(attribute) else {
                continue;
            };
            let raw = decode_script_escapes(&unescape_html(raw.trim()));
            if raw.is_empty()
                || raw.starts_with('#')
                || raw.starts_with("javascript:")
                || raw.starts_with("mailto:")
            {
                continue;
            }
            let resolved = resolve_document_url(page_url, &raw);
            let candidate = normalize_url_candidate(&resolved);
            if !candidate.is_empty() && is_http_url(&candidate) && seen.insert(candidate.clone()) {
                candidates.push(candidate);
            }
        }
    }
    candidates
}

fn extract_nested_candidates(
    body: &str,
    page_url: &str,
    nested_regex: &Regex,
    seen: &HashSet<String>,
    queued: &mut HashSet<String>,
) -> Vec<String> {
    let document = Html::parse_document(body);
    let mut candidates = Vec::new();
    for (selector_text, attribute) in [("a[href]", "href"), ("iframe[src]", "src")] {
        let Ok(selector) = Selector::parse(selector_text) else {
            continue;
        };
        for element in document.select(&selector) {
            let Some(raw) = element.value().attr(attribute) else {
                continue;
            };
            let raw = decode_script_escapes(&unescape_html(raw.trim()));
            if raw.is_empty()
                || raw.starts_with('#')
                || raw.starts_with("javascript:")
                || raw.starts_with("mailto:")
            {
                continue;
            }
            let resolved = resolve_document_url(page_url, &raw);
            let resolved = normalize_url_candidate(&resolved);
            if !is_http_url(&resolved) || !matches!(nested_regex.is_match(&resolved), Ok(true)) {
                continue;
            }
            if seen.contains(&resolved) || !queued.insert(resolved.clone()) {
                continue;
            }
            candidates.push(resolved);
        }
    }
    candidates
}

fn extract_iframe_candidates(
    body: &str,
    page_url: &str,
    seen: &HashSet<String>,
    queued: &mut HashSet<String>,
) -> Vec<String> {
    let document = Html::parse_document(body);
    let Ok(selector) = Selector::parse("iframe[src]") else {
        return Vec::new();
    };
    let mut candidates = Vec::new();
    for element in document.select(&selector) {
        let Some(raw) = element.value().attr("src") else {
            continue;
        };
        let raw = decode_script_escapes(&unescape_html(raw.trim()));
        if raw.is_empty()
            || raw.starts_with('#')
            || raw.starts_with("javascript:")
            || raw.starts_with("mailto:")
        {
            continue;
        }
        let resolved = normalize_url_candidate(&resolve_document_url(page_url, &raw));
        if !is_http_url(&resolved) {
            continue;
        }
        if seen.contains(&resolved) || !queued.insert(resolved.clone()) {
            continue;
        }
        candidates.push(resolved);
    }
    candidates
}

fn find_video_url(candidates: &[String], regex: Option<&Regex>) -> Option<String> {
    let regex = regex?;
    for candidate in candidates {
        let Ok(Some(captures)) = regex.captures(candidate) else {
            continue;
        };
        let selected = captures
            .name("v")
            .map(|capture| capture.as_str())
            .filter(|value| !value.trim().is_empty())
            .map(|value| normalize_url_candidate(&unescape_html(value.trim())))
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| candidate.clone());
        if let Ok(url) = Url::parse(&selected) {
            return Some(url.to_string());
        }
        return Some(selected);
    }
    None
}

fn build_video_headers(config: &SelectorSearchConfig) -> Vec<(String, String)> {
    let mut headers = Vec::new();
    let referer = config.match_video.add_headers_to_video.referer.trim();
    if !referer.is_empty() {
        headers.push(("Referer".to_owned(), referer.to_owned()));
    }
    headers.push(("User-Agent".to_owned(), config.playback_user_agent()));
    let cookies = config.match_video.cookies.trim();
    if !cookies.is_empty() {
        headers.push(("Cookie".to_owned(), cookies.to_owned()));
    }
    headers
}

fn video_not_found() -> SourceError {
    SourceError::Parse("没有在播放页找到视频地址（可能需要浏览器渲染/验证码）".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use httpmock::prelude::*;

    fn source(arguments: Value, version: i64) -> AnimekoSource {
        AnimekoSource {
            id: "test".to_owned(),
            factory_id: "web-selector".to_owned(),
            version,
            arguments,
            tags: Vec::new(),
        }
    }

    fn web_arguments(channel_tiers: Value, search_config: Value) -> Value {
        json!({
            "name": "测试网页源",
            "description": "",
            "iconUrl": "",
            "tier": 4,
            "channelTiers": channel_tiers,
            "searchConfig": search_config,
        })
    }

    fn provider(arguments: Value) -> Box<dyn Provider> {
        build_provider("sub:test:src", &source(arguments, 2)).expect("provider 应能构建")
    }

    fn query(title: &str, episode: Option<u32>) -> SourceQuery {
        SourceQuery {
            bgm_id: 0,
            episode,
            alternate_episode: None,
            episode_offset: 0,
            titles: vec![title.to_owned()],
        }
    }

    fn resolve_arguments(search_config: Value) -> Value {
        json!({
            "name": "测试网页源",
            "searchConfig": search_config,
        })
    }

    fn stream_at(episode_url: &str) -> StreamRelease {
        StreamRelease {
            source_ref: "sub:test:src".to_owned(),
            factory_id: "web-selector".to_owned(),
            token: json!({"episode_url": episode_url}),
            ..StreamRelease::default()
        }
    }

    #[test]
    fn rejects_sources_newer_than_schema_v2() {
        let result = build_provider("sub:test:src", &source(json!({}), 3));
        match result {
            Err(SourceError::Parse(message)) => {
                assert!(message.contains("订阅源版本过高，需要更新 Mocchi"));
            }
            _ => panic!("版本 3 的订阅源应被拒绝"),
        }
    }

    #[test]
    fn disabled_auto_match_returns_note_without_requests() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET).path("/search");
            then.status(200).body("<html></html>");
        });
        let arguments = web_arguments(
            json!({}),
            json!({
                "searchUrl": format!("{}/search?q={{keyword}}", server.base_url()),
                "requestInterval": 0,
                "autoMatch": {"enabled": false},
            }),
        );
        let outcome = provider(arguments)
            .search(&query("测试番剧", Some(1)))
            .expect("应返回提示");
        assert!(outcome.releases.is_empty());
        assert_eq!(
            outcome.note.as_deref(),
            Some("该源仅支持手动浏览，Mocchi 暂不支持")
        );
        mock.assert_calls(0);
    }

    #[test]
    fn parses_subject_format_a_and_returns_stream_release() {
        let server = MockServer::start();
        let base = server.base_url();
        let search_mock = server.mock(|when, then| {
            when.method(GET)
                .path("/search")
                .query_param("q", "葬送的芙莉莲");
            then.status(200).body(
                r#"<html><body>
                <a class="result" href="/subject/1" title="葬送的芙莉莲">条目</a>
                <a class="unrelated" href="/subject/99" title="无关条目">无关</a>
                </body></html>"#,
            );
        });
        let detail_mock = server.mock(|when, then| {
            when.method(GET).path("/subject/1");
            then.status(200).body(
                r#"<div id="glist-1">
                  <div class="module-blocklist scroll-box scroll-box-y"><div>
                    <a href="/play/1-1">第1话</a>
                    <a href="/play/1-2">第2话</a>
                    <a href="/play/1-0">第0话</a>
                    <a href="/play/1-ova">OVA</a>
                  </div></div>
                </div>"#,
            );
        });
        let arguments = web_arguments(
            json!({}),
            json!({
                "searchUrl": format!("{base}/search?q={{keyword}}"),
                "requestInterval": 0,
                "subjectFormatId": "a",
                "selectorSubjectFormatA": {"selectLists": "a.result"},
                "channelFormatId": "no-channel",
            }),
        );

        let outcome = provider(arguments)
            .search(&query("葬送的芙莉莲", Some(2)))
            .expect("搜索应成功");
        search_mock.assert_calls(1);
        detail_mock.assert_calls(1);
        assert_eq!(outcome.releases.len(), 1);
        let release = &outcome.releases[0];
        assert_eq!(release.episode, Some(2));
        assert_eq!(release.source_episode, Some(2));
        assert_eq!(release.group, "");
        assert_eq!(release.source, "测试网页源");
        assert_eq!(release.resolution, "1080P");
        assert_eq!(release.languages, vec!["CHS"]);
        assert!(crate::is_stream_uri(&release.torrent_url));

        let stream = release.stream.as_ref().expect("应带流媒体信息");
        assert_eq!(stream.factory_id, "web-selector");
        assert_eq!(stream.source_ref, "sub:test:src");
        assert_eq!(stream.channel, "");
        assert_eq!(stream.resolution, "1080P");
        assert_eq!(stream.languages, vec!["CHS"]);
        let expected_episode_url = format!("{base}/play/1-2");
        assert_eq!(
            stream.token["episode_url"].as_str(),
            Some(expected_episode_url.as_str())
        );
        assert_eq!(stream.token["episode_name"].as_str(), Some("第2话"));
        assert_eq!(stream.token["episode_sort"].as_u64(), Some(2));
        assert_eq!(stream.token["subject_name"].as_str(), Some("葬送的芙莉莲"));
        let expected_subject_url = format!("{base}/subject/1");
        assert_eq!(
            stream.token["subject_url"].as_str(),
            Some(expected_subject_url.as_str())
        );
        assert_eq!(stream.subject_url, expected_subject_url);
        assert_eq!(release.page_url, expected_episode_url);
    }

    #[test]
    fn parses_indexed_subjects_with_link_template_and_relative_episode_url() {
        let server = MockServer::start();
        let base = server.base_url();
        let search_mock = server.mock(|when, then| {
            when.method(GET)
                .path("/api/search")
                .query_param("q", "葬送的芙莉莲");
            then.status(200).body(
                r#"<html><body>
                  <div class="item"><span class="name">无关条目</span><a class="go" href="99">播放</a></div>
                  <div class="item"><span class="name">葬送的芙莉莲</span><a class="go" href="42">播放</a></div>
                </body></html>"#,
            );
        });
        let detail_mock = server.mock(|when, then| {
            when.method(GET).path("/detail/42");
            then.status(200).body(
                r#"<div id="glist-1">
                  <div class="module-blocklist scroll-box scroll-box-y"><div>
                    <a href="episode/1">第1话</a>
                  </div></div>
                </div>"#,
            );
        });
        let unrelated_mock = server.mock(|when, then| {
            when.method(GET).path("/detail/99");
            then.status(200).body("<html></html>");
        });
        let arguments = web_arguments(
            json!({}),
            json!({
                "searchUrl": format!("{base}/api/search?q={{keyword}}"),
                "requestInterval": 0,
                "subjectFormatId": "indexed",
                "selectorSubjectFormatIndexed": {
                    "selectNames": ".item .name",
                    "selectLinks": ".item .go",
                    "linkTemplate": "/detail/{value}",
                },
                "channelFormatId": "no-channel",
            }),
        );

        let outcome = provider(arguments)
            .search(&query("葬送的芙莉莲", Some(1)))
            .expect("搜索应成功");
        search_mock.assert_calls(1);
        detail_mock.assert_calls(1);
        unrelated_mock.assert_calls(0);
        assert_eq!(outcome.releases.len(), 1);
        let stream = outcome.releases[0].stream.as_ref().unwrap();
        let expected_episode_url = format!("{base}/detail/episode/1");
        assert_eq!(
            stream.token["episode_url"].as_str(),
            Some(expected_episode_url.as_str())
        );
        let expected_subject_url = format!("{base}/detail/42");
        assert_eq!(
            stream.token["subject_url"].as_str(),
            Some(expected_subject_url.as_str())
        );
    }

    #[test]
    fn parses_json_path_indexed_subjects() {
        let server = MockServer::start();
        let base = server.base_url();
        let search_mock = server.mock(|when, then| {
            when.method(GET)
                .path("/api/search")
                .query_param("q", "葬送的芙莉莲");
            then.status(200).body(
                r#"[
                  {"title":"无关条目","url":"99"},
                  {"name":"葬送的芙莉莲","id":"42"},
                  {"title":"其他条目","url":"43"}
                ]"#,
            );
        });
        let detail_mock = server.mock(|when, then| {
            when.method(GET).path("/detail/42");
            then.status(200).body(
                r#"<div id="glist-1">
                  <div class="module-blocklist scroll-box scroll-box-y"><div>
                    <a href="/play/42-1">第1话</a>
                  </div></div>
                </div>"#,
            );
        });
        let arguments = web_arguments(
            json!({}),
            json!({
                "searchUrl": format!("{base}/api/search?q={{keyword}}"),
                "requestInterval": 0,
                "subjectFormatId": "json-path-indexed",
                "selectorSubjectFormatJsonPathIndexed": {
                    "selectNames": "$[*]['title','name']",
                    "selectLinks": "$[*]['url','id']",
                    "linkTemplate": "/detail/{value}",
                },
                "channelFormatId": "no-channel",
            }),
        );

        let outcome = provider(arguments)
            .search(&query("葬送的芙莉莲", Some(1)))
            .expect("搜索应成功");
        search_mock.assert_calls(1);
        detail_mock.assert_calls(1);
        assert_eq!(outcome.releases.len(), 1);
        let stream = outcome.releases[0].stream.as_ref().unwrap();
        let expected_episode_url = format!("{base}/play/42-1");
        assert_eq!(
            stream.token["episode_url"].as_str(),
            Some(expected_episode_url.as_str())
        );
        assert_eq!(stream.token["subject_name"].as_str(), Some("葬送的芙莉莲"));
        let expected_subject_url = format!("{base}/detail/42");
        assert_eq!(
            stream.token["subject_url"].as_str(),
            Some(expected_subject_url.as_str())
        );
    }

    #[test]
    fn title_matching_prefers_shorter_matching_entry_and_skips_unrelated() {
        let server = MockServer::start();
        let base = server.base_url();
        let search_mock = server.mock(|when, then| {
            when.method(GET)
                .path("/search")
                .query_param("q", "葬送的芙莉莲");
            then.status(200).body(
                r#"<html><body>
                <a class="result" href="/subject/long" title="葬送的芙莉莲 第二季">长</a>
                <a class="result" href="/subject/wrong" title="完全不同">错</a>
                <a class="result" href="/subject/short" title="葬送的芙莉莲!">短</a>
                </body></html>"#,
            );
        });
        let short_mock = server.mock(|when, then| {
            when.method(GET).path("/subject/short");
            then.status(200).body(
                r#"<div id="glist-1">
                  <div class="module-blocklist scroll-box scroll-box-y"><div>
                    <a href="/play/short-3">第3话</a>
                  </div></div>
                </div>"#,
            );
        });
        let long_mock = server.mock(|when, then| {
            when.method(GET).path("/subject/long");
            then.status(200).body("<html></html>");
        });
        let wrong_mock = server.mock(|when, then| {
            when.method(GET).path("/subject/wrong");
            then.status(200).body("<html></html>");
        });
        let arguments = web_arguments(
            json!({}),
            json!({
                "searchUrl": format!("{base}/search?q={{keyword}}"),
                "requestInterval": 0,
                "subjectFormatId": "a",
                "selectorSubjectFormatA": {"selectLists": "a.result"},
                "channelFormatId": "no-channel",
            }),
        );

        let outcome = provider(arguments)
            .search(&query("葬送的芙莉莲", Some(3)))
            .expect("搜索应成功");
        search_mock.assert_calls(1);
        short_mock.assert_calls(1);
        long_mock.assert_calls(0);
        wrong_mock.assert_calls(0);
        assert_eq!(outcome.releases.len(), 1);
        let stream = outcome.releases[0].stream.as_ref().unwrap();
        let expected_subject_url = format!("{base}/subject/short");
        assert_eq!(
            stream.token["subject_url"].as_str(),
            Some(expected_subject_url.as_str())
        );
    }

    #[test]
    fn season_query_prefers_explicit_season_entry_over_shorter_base_title() {
        let server = MockServer::start();
        let base = server.base_url();
        let search_mock = server.mock(|when, then| {
            when.method(GET)
                .path("/search")
                .query_param("q", "葬送的芙莉莲");
            then.status(200).body(
                r#"<html><body>
                <a class="result" href="/subject/season1" title="葬送的芙莉莲">第一季</a>
                <a class="result" href="/subject/season2" title="葬送的芙莉莲 第二季">第二季</a>
                <a class="result" href="/subject/season3" title="葬送的芙莉莲 第三季">第三季</a>
                </body></html>"#,
            );
        });
        let season2_mock = server.mock(|when, then| {
            when.method(GET).path("/subject/season2");
            then.status(200).body(
                r#"<div id="glist-1">
                  <div class="module-blocklist scroll-box scroll-box-y"><div>
                    <a href="/play/season2-1">第1话</a>
                  </div></div>
                </div>"#,
            );
        });
        let season1_mock = server.mock(|when, then| {
            when.method(GET).path("/subject/season1");
            then.status(200).body("<html></html>");
        });
        let season3_mock = server.mock(|when, then| {
            when.method(GET).path("/subject/season3");
            then.status(200).body("<html></html>");
        });
        let arguments = web_arguments(
            json!({}),
            json!({
                "searchUrl": format!("{base}/search?q={{keyword}}"),
                "searchUseOnlyFirstWord": true,
                "requestInterval": 0,
                "subjectFormatId": "a",
                "selectorSubjectFormatA": {"selectLists": "a.result"},
                "channelFormatId": "no-channel",
            }),
        );

        let outcome = provider(arguments)
            .search(&query("葬送的芙莉莲 第二季", Some(1)))
            .expect("搜索应成功");
        search_mock.assert_calls(1);
        season2_mock.assert_calls(1);
        season1_mock.assert_calls(0);
        season3_mock.assert_calls(0);
        assert_eq!(outcome.releases.len(), 1);
        let stream = outcome.releases[0].stream.as_ref().unwrap();
        let expected_subject_url = format!("{base}/subject/season2");
        assert_eq!(
            stream.token["subject_url"].as_str(),
            Some(expected_subject_url.as_str())
        );
    }

    #[test]
    fn season_search_falls_back_to_base_title_when_rule_keeps_season() {
        let server = MockServer::start();
        let base = server.base_url();
        let full = server.mock(|when, then| {
            when.method(GET)
                .path("/search")
                .query_param("q", "葬送的芙莉莲 第二季");
            then.status(200).body("<html></html>");
        });
        let fallback = server.mock(|when, then| {
            when.method(GET)
                .path("/search")
                .query_param("q", "葬送的芙莉莲");
            then.status(200).body(
                r#"<html><body>
                <a class="result" href="/subject/season2" title="葬送的芙莉莲 第二季">第二季</a>
                </body></html>"#,
            );
        });
        let detail = server.mock(|when, then| {
            when.method(GET).path("/subject/season2");
            then.status(200).body(
                r#"<div id="glist-1">
                  <div class="module-blocklist scroll-box scroll-box-y"><div>
                    <a href="/play/season2-1">第1话</a>
                  </div></div>
                </div>"#,
            );
        });
        let arguments = web_arguments(
            json!({}),
            json!({
                "searchUrl": format!("{base}/search?q={{keyword}}"),
                "searchUseOnlyFirstWord": false,
                "searchRemoveSpecial": false,
                "requestInterval": 0,
                "subjectFormatId": "a",
                "selectorSubjectFormatA": {"selectLists": "a.result"},
                "channelFormatId": "no-channel",
            }),
        );

        let outcome = provider(arguments)
            .search(&query("葬送的芙莉莲 第二季", Some(1)))
            .expect("搜索应成功");
        full.assert_calls(1);
        fallback.assert_calls(1);
        detail.assert_calls(1);
        assert_eq!(outcome.releases.len(), 1);
        assert_eq!(
            outcome.releases[0].stream.as_ref().unwrap().token["subject_url"],
            format!("{base}/subject/season2")
        );
    }

    #[test]
    fn index_grouped_orders_channels_by_tier() {
        let server = MockServer::start();
        let base = server.base_url();
        let search_mock = server.mock(|when, then| {
            when.method(GET)
                .path("/search")
                .query_param("q", "葬送的芙莉莲");
            then.status(200).body(
                r#"<html><body>
                <a class="result" href="/subject/1" title="葬送的芙莉莲">条目</a>
                </body></html>"#,
            );
        });
        let detail_mock = server.mock(|when, then| {
            when.method(GET).path("/subject/1");
            then.status(200).body(
                r#"<div class="anthology-tab"><div class="swiper-wrapper">
                    <a>未配置线路3</a>
                    <a>备用线路2</a>
                    <a>主线线路1</a>
                  </div></div>
                  <div class="anthology-list-box"><a href="/play/none-1">第1话</a></div>
                  <div class="anthology-list-box"><a href="/play/backup-1">第1话</a></div>
                  <div class="anthology-list-box"><a href="/play/main-1">第1话</a></div>"#,
            );
        });
        let arguments = web_arguments(
            json!({"主线线路": 10, "备用线路": 20}),
            json!({
                "searchUrl": format!("{base}/search?q={{keyword}}"),
                "requestInterval": 0,
                "subjectFormatId": "a",
                "selectorSubjectFormatA": {"selectLists": "a.result"},
                "channelFormatId": "index-grouped",
                "selectorChannelFormatFlattened": {},
            }),
        );

        let outcome = provider(arguments)
            .search(&query("葬送的芙莉莲", Some(1)))
            .expect("搜索应成功");
        search_mock.assert_calls(1);
        detail_mock.assert_calls(1);
        assert_eq!(outcome.releases.len(), 3);
        let groups: Vec<&str> = outcome
            .releases
            .iter()
            .map(|release| release.group.as_str())
            .collect();
        assert_eq!(groups, vec!["主线线路", "备用线路", "未配置线路"]);
        let channels: Vec<String> = outcome
            .releases
            .iter()
            .map(|release| {
                release.stream.as_ref().unwrap().token["channel"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        assert_eq!(channels, vec!["主线线路", "备用线路", "未配置线路"]);
        let expected_url = format!("{base}/play/main-1");
        let main_stream = outcome.releases[0].stream.as_ref().unwrap();
        assert_eq!(
            main_stream.token["episode_url"].as_str(),
            Some(expected_url.as_str())
        );
    }

    #[test]
    fn index_grouped_uses_episode_link_selector_and_movie_fallback() {
        let server = MockServer::start();
        let base = server.base_url();
        let search_mock = server.mock(|when, then| {
            when.method(GET)
                .path("/search")
                .query_param("q", "葬送的芙莉莲");
            then.status(200).body(
                r#"<html><body>
                <a class="result" href="/subject/1" title="葬送的芙莉莲">条目</a>
                </body></html>"#,
            );
        });
        let detail_mock = server.mock(|when, then| {
            when.method(GET).path("/subject/1");
            then.status(200).body(
                r#"<div class="anthology-tab"><div class="swiper-wrapper">
                    <a>正片线路9</a>
                  </div></div>
                  <div class="anthology-list-box">
                    <a href="/play/movie-0"><span class="ep">正片</span></a>
                    <a href="/play/ep-2"><span class="ep">第2话</span></a>
                  </div>"#,
            );
        });
        let arguments = web_arguments(
            json!({}),
            json!({
                "searchUrl": format!("{base}/search?q={{keyword}}"),
                "requestInterval": 0,
                "subjectFormatId": "a",
                "selectorSubjectFormatA": {"selectLists": "a.result"},
                "channelFormatId": "index-grouped",
                "selectorChannelFormatFlattened": {
                    "selectEpisodesFromList": "span.ep",
                    "selectEpisodeLinksFromList": "a",
                },
            }),
        );

        let outcome = provider(arguments)
            .search(&query("葬送的芙莉莲", Some(1)))
            .expect("搜索应成功");
        search_mock.assert_calls(1);
        detail_mock.assert_calls(1);
        assert_eq!(outcome.releases.len(), 1);
        let release = &outcome.releases[0];
        assert_eq!(release.episode, Some(1));
        assert_eq!(release.group, "正片线路");
        let stream = release.stream.as_ref().unwrap();
        let expected_url = format!("{base}/play/movie-0");
        assert_eq!(
            stream.token["episode_url"].as_str(),
            Some(expected_url.as_str())
        );
        assert_eq!(stream.token["episode_name"].as_str(), Some("正片"));
    }

    #[test]
    fn maps_rate_limit_response() {
        let server = MockServer::start();
        let base = server.base_url();
        let mock = server.mock(|when, then| {
            when.method(GET).path("/search").query_param("q", "测试");
            then.status(429).header("retry-after", "7");
        });
        let arguments = web_arguments(
            json!({}),
            json!({
                "searchUrl": format!("{base}/search?q={{keyword}}"),
                "requestInterval": 0,
            }),
        );
        let error = provider(arguments)
            .search(&query("测试", Some(1)))
            .expect_err("429 应返回限流错误");
        mock.assert_calls(1);
        assert_eq!(
            error,
            SourceError::RateLimited {
                retry_after: Some(7)
            }
        );
    }

    #[test]
    fn maps_forbidden_response() {
        let server = MockServer::start();
        let base = server.base_url();
        let mock = server.mock(|when, then| {
            when.method(GET).path("/search").query_param("q", "测试");
            then.status(403);
        });
        let arguments = web_arguments(
            json!({}),
            json!({
                "searchUrl": format!("{base}/search?q={{keyword}}"),
                "requestInterval": 0,
            }),
        );
        let error = provider(arguments)
            .search(&query("测试", Some(1)))
            .expect_err("403 应返回 HTTP 错误");
        mock.assert_calls(1);
        assert_eq!(error, SourceError::Http { status: 403 });
    }

    #[test]
    fn resolves_direct_video_with_named_group_and_headers() {
        let server = MockServer::start();
        let base = server.base_url();
        let episode_mock = server.mock(|when, then| {
            when.method(GET)
                .path("/episode")
                .header("user-agent", "Custom-UA/1.0");
            then.status(200).body(
                r#"<html><body>
                <script>
                  const video = "https://media.example.test/video.mp4?token=abc&amp;quality=1080";
                </script>
                </body></html>"#,
            );
        });
        let match_video_url = r"(?<v>https://media\.example\.test/video\.mp4\?[A-Za-z0-9=&]+)";
        let arguments = resolve_arguments(json!({
            "searchUrl": format!("{base}/search?q={{keyword}}"),
            "requestInterval": 0,
            "userAgent": "Custom-UA/1.0",
            "matchVideo": {
                "enableNestedUrl": false,
                "matchVideoUrl": match_video_url,
                "cookies": "quality=1080",
                "addHeadersToVideo": {
                    "referer": "https://ref.example.test/watch",
                    "userAgent": "Legacy-UA/2.0",
                },
            },
        }));
        let episode_url = format!("{base}/episode");
        let target = resolve_stream(&arguments, &stream_at(&episode_url)).expect("应解析出视频");
        episode_mock.assert_calls(1);
        assert_eq!(
            target.url,
            "https://media.example.test/video.mp4?token=abc&quality=1080"
        );
        assert_eq!(
            target.headers,
            vec![
                (
                    "Referer".to_owned(),
                    "https://ref.example.test/watch".to_owned()
                ),
                ("User-Agent".to_owned(), "Custom-UA/1.0".to_owned()),
                ("Cookie".to_owned(), "quality=1080".to_owned()),
            ]
        );
    }

    #[test]
    fn resolves_direct_video_without_group_and_uses_legacy_user_agent() {
        let server = MockServer::start();
        let base = server.base_url();
        let episode_mock = server.mock(|when, then| {
            when.method(GET).path("/episode-no-group");
            then.status(200).body(
                r#"<html><body>
                <a href="https://cdn.example.test/show/ep1.m3u8?token=1&amp;x=2">play</a>
                </body></html>"#,
            );
        });
        let match_video_url = r"https://cdn\.example\.test/show/ep1\.m3u8\?token=[0-9]+&x=[0-9]+";
        let arguments = resolve_arguments(json!({
            "searchUrl": format!("{base}/search?q={{keyword}}"),
            "matchVideo": {
                "enableNestedUrl": false,
                "matchVideoUrl": match_video_url,
                "cookies": "",
                "addHeadersToVideo": {
                    "referer": "",
                    "userAgent": "Legacy-UA/2.0",
                },
            },
        }));
        let episode_url = format!("{base}/episode-no-group");
        let target = resolve_stream(&arguments, &stream_at(&episode_url)).expect("应解析出视频");
        episode_mock.assert_calls(1);
        assert_eq!(
            target.url,
            "https://cdn.example.test/show/ep1.m3u8?token=1&x=2"
        );
        assert_eq!(
            target.headers,
            vec![("User-Agent".to_owned(), "Legacy-UA/2.0".to_owned())]
        );
    }

    #[test]
    fn loads_nested_player_page_to_find_video() {
        let server = MockServer::start();
        let base = server.base_url();
        let episode_mock = server.mock(|when, then| {
            when.method(GET).path("/episode-nested");
            then.status(200)
                .body(r#"<html><body><iframe src="/player?id=1"></iframe></body></html>"#);
        });
        let player_mock = server.mock(|when, then| {
            when.method(GET).path("/player").query_param("id", "1");
            then.status(200).body(
                r#"<html><body>
                <script>
                  var source = "https://media.example.test/movie/ep1.mp4?token=xyz";
                </script>
                </body></html>"#,
            );
        });
        let arguments = resolve_arguments(json!({
            "searchUrl": format!("{base}/search?q={{keyword}}"),
            "matchVideo": {
                "enableNestedUrl": true,
                "matchNestedUrl": "player\\?id=1$",
                "matchVideoUrl": r"https://media\.example\.test/movie/[A-Za-z0-9/_-]+\.mp4\?[A-Za-z0-9=]+",
                "cookies": "",
                "addHeadersToVideo": {"userAgent": "Nested-UA/3.0"},
            },
        }));
        let episode_url = format!("{base}/episode-nested");
        let target = resolve_stream(&arguments, &stream_at(&episode_url)).expect("应解析嵌套页面");
        episode_mock.assert_calls(1);
        player_mock.assert_calls(1);
        assert_eq!(
            target.url,
            "https://media.example.test/movie/ep1.mp4?token=xyz"
        );
        assert_eq!(
            target.headers,
            vec![("User-Agent".to_owned(), "Nested-UA/3.0".to_owned())]
        );
    }

    #[test]
    fn supports_lookaround_video_regex_and_script_escaped_urls() {
        let server = MockServer::start();
        let base = server.base_url();
        let episode_mock = server.mock(|when, then| {
            when.method(GET).path("/episode-escaped");
            then.status(200).body(
                r#"<html><body>
                <script>
                  var player_aaaa={"flag":"play","encrypt":0,"url":"https:\/\/media.example.test\/20231028\/abc\/index.m3u8","from":"modum3u8"};
                </script>
                </body></html>"#,
            );
        });
        // 与真实 Animeko 订阅源一致：包含 Rust regex 不支持的负向前瞻。
        let match_video_url = r"(^http(s)?:\/\/(?!.*http(s)?:\/\/).+((\.mp4)|(\.mkv)|(m3u8)).*(\?.+)?)|(akamaized)|(bilivideo.com)";
        let arguments = resolve_arguments(json!({
            "searchUrl": format!("{base}/search?q={{keyword}}"),
            "matchVideo": {
                "enableNestedUrl": false,
                "matchVideoUrl": match_video_url,
                "cookies": "",
                "addHeadersToVideo": {"userAgent": "Play-UA/1.0"},
            },
        }));
        let episode_url = format!("{base}/episode-escaped");
        let target =
            resolve_stream(&arguments, &stream_at(&episode_url)).expect("应解析出转义直链");
        episode_mock.assert_calls(1);
        assert_eq!(
            target.url,
            "https://media.example.test/20231028/abc/index.m3u8"
        );
    }

    #[test]
    fn loads_iframe_player_without_nested_url_match() {
        let server = MockServer::start();
        let base = server.base_url();
        let episode_mock = server.mock(|when, then| {
            when.method(GET).path("/episode-iframe");
            then.status(200)
                .body(r#"<html><body><iframe src="/_player_x_/341003"></iframe></body></html>"#);
        });
        let player_mock = server.mock(|when, then| {
            when.method(GET).path("/_player_x_/341003");
            then.status(200).body(
                r#"<html><body>
                <video><source src="https://media.example.test/play/abc/index.m3u8" /></video>
                </body></html>"#,
            );
        });
        let arguments = resolve_arguments(json!({
            "searchUrl": format!("{base}/search?q={{keyword}}"),
            "matchVideo": {
                "enableNestedUrl": true,
                "matchNestedUrl": "^.+never-matches$",
                "matchVideoUrl": r"https://media\.example\.test/play/.+\.m3u8",
                "cookies": "",
            },
        }));
        let episode_url = format!("{base}/episode-iframe");
        let target =
            resolve_stream(&arguments, &stream_at(&episode_url)).expect("应跟随 iframe 解析");
        episode_mock.assert_calls(1);
        player_mock.assert_calls(1);
        assert_eq!(target.url, "https://media.example.test/play/abc/index.m3u8");
    }

    #[test]
    fn invalid_video_regex_reports_context() {
        let server = MockServer::start();
        let base = server.base_url();
        let episode_mock = server.mock(|when, then| {
            when.method(GET).path("/episode-invalid-regex");
            then.status(200).body("<html><body>page</body></html>");
        });
        let arguments = resolve_arguments(json!({
            "searchUrl": format!("{base}/search?q={{keyword}}"),
            "matchVideo": {
                "enableNestedUrl": false,
                "matchVideoUrl": "(unclosed",
            },
        }));
        let episode_url = format!("{base}/episode-invalid-regex");
        let error =
            resolve_stream(&arguments, &stream_at(&episode_url)).expect_err("无效正则应返回 Parse");
        episode_mock.assert_calls(1);
        match error {
            SourceError::Parse(message) => {
                assert!(message.contains("matchVideo.matchVideoUrl 无效"));
            }
            other => panic!("期望 Parse 错误，实际为 {other:?}"),
        }
    }

    #[test]
    fn keeps_full_candidate_url_when_regex_only_matches_substring() {
        let server = MockServer::start();
        let base = server.base_url();
        let episode_mock = server.mock(|when, then| {
            when.method(GET).path("/episode-substring");
            then.status(200).body(
                r#"<html><body>
                <script>var u = "https://cdn.akamaized.net/video/stream?id=1";</script>
                </body></html>"#,
            );
        });
        let arguments = resolve_arguments(json!({
            "searchUrl": format!("{base}/search?q={{keyword}}"),
            "matchVideo": {
                "enableNestedUrl": false,
                "matchVideoUrl": "(akamaized)",
                "cookies": "",
            },
        }));
        let episode_url = format!("{base}/episode-substring");
        let target =
            resolve_stream(&arguments, &stream_at(&episode_url)).expect("应匹配到完整 URL");
        episode_mock.assert_calls(1);
        assert_eq!(target.url, "https://cdn.akamaized.net/video/stream?id=1");
    }

    #[test]
    fn missing_video_url_returns_parse_error() {
        let server = MockServer::start();
        let base = server.base_url();
        let episode_mock = server.mock(|when, then| {
            when.method(GET).path("/empty-page");
            then.status(200)
                .body("<html><body><p>没有视频</p></body></html>");
        });
        let arguments = resolve_arguments(json!({
            "searchUrl": format!("{base}/search?q={{keyword}}"),
            "matchVideo": {
                "enableNestedUrl": true,
                "matchNestedUrl": "player",
                "matchVideoUrl": r"https://media\.example\.test/.+\.mp4",
            },
        }));
        let episode_url = format!("{base}/empty-page");
        let error = resolve_stream(&arguments, &stream_at(&episode_url))
            .expect_err("没有视频地址应返回 Parse");
        episode_mock.assert_calls(1);
        match error {
            SourceError::Parse(message) => {
                assert!(message.contains("没有在播放页找到视频地址"));
            }
            other => panic!("期望 Parse 错误，实际为 {other:?}"),
        }
    }
}
