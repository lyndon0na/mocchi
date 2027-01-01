//! Animeko `json-api` factory 搜索与播放前解析。

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use regex::Regex;
use serde::Deserialize;
use serde_json::Value;

use crate::jsonpath;
use crate::stream::{merge_headers, upsert_header};
use crate::subscription::AnimekoSource;
use crate::{
    Provider, Release, SearchOutcome, SourceError, SourceQuery, StreamRelease, StreamTarget,
};

const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const SEARCH_TIMEOUT: Duration = Duration::from_secs(120);

type Variables = HashMap<String, String>;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct JsonApiSourceArguments {
    search_config: JsonApiSearchConfig,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct JsonApiSearchConfig {
    base_url: String,
    headers: String,
    user_agent: String,
    request_interval: u64,
    search: JsonApiSearchStage,
    subject: JsonApiSubjectStage,
    play: JsonApiPlayStage,
    default_resolution: String,
    default_subtitle_language: String,
    auto_match: AutoMatchConfig,
}

impl Default for JsonApiSearchConfig {
    fn default() -> Self {
        Self {
            base_url: String::new(),
            headers: String::new(),
            user_agent: String::new(),
            request_interval: 1000,
            search: JsonApiSearchStage::default(),
            subject: JsonApiSubjectStage::default(),
            play: JsonApiPlayStage::default(),
            default_resolution: "1080P".to_owned(),
            default_subtitle_language: "CHS".to_owned(),
            auto_match: AutoMatchConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct AutoMatchConfig {
    enabled: bool,
    search_use_only_first_word: bool,
    search_remove_special: bool,
    search_use_subject_names_count: usize,
    prefer_shorter_name: bool,
    #[allow(dead_code)]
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

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct JsonApiRequestConfig {
    url: String,
    method: JsonApiHttpMethod,
    headers: String,
    body: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
enum JsonApiHttpMethod {
    #[default]
    #[serde(rename = "GET")]
    Get,
    #[serde(rename = "POST")]
    Post,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct JsonApiSearchStage {
    request: JsonApiRequestConfig,
    page_size: u32,
    select_items: String,
    select_name: String,
    select_id: String,
    select_aliases: String,
    subject_url_template: String,
}

impl Default for JsonApiSearchStage {
    fn default() -> Self {
        Self {
            request: JsonApiRequestConfig::default(),
            page_size: 20,
            select_items: "$[*]".to_owned(),
            select_name: "$.title".to_owned(),
            select_id: "$.id".to_owned(),
            select_aliases: String::new(),
            subject_url_template: String::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct JsonApiSubjectStage {
    request: JsonApiRequestConfig,
    episodes: JsonApiEpisodeFields,
    channel_format_id: String,
    channel_format_grouped: JsonApiChannelFormatGroupedConfig,
    channel_format_declared: JsonApiChannelFormatDeclaredConfig,
}

impl Default for JsonApiSubjectStage {
    fn default() -> Self {
        Self {
            request: JsonApiRequestConfig::default(),
            episodes: JsonApiEpisodeFields::default(),
            channel_format_id: "no-channel".to_owned(),
            channel_format_grouped: JsonApiChannelFormatGroupedConfig::default(),
            channel_format_declared: JsonApiChannelFormatDeclaredConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct JsonApiChannelFormatGroupedConfig {
    select_channels: String,
    select_channel_name: String,
}

impl Default for JsonApiChannelFormatGroupedConfig {
    fn default() -> Self {
        Self {
            select_channels: "$.lines[*]".to_owned(),
            select_channel_name: "$.name".to_owned(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct JsonApiChannelFormatDeclaredConfig {
    channels: Vec<JsonApiDeclaredChannel>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct JsonApiDeclaredChannel {
    name: String,
    #[serde(rename = "match")]
    match_value: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct JsonApiEpisodeFields {
    select_episodes: String,
    select_name: String,
    select_id: String,
    select_sort: String,
    select_type: String,
    type_mapping: String,
    match_episode_sort_from_name: String,
    name_template: String,
    episode_url_template: String,
    select_video_url: String,
}

impl Default for JsonApiEpisodeFields {
    fn default() -> Self {
        Self {
            select_episodes: "$[*]".to_owned(),
            select_name: "$.title".to_owned(),
            select_id: "$.id".to_owned(),
            select_sort: "$.episode_number".to_owned(),
            select_type: "$.kind".to_owned(),
            type_mapping: "main=MainStory\nsp=SP\nova=OVA\noad=OAD\nmovie=MainStory\nex=SP"
                .to_owned(),
            match_episode_sort_from_name: r"第\s*(?<ep>.+)\s*[话集]".to_owned(),
            name_template: "{sort} {name}".to_owned(),
            episode_url_template: String::new(),
            select_video_url: String::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct JsonApiPlayStage {
    request: JsonApiRequestConfig,
    select_candidates: String,
    select_candidate_channel: String,
    select_video_url: String,
    fallback_to_first_candidate: bool,
    referer: String,
    video_headers: String,
}

impl Default for JsonApiPlayStage {
    fn default() -> Self {
        Self {
            request: JsonApiRequestConfig::default(),
            select_candidates: String::new(),
            select_candidate_channel: String::new(),
            select_video_url: "$.url".to_owned(),
            fallback_to_first_candidate: true,
            referer: String::new(),
            video_headers: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Escaping {
    None,
    UrlComponent,
    JsonString,
}

#[derive(Debug)]
struct PreparedRequest {
    url: String,
    method: JsonApiHttpMethod,
    headers: Vec<(String, String)>,
    body: Option<String>,
    user_agent: String,
}

#[derive(Debug)]
struct JsonApiResponse {
    body: String,
}

#[derive(Debug, Clone)]
struct SubjectInfo {
    id: String,
    name: String,
    url: String,
    aliases: Vec<String>,
}

#[derive(Debug, Clone)]
struct ChannelInfo {
    name: Option<String>,
    match_value: Option<String>,
    episodes: Vec<EpisodeInfo>,
}

#[derive(Debug, Clone)]
struct EpisodeInfo {
    id: String,
    name: String,
    sort: Option<String>,
    sort_number: Option<f64>,
    url: String,
    channel: Option<String>,
    channel_match: Option<String>,
    video_url: Option<String>,
    is_main_story: bool,
}

#[derive(Debug, Clone)]
struct PlayParameters {
    id: String,
    url: String,
    name: String,
    subject_id: String,
    subject_url: String,
    subject_name: String,
    channel: Option<String>,
    channel_match: Option<String>,
}

impl PlayParameters {
    fn from_stream(stream: &StreamRelease) -> Result<Self, SourceError> {
        let id = token_string(&stream.token, &["episode_id", "episodeId", "id"]);
        if id.trim().is_empty() {
            return Err(parse_error("流媒体 token 缺少剧集 id"));
        }
        let channel_value = token_string(&stream.token, &["channel"]);
        let channel = (!channel_value.trim().is_empty()).then_some(channel_value);
        let channel_match_value = token_string(&stream.token, &["channel_match", "channelMatch"]);
        let channel_match = if !channel_match_value.trim().is_empty() {
            Some(channel_match_value)
        } else {
            channel.clone()
        };
        Ok(Self {
            id,
            url: token_string(&stream.token, &["episode_url", "episodeUrl", "url"]),
            name: token_string(&stream.token, &["episode_name", "episodeName", "name"]),
            subject_id: token_string(&stream.token, &["subject_id", "subjectId"]),
            subject_url: token_string(&stream.token, &["subject_url", "subjectUrl"]),
            subject_name: token_string(&stream.token, &["subject_name", "subjectName"]),
            channel,
            channel_match,
        })
    }

    fn variables(&self) -> Variables {
        let mut variables = Variables::new();
        variables.insert("id".to_owned(), self.id.clone());
        variables.insert("url".to_owned(), self.url.clone());
        variables.insert("name".to_owned(), self.name.clone());
        variables.insert("subjectId".to_owned(), self.subject_id.clone());
        variables.insert("subjectUrl".to_owned(), self.subject_url.clone());
        variables.insert("subjectName".to_owned(), self.subject_name.clone());
        if let Some(channel) = &self.channel {
            variables.insert("channel".to_owned(), channel.clone());
        }
        if let Some(channel_match) = &self.channel_match {
            variables.insert("channelMatch".to_owned(), channel_match.clone());
        }
        variables
    }

    fn subject(&self) -> SubjectInfo {
        SubjectInfo {
            id: self.subject_id.clone(),
            name: self.subject_name.clone(),
            url: self.subject_url.clone(),
            aliases: Vec::new(),
        }
    }
}

struct JsonApiProvider {
    source_ref: String,
    name: String,
    icon_url: String,
    arguments: JsonApiSourceArguments,
    last_request: Mutex<Option<Instant>>,
    agent: ureq::Agent,
}

struct SearchContext<'a> {
    agent: &'a ureq::Agent,
    source_ref: &'a str,
    source_name: &'a str,
    icon_url: &'a str,
    config: &'a JsonApiSearchConfig,
    last_request: &'a Mutex<Option<Instant>>,
}

pub fn build_provider(
    source_ref: &str,
    source: &AnimekoSource,
) -> Result<Box<dyn Provider>, SourceError> {
    if source.version > 1 {
        let version = source.version;
        return Err(parse_error(format!(
            "数据源版本 {version} 高于当前支持的版本 1，请更新客户端"
        )));
    }
    let arguments: JsonApiSourceArguments = serde_json::from_value(source.arguments.clone())
        .map_err(|error| parse_error(format!("配置解析失败：{error}")))?;
    validate_config(&arguments.search_config)?;
    Ok(Box::new(JsonApiProvider {
        source_ref: source_ref.to_owned(),
        name: source.name().to_owned(),
        icon_url: source.icon_url().to_owned(),
        arguments,
        last_request: Mutex::new(None),
        agent: build_agent(),
    }))
}

pub fn resolve_stream(
    arguments: &serde_json::Value,
    stream: &StreamRelease,
) -> Result<StreamTarget, SourceError> {
    if !stream.url.trim().is_empty() {
        return Ok(StreamTarget {
            url: stream.url.clone(),
            headers: stream.headers.clone(),
        });
    }
    let parsed: JsonApiSourceArguments = serde_json::from_value(arguments.clone())
        .map_err(|error| parse_error(format!("配置解析失败：{error}")))?;
    let config = &parsed.search_config;
    validate_config(config)?;
    let parameters = PlayParameters::from_stream(stream)?;
    let agent = build_agent();
    let last_request = Mutex::new(None);

    if !config.subject.episodes.select_video_url.trim().is_empty() {
        if let Some(url) = resolve_from_episode_list(&agent, config, &last_request, &parameters)? {
            return Ok(StreamTarget {
                url,
                headers: video_headers(config, &parameters.variables()),
            });
        }
    }

    if config.play.request.url.trim().is_empty() {
        return Err(parse_error(
            "剧集列表没有当前视频地址，且未配置播放阶段请求",
        ));
    }
    let variables = parameters.variables();
    let Some(json) = request_json(
        &agent,
        config,
        &config.play.request,
        &variables,
        &last_request,
        None,
    )?
    else {
        return Err(parse_error("播放阶段返回 404，没有视频地址"));
    };
    let url = select_video_candidate(&json, &config.play, parameters.channel_match.as_deref())?;
    Ok(StreamTarget {
        url,
        headers: video_headers(config, &variables),
    })
}

impl Provider for JsonApiProvider {
    fn search(&self, query: &SourceQuery) -> Result<SearchOutcome, SourceError> {
        self.search_with_deadline(query, Instant::now() + SEARCH_TIMEOUT)
    }

    fn search_with_deadline(
        &self,
        query: &SourceQuery,
        deadline: Instant,
    ) -> Result<SearchOutcome, SourceError> {
        let context = SearchContext {
            agent: &self.agent,
            source_ref: &self.source_ref,
            source_name: &self.name,
            icon_url: &self.icon_url,
            config: &self.arguments.search_config,
            last_request: &self.last_request,
        };
        context.search(query, deadline)
    }

    fn magnet(&self, _release: &Release) -> Result<String, SourceError> {
        Err(parse_error("流媒体数据源不提供磁力链接"))
    }
}

impl SearchContext<'_> {
    fn search(&self, query: &SourceQuery, deadline: Instant) -> Result<SearchOutcome, SourceError> {
        let auto_match = &self.config.auto_match;
        if !auto_match.enabled {
            return Ok(SearchOutcome {
                releases: Vec::new(),
                note: Some("该数据源已关闭自动匹配".to_owned()),
            });
        }
        let keywords = keywords_for(query, auto_match);
        if keywords.is_empty() {
            return Ok(SearchOutcome {
                releases: Vec::new(),
                note: Some("没有可用于搜索的标题".to_owned()),
            });
        }
        let season = crate::title::query_season(query.titles.iter().map(String::as_str));

        let mut first_error = None;
        let mut any_success = false;
        for keyword in keywords {
            if deadline.saturating_duration_since(Instant::now()).is_zero() {
                return Err(SourceError::Timeout);
            }
            match self.search_keyword(&keyword, query, season, deadline) {
                Ok(releases) => {
                    any_success = true;
                    if !releases.is_empty() {
                        return Ok(SearchOutcome {
                            releases,
                            note: None,
                        });
                    }
                }
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
            }
        }

        if any_success {
            Ok(SearchOutcome {
                releases: Vec::new(),
                note: Some("没有找到匹配的流媒体资源".to_owned()),
            })
        } else {
            Err(first_error.unwrap_or_else(|| parse_error("搜索没有返回结果")))
        }
    }

    fn search_keyword(
        &self,
        keyword: &str,
        query: &SourceQuery,
        season: Option<u32>,
        deadline: Instant,
    ) -> Result<Vec<Release>, SourceError> {
        let mut subjects = fetch_search_subjects(
            self.agent,
            self.config,
            self.last_request,
            keyword,
            deadline,
        )?;
        if self.config.auto_match.prefer_shorter_name {
            subjects.sort_by_key(|subject| subject.name.chars().count());
        }

        let mut matched_subjects: Vec<(u8, SubjectInfo, String)> = Vec::new();
        for subject in subjects {
            let Some((rank, matched_name)) =
                matching_subject_name(&subject, &query.titles, season, query.episode_offset)
            else {
                continue;
            };
            matched_subjects.push((rank, subject, matched_name));
        }
        let Some(best_rank) = matched_subjects.iter().map(|(rank, _, _)| *rank).max() else {
            return Ok(Vec::new());
        };
        matched_subjects.retain(|(rank, _, _)| *rank == best_rank);

        let requested_episodes = query.episodes();
        let mut releases = Vec::new();
        let mut seen = HashSet::new();
        for (_, mut subject, matched_name) in matched_subjects {
            subject.name = matched_name;
            let channels = match fetch_channels(
                self.agent,
                self.config,
                self.last_request,
                &subject,
                deadline,
            ) {
                Ok(channels) => channels,
                Err(SourceError::Http { status: 404 }) => continue,
                Err(error) => return Err(error),
            };
            for channel in channels {
                for episode in &channel.episodes {
                    let Some(release_episode) =
                        matching_release_episode(episode, &requested_episodes)
                    else {
                        continue;
                    };
                    let dedupe_key = format!(
                        "{}\u{0}{}\u{0}{}",
                        subject.id,
                        channel.name.as_deref().unwrap_or_default(),
                        episode.id
                    );
                    if !seen.insert(dedupe_key) {
                        continue;
                    }
                    releases.push(make_release(
                        self,
                        &subject,
                        &channel,
                        episode,
                        release_episode,
                    ));
                }
            }
        }
        Ok(releases)
    }
}

fn build_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into()
}

fn parse_error(message: impl Into<String>) -> SourceError {
    let message: String = message.into();
    SourceError::Parse(format!("json-api 配置或响应无效：{message}"))
}

fn validate_config(config: &JsonApiSearchConfig) -> Result<(), SourceError> {
    config.search.validate()?;
    validate_request(&config.subject.request)?;
    config.subject.episodes.validate()?;
    config.subject.validate_channels()?;
    if config.play.request.url.trim().is_empty()
        && config.subject.episodes.select_video_url.trim().is_empty()
    {
        return Err(parse_error(
            "播放阶段未配置请求地址，剧集列表也没有视频地址",
        ));
    }
    if !config.play.request.url.trim().is_empty() {
        config.play.validate()?;
    }
    Ok(())
}

impl JsonApiSearchStage {
    fn validate(&self) -> Result<(), SourceError> {
        validate_request(&self.request)?;
        if self.page_size == 0 {
            return Err(parse_error("search.pageSize 必须大于 0"));
        }
        validate_path("search.selectItems", &self.select_items)?;
        validate_path("search.selectName", &self.select_name)?;
        validate_path("search.selectId", &self.select_id)?;
        if !template_has_variable(&self.subject_url_template, "id") {
            return Err(parse_error("search.subjectUrlTemplate 必须包含 {id}"));
        }
        Ok(())
    }
}

impl JsonApiSubjectStage {
    fn validate_channels(&self) -> Result<(), SourceError> {
        match self.channel_format_id.trim() {
            "no-channel" => Ok(()),
            "grouped" => {
                validate_path(
                    "subject.channelFormatGrouped.selectChannels",
                    &self.channel_format_grouped.select_channels,
                )?;
                validate_path(
                    "subject.channelFormatGrouped.selectChannelName",
                    &self.channel_format_grouped.select_channel_name,
                )
            }
            "declared" => {
                if self.channel_format_declared.channels.is_empty() {
                    return Err(parse_error("declared 线路格式至少需要一条线路"));
                }
                let mut names = HashSet::new();
                for channel in &self.channel_format_declared.channels {
                    let name = channel.name.trim();
                    if name.is_empty() {
                        return Err(parse_error("declared 线路名称不能为空"));
                    }
                    if !names.insert(name) {
                        return Err(parse_error(format!("declared 线路名称重复：{name}")));
                    }
                }
                Ok(())
            }
            other => Err(parse_error(format!("不支持的线路格式：{other}"))),
        }
    }
}

impl JsonApiEpisodeFields {
    fn validate(&self) -> Result<(), SourceError> {
        validate_path("subject.episodes.selectEpisodes", &self.select_episodes)?;
        validate_path("subject.episodes.selectName", &self.select_name)?;
        validate_path("subject.episodes.selectId", &self.select_id)?;
        if !template_has_variable(&self.episode_url_template, "id") {
            return Err(parse_error("episodeUrlTemplate 必须包含 {id}"));
        }
        if !self.match_episode_sort_from_name.trim().is_empty() {
            Regex::new(&self.match_episode_sort_from_name).map_err(|error| {
                parse_error(format!("matchEpisodeSortFromName 正则无效：{error}"))
            })?;
        }
        Ok(())
    }
}

impl JsonApiPlayStage {
    fn validate(&self) -> Result<(), SourceError> {
        validate_request(&self.request)?;
        validate_path("play.selectVideoUrl", &self.select_video_url)?;
        Ok(())
    }
}

fn validate_request(request: &JsonApiRequestConfig) -> Result<(), SourceError> {
    if request.url.trim().is_empty() {
        return Err(parse_error("请求地址模板为空"));
    }
    Ok(())
}

fn validate_path(name: &str, path: &str) -> Result<(), SourceError> {
    if path.trim().is_empty() {
        return Err(parse_error(format!("{name} 不能为空")));
    }
    Ok(())
}

fn fetch_search_subjects(
    agent: &ureq::Agent,
    config: &JsonApiSearchConfig,
    last_request: &Mutex<Option<Instant>>,
    keyword: &str,
    deadline: Instant,
) -> Result<Vec<SubjectInfo>, SourceError> {
    let variables = search_variables(keyword, &config.search);
    let Some(json) = request_json(
        agent,
        config,
        &config.search.request,
        &variables,
        last_request,
        Some(deadline),
    )?
    else {
        return Ok(Vec::new());
    };
    parse_subjects(&json, &config.search)
}

fn fetch_channels(
    agent: &ureq::Agent,
    config: &JsonApiSearchConfig,
    last_request: &Mutex<Option<Instant>>,
    subject: &SubjectInfo,
    deadline: Instant,
) -> Result<Vec<ChannelInfo>, SourceError> {
    let variables = subject_variables(subject);
    let Some(json) = request_json(
        agent,
        config,
        &config.subject.request,
        &variables,
        last_request,
        Some(deadline),
    )?
    else {
        return Ok(Vec::new());
    };
    parse_channels(&json, &config.subject, subject)
}

fn request_json(
    agent: &ureq::Agent,
    config: &JsonApiSearchConfig,
    request: &JsonApiRequestConfig,
    variables: &Variables,
    last_request: &Mutex<Option<Instant>>,
    deadline: Option<Instant>,
) -> Result<Option<Value>, SourceError> {
    let prepared = prepare_request(config, request, variables)?;
    wait_for_interval(
        last_request,
        Duration::from_millis(config.request_interval),
        deadline,
    )?;
    let timeout = request_timeout(deadline)?;
    let Some(response) = execute_prepared(agent, &prepared, timeout)? else {
        return Ok(None);
    };
    let json = serde_json::from_str(&response.body)
        .map_err(|error| parse_error(format!("响应不是合法 JSON：{error}")))?;
    Ok(Some(json))
}

fn prepare_request(
    config: &JsonApiSearchConfig,
    request: &JsonApiRequestConfig,
    variables: &Variables,
) -> Result<PreparedRequest, SourceError> {
    if request.url.trim().is_empty() {
        return Err(parse_error("请求地址模板为空"));
    }
    let substituted = substitute(request.url.trim(), variables, Escaping::UrlComponent);
    let url = resolve_request_url(&config.base_url, &substituted)?;
    let mut headers = Vec::new();
    merge_headers(&mut headers, &parse_header_lines(&config.headers));
    merge_headers(&mut headers, &parse_header_lines(&request.headers));
    for (_, value) in &mut headers {
        *value = substitute(value, variables, Escaping::None);
    }
    headers.retain(|(name, _)| !name.eq_ignore_ascii_case("user-agent"));

    let mut body = None;
    if request.method == JsonApiHttpMethod::Post && !request.body.trim().is_empty() {
        let rendered = substitute(&request.body, variables, Escaping::JsonString);
        let has_content_type = headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-type"));
        let content_type_is_json = !has_content_type
            || headers.iter().any(|(name, value)| {
                name.eq_ignore_ascii_case("content-type")
                    && value.to_ascii_lowercase().contains("json")
            });
        if content_type_is_json && serde_json::from_str::<Value>(&rendered).is_err() {
            return Err(parse_error("请求体模板代入后不是合法 JSON"));
        }
        if !has_content_type {
            headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
        }
        body = Some(rendered);
    }

    let user_agent = if config.user_agent.trim().is_empty() {
        DEFAULT_USER_AGENT.to_owned()
    } else {
        config.user_agent.trim().to_owned()
    };
    Ok(PreparedRequest {
        url,
        method: request.method,
        headers,
        body,
        user_agent,
    })
}

fn execute_prepared(
    agent: &ureq::Agent,
    prepared: &PreparedRequest,
    timeout: Duration,
) -> Result<Option<JsonApiResponse>, SourceError> {
    let response = match prepared.method {
        JsonApiHttpMethod::Get => {
            let mut request = agent.get(prepared.url.as_str());
            for (name, value) in &prepared.headers {
                request = request.header(name.as_str(), value.as_str());
            }
            request = request.header("User-Agent", prepared.user_agent.as_str());
            request
                .config()
                .timeout_global(Some(timeout))
                .build()
                .call()
        }
        JsonApiHttpMethod::Post => {
            let mut request = agent.post(prepared.url.as_str());
            for (name, value) in &prepared.headers {
                request = request.header(name.as_str(), value.as_str());
            }
            request = request.header("User-Agent", prepared.user_agent.as_str());
            let request = request.config().timeout_global(Some(timeout)).build();
            match prepared.body.as_deref() {
                Some(body) => request.send(body),
                None => request.send_empty(),
            }
        }
    };
    let mut response = response.map_err(map_transport_error)?;
    let status = response.status().as_u16();
    if status == 404 {
        return Ok(None);
    }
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
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|error| SourceError::Network(error.to_string()))?;
    Ok(Some(JsonApiResponse { body }))
}

fn map_transport_error(error: ureq::Error) -> SourceError {
    match error {
        ureq::Error::Timeout(_) => SourceError::Timeout,
        other => SourceError::Network(other.to_string()),
    }
}

fn request_timeout(deadline: Option<Instant>) -> Result<Duration, SourceError> {
    match deadline {
        Some(deadline) => {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                Err(SourceError::Timeout)
            } else {
                Ok(REQUEST_TIMEOUT.min(remaining))
            }
        }
        None => Ok(REQUEST_TIMEOUT),
    }
}

fn wait_for_interval(
    last_request: &Mutex<Option<Instant>>,
    interval: Duration,
    deadline: Option<Instant>,
) -> Result<(), SourceError> {
    if !interval.is_zero() {
        let now = Instant::now();
        let wait = {
            let last = last_request
                .lock()
                .map_err(|_| SourceError::Network("请求节流状态不可用".to_owned()))?;
            match *last {
                Some(previous) => previous
                    .checked_add(interval)
                    .map(|next| next.saturating_duration_since(now))
                    .unwrap_or_default(),
                None => Duration::ZERO,
            }
        };
        if !wait.is_zero() {
            if let Some(deadline) = deadline {
                if deadline.saturating_duration_since(Instant::now()) <= wait {
                    return Err(SourceError::Timeout);
                }
            }
            thread::sleep(wait);
        }
    }
    let mut last = last_request
        .lock()
        .map_err(|_| SourceError::Network("请求节流状态不可用".to_owned()))?;
    *last = Some(Instant::now());
    Ok(())
}

fn resolve_request_url(base_url: &str, substituted: &str) -> Result<String, SourceError> {
    let trimmed = substituted.trim();
    if trimmed.is_empty() {
        return Err(parse_error("请求地址为空"));
    }
    let resolved = if is_absolute_http_url(trimmed) {
        trimmed.to_owned()
    } else {
        let base = base_url.trim();
        if base.is_empty() {
            return Err(parse_error("请求地址是相对地址，但 baseUrl 为空"));
        }
        format!(
            "{}/{}",
            base.trim_end_matches('/'),
            trimmed.trim_start_matches('/')
        )
    };
    if is_absolute_http_url(&resolved) {
        Ok(resolved)
    } else {
        Err(parse_error("请求地址必须是 http 或 https 地址"))
    }
}

fn is_absolute_http_url(url: &str) -> bool {
    url::Url::parse(url.trim())
        .ok()
        .is_some_and(|parsed| matches!(parsed.scheme(), "http" | "https") && parsed.has_host())
}

/// 把订阅配置里的网页地址模板解析成绝对 http(s) 地址；无效时丢弃，
/// 避免把规则里异常的值直接交给界面打开。
fn resolve_page_url(base_url: &str, raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if is_absolute_http_url(trimmed) {
        return trimmed.to_owned();
    }
    resolve_request_url(base_url, trimmed)
        .ok()
        .filter(|url| is_absolute_http_url(url))
        .unwrap_or_default()
}

fn template_regex() -> &'static Regex {
    static TEMPLATE: OnceLock<Regex> = OnceLock::new();
    TEMPLATE.get_or_init(|| {
        Regex::new(r"\{([A-Za-z_][A-Za-z0-9_]*)\}").expect("模板变量正则是静态有效的")
    })
}

fn substitute(template: &str, variables: &Variables, escaping: Escaping) -> String {
    if !template.contains('{') {
        return template.to_owned();
    }
    template_regex()
        .replace_all(template, |captures: &regex::Captures<'_>| {
            let name = &captures[1];
            let Some(value) = variables.get(name) else {
                return captures[0].to_owned();
            };
            match escaping {
                Escaping::None => value.clone(),
                Escaping::UrlComponent => encode_url_component(value),
                Escaping::JsonString => escape_json_string(value),
            }
        })
        .into_owned()
}

fn template_has_variable(template: &str, wanted: &str) -> bool {
    template_regex().captures_iter(template).any(|captures| {
        captures
            .get(1)
            .is_some_and(|matched| matched.as_str() == wanted)
    })
}

fn encode_url_component(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(*byte as char);
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

fn escape_json_string(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            '\u{0008}' => escaped.push_str("\\b"),
            '\u{000c}' => escaped.push_str("\\f"),
            character if character < ' ' => {
                let _ = write!(escaped, "\\u{:04x}", u32::from(character));
            }
            character => escaped.push(character),
        }
    }
    escaped
}

fn parse_header_lines(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            let name = name.trim();
            if name.is_empty() {
                return None;
            }
            Some((name.to_owned(), value.trim().to_owned()))
        })
        .collect()
}

fn search_variables(keyword: &str, stage: &JsonApiSearchStage) -> Variables {
    let mut variables = Variables::new();
    variables.insert("keyword".to_owned(), keyword.to_owned());
    variables.insert("page".to_owned(), "1".to_owned());
    variables.insert("pageSize".to_owned(), stage.page_size.to_string());
    variables
}

fn subject_variables(subject: &SubjectInfo) -> Variables {
    let mut variables = Variables::new();
    variables.insert("id".to_owned(), subject.id.clone());
    variables.insert("url".to_owned(), subject.url.clone());
    variables.insert("name".to_owned(), subject.name.clone());
    variables
}

fn parse_subjects(
    json: &Value,
    stage: &JsonApiSearchStage,
) -> Result<Vec<SubjectInfo>, SourceError> {
    let mut subjects = Vec::new();
    for item in json_path_items(json, stage.select_items.trim()) {
        let Some(id) = select_scalar(item, stage.select_id.trim())
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
        else {
            continue;
        };
        let Some(name) = select_scalar(item, stage.select_name.trim())
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
        else {
            continue;
        };
        let mut aliases = Vec::new();
        if !stage.select_aliases.trim().is_empty() {
            for value in json_path_items(item, stage.select_aliases.trim()) {
                let Some(alias) = scalar_string(value) else {
                    continue;
                };
                let alias = alias.trim().to_owned();
                if !alias.is_empty() && alias != name && !aliases.contains(&alias) {
                    aliases.push(alias);
                }
            }
        }
        let mut variables = Variables::new();
        variables.insert("id".to_owned(), id.clone());
        let url = substitute(&stage.subject_url_template, &variables, Escaping::None);
        subjects.push(SubjectInfo {
            id,
            name,
            url,
            aliases,
        });
    }
    Ok(subjects)
}

fn parse_channels(
    json: &Value,
    stage: &JsonApiSubjectStage,
    subject: &SubjectInfo,
) -> Result<Vec<ChannelInfo>, SourceError> {
    stage.episodes.validate()?;
    stage.validate_channels()?;
    let sort_regex = compile_sort_regex(&stage.episodes)?;
    match stage.channel_format_id.trim() {
        "no-channel" => {
            let episodes = parse_episodes(
                json,
                &stage.episodes,
                subject,
                None,
                None,
                sort_regex.as_ref(),
            )?;
            Ok(vec![ChannelInfo {
                name: None,
                match_value: None,
                episodes,
            }])
        }
        "grouped" => {
            let config = &stage.channel_format_grouped;
            let mut channels = Vec::new();
            for channel_json in json_path_items(json, config.select_channels.trim()) {
                let Some(name) = select_scalar(channel_json, config.select_channel_name.trim())
                    .map(|value| value.trim().to_owned())
                    .filter(|value| !value.is_empty())
                else {
                    continue;
                };
                let episodes = parse_episodes(
                    channel_json,
                    &stage.episodes,
                    subject,
                    Some(&name),
                    Some(&name),
                    sort_regex.as_ref(),
                )?;
                channels.push(ChannelInfo {
                    name: Some(name.clone()),
                    match_value: Some(name),
                    episodes,
                });
            }
            Ok(channels)
        }
        "declared" => {
            let mut channels = Vec::new();
            for declared in &stage.channel_format_declared.channels {
                let name = declared.name.trim().to_owned();
                let match_value = if declared.match_value.trim().is_empty() {
                    name.clone()
                } else {
                    declared.match_value.trim().to_owned()
                };
                let episodes = parse_episodes(
                    json,
                    &stage.episodes,
                    subject,
                    Some(&name),
                    Some(&match_value),
                    sort_regex.as_ref(),
                )?;
                channels.push(ChannelInfo {
                    name: Some(name),
                    match_value: Some(match_value),
                    episodes,
                });
            }
            Ok(channels)
        }
        other => Err(parse_error(format!("不支持的线路格式：{other}"))),
    }
}

fn compile_sort_regex(fields: &JsonApiEpisodeFields) -> Result<Option<Regex>, SourceError> {
    if fields.match_episode_sort_from_name.trim().is_empty() {
        return Ok(None);
    }
    Regex::new(&fields.match_episode_sort_from_name)
        .map(Some)
        .map_err(|error| parse_error(format!("matchEpisodeSortFromName 正则无效：{error}")))
}

fn parse_episodes(
    root: &Value,
    fields: &JsonApiEpisodeFields,
    subject: &SubjectInfo,
    channel_name: Option<&str>,
    channel_match: Option<&str>,
    sort_regex: Option<&Regex>,
) -> Result<Vec<EpisodeInfo>, SourceError> {
    let type_mapping = parse_type_mapping(&fields.type_mapping);
    let mut seen_names = HashSet::new();
    let mut episodes = Vec::new();
    for item in json_path_items(root, fields.select_episodes.trim()) {
        let Some(id) = select_scalar(item, fields.select_id.trim())
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
        else {
            continue;
        };
        let raw_name = select_scalar(item, fields.select_name.trim())
            .map(|value| value.trim().to_owned())
            .unwrap_or_default();
        let is_main_story = if fields.select_type.trim().is_empty() {
            true
        } else {
            match select_scalar(item, fields.select_type.trim())
                .map(|value| value.trim().to_lowercase())
                .filter(|value| !value.is_empty())
            {
                Some(raw_type) => type_mapping
                    .get(&raw_type)
                    .is_none_or(|mapped| mapped.eq_ignore_ascii_case("MainStory")),
                None => true,
            }
        };
        let selected_sort = if fields.select_sort.trim().is_empty() {
            None
        } else {
            select_scalar(item, fields.select_sort.trim())
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        let sort = selected_sort.or_else(|| parse_sort_from_name(sort_regex, &raw_name));
        let sort_number = sort.as_deref().and_then(parse_sort_number);
        let rendered_name = if fields.name_template.trim().is_empty() {
            raw_name.clone()
        } else {
            let mut variables = Variables::new();
            variables.insert("name".to_owned(), raw_name.clone());
            variables.insert("sort".to_owned(), sort.clone().unwrap_or_default());
            variables.insert("id".to_owned(), id.clone());
            substitute(&fields.name_template, &variables, Escaping::None)
                .trim()
                .to_owned()
        };
        let base_name = if rendered_name.is_empty() {
            id.clone()
        } else {
            rendered_name
        };
        let name = if seen_names.insert(base_name.clone()) {
            base_name
        } else {
            let mut candidate = format!("{base_name} ({id})");
            let mut suffix = 2;
            while !seen_names.insert(candidate.clone()) {
                candidate = format!("{base_name} ({id}-{suffix})");
                suffix += 1;
            }
            candidate
        };
        let mut episode_variables = Variables::new();
        episode_variables.insert("id".to_owned(), id.clone());
        episode_variables.insert("subjectId".to_owned(), subject.id.clone());
        let url = substitute(
            &fields.episode_url_template,
            &episode_variables,
            Escaping::None,
        );
        let video_url = if fields.select_video_url.trim().is_empty() {
            None
        } else {
            select_scalar(item, fields.select_video_url.trim())
                .map(|value| value.trim().to_owned())
                .filter(|value| is_absolute_http_url(value))
        };
        episodes.push(EpisodeInfo {
            id,
            name,
            sort,
            sort_number,
            url,
            channel: channel_name.map(str::to_owned),
            channel_match: channel_match.map(str::to_owned),
            video_url,
            is_main_story,
        });
    }
    Ok(episodes)
}

fn parse_type_mapping(text: &str) -> HashMap<String, String> {
    let mut mapping = HashMap::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_lowercase();
        let value = value.trim();
        if !key.is_empty() && !value.is_empty() {
            mapping.insert(key, value.to_owned());
        }
    }
    mapping
}

fn parse_sort_from_name(regex: Option<&Regex>, raw_name: &str) -> Option<String> {
    if raw_name.is_empty() {
        return None;
    }
    let Some(regex) = regex else {
        return Some(raw_name.to_owned());
    };
    let captures = regex.captures(raw_name)?;
    let matched = captures
        .name("ep")
        .or_else(|| captures.get(0))?
        .as_str()
        .trim();
    if matched.is_empty() {
        None
    } else {
        Some(matched.to_owned())
    }
}

fn numeric_regex() -> &'static Regex {
    static NUMBER: OnceLock<Regex> = OnceLock::new();
    NUMBER.get_or_init(|| Regex::new(r"\d+(?:\.\d+)?").expect("数字正则是静态有效的"))
}

fn parse_sort_number(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if let Ok(number) = trimmed.parse::<f64>() {
        if number.is_finite() && number >= 0.0 {
            return Some(number);
        }
    }
    numeric_regex()
        .find(trimmed)
        .and_then(|matched| matched.as_str().parse::<f64>().ok())
        .filter(|number| number.is_finite() && *number >= 0.0)
}

fn exact_u32(number: f64) -> Option<u32> {
    if number.is_finite()
        && number >= 0.0
        && number.fract().abs() < f64::EPSILON
        && number <= f64::from(u32::MAX)
    {
        Some(number as u32)
    } else {
        None
    }
}

fn matching_release_episode(episode: &EpisodeInfo, requested: &[u32]) -> Option<u32> {
    if !episode.is_main_story {
        return None;
    }
    let site_episode = episode.sort_number.and_then(exact_u32);
    if requested.is_empty() {
        return site_episode;
    }
    let matched_target = requested.iter().copied().find(|target| {
        episode
            .sort_number
            .is_some_and(|number| (number - f64::from(*target)).abs() < 1e-9)
    })?;
    Some(site_episode.unwrap_or(matched_target))
}

fn keywords_for(query: &SourceQuery, auto_match: &AutoMatchConfig) -> Vec<String> {
    let limit = auto_match.search_use_subject_names_count.max(1);
    let has_season = crate::title::query_season(query.titles.iter().map(String::as_str)).is_some();
    let mut seen = HashSet::new();
    let mut keywords = Vec::new();
    for title in query
        .titles
        .iter()
        .map(|title| title.trim())
        .filter(|title| !title.is_empty())
        .take(limit)
    {
        let keyword = search_keyword(
            title,
            auto_match.search_remove_special,
            auto_match.search_use_only_first_word,
        );
        if !keyword.is_empty() && seen.insert(keyword.to_lowercase()) {
            keywords.push(keyword);
        }
        if has_season {
            if let Some(base) = crate::title::base_title(title) {
                let keyword = search_keyword(
                    &base,
                    auto_match.search_remove_special,
                    auto_match.search_use_only_first_word,
                );
                if !keyword.is_empty() && seen.insert(keyword.to_lowercase()) {
                    keywords.push(keyword);
                }
            }
        }
    }
    keywords
}

fn search_keyword(title: &str, remove_special: bool, use_only_first_word: bool) -> String {
    if !remove_special {
        if use_only_first_word {
            return title
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_owned();
        }
        return title.trim().to_owned();
    }
    let cleaned: String = title
        .chars()
        .map(|character| {
            if character.is_alphanumeric() || character.is_whitespace() {
                character
            } else {
                ' '
            }
        })
        .collect();
    let mut words = cleaned.split_whitespace();
    if use_only_first_word {
        words.next().unwrap_or_default().to_owned()
    } else {
        words.collect::<Vec<_>>().join(" ")
    }
}

fn normalize_match_text(text: &str) -> String {
    let mut normalized = String::new();
    for character in text.chars() {
        if character.is_alphanumeric() {
            normalized.extend(character.to_lowercase());
        }
    }
    normalized
}

fn title_matches(candidate: &str, query_title: &str) -> bool {
    let candidate = normalize_match_text(candidate);
    let query_title = normalize_match_text(query_title);
    if candidate.is_empty() || query_title.is_empty() {
        return false;
    }
    candidate.contains(&query_title) || query_title.contains(&candidate)
}

fn matching_subject_name(
    subject: &SubjectInfo,
    query_titles: &[String],
    season: Option<u32>,
    episode_offset: u32,
) -> Option<(u8, String)> {
    let mut best: Option<(u8, String)> = None;
    for candidate in
        std::iter::once(subject.name.as_str()).chain(subject.aliases.iter().map(String::as_str))
    {
        if !query_titles
            .iter()
            .any(|title| title_matches(candidate, title.as_str()))
        {
            continue;
        }
        let Some(rank) = crate::title::season_rank(candidate, season, episode_offset) else {
            continue;
        };
        if best.as_ref().is_none_or(|(best_rank, _)| rank > *best_rank) {
            best = Some((rank, candidate.to_owned()));
        }
    }
    best
}

fn make_release(
    context: &SearchContext<'_>,
    subject: &SubjectInfo,
    channel: &ChannelInfo,
    episode: &EpisodeInfo,
    release_episode: u32,
) -> Release {
    let source_ref = context.source_ref;
    let source_name = context.source_name;
    let icon_url = context.icon_url;
    let config = context.config;
    let channel_name = episode
        .channel
        .clone()
        .or_else(|| channel.name.clone())
        .unwrap_or_default();
    let channel_match = episode
        .channel_match
        .clone()
        .or_else(|| channel.match_value.clone())
        .unwrap_or_default();
    let resolution = if config.default_resolution.trim().is_empty() {
        "1080P".to_owned()
    } else {
        config.default_resolution.trim().to_owned()
    };
    let languages = if config.default_subtitle_language.trim().is_empty() {
        Vec::new()
    } else {
        vec![config.default_subtitle_language.trim().to_owned()]
    };
    let subject_name = &subject.name;
    let episode_name = &episode.name;
    let title = format!("{subject_name} · {episode_name}");
    let token = serde_json::json!({
        "subject_id": subject.id,
        "subject_url": subject.url,
        "subject_name": subject.name,
        "episode_id": episode.id,
        "episode_name": episode.name,
        "episode_url": episode.url,
        "episode_sort": episode.sort.clone().unwrap_or_default(),
        "channel": channel_name,
        "channel_match": channel_match,
    });
    let subject_url = resolve_page_url(&config.base_url, &subject.url);
    let episode_url = resolve_page_url(&config.base_url, &episode.url);
    let stream = StreamRelease {
        source_ref: source_ref.to_owned(),
        factory_id: "json-api".to_owned(),
        token,
        channel: channel_name.clone(),
        icon_url: icon_url.to_owned(),
        subject_url,
        resolution,
        languages,
        url: String::new(),
        headers: Vec::new(),
    };
    let mut release = crate::stream::stream_release(
        source_name,
        &title,
        Some(release_episode),
        &channel_name,
        stream,
    );
    release.episode = Some(release_episode);
    release.source_episode = Some(release_episode);
    release.page_url = episode_url;
    release
}

fn resolve_from_episode_list(
    agent: &ureq::Agent,
    config: &JsonApiSearchConfig,
    last_request: &Mutex<Option<Instant>>,
    parameters: &PlayParameters,
) -> Result<Option<String>, SourceError> {
    if parameters.subject_id.trim().is_empty() {
        return Ok(None);
    }
    let subject = parameters.subject();
    let variables = subject_variables(&subject);
    let Some(json) = request_json(
        agent,
        config,
        &config.subject.request,
        &variables,
        last_request,
        None,
    )?
    else {
        return Ok(None);
    };
    let channels = parse_channels(&json, &config.subject, &subject)?;
    let channel = channels
        .iter()
        .find(|channel| channel.name.as_deref() == parameters.channel.as_deref());
    let episode = channel.and_then(|channel| {
        channel
            .episodes
            .iter()
            .find(|episode| episode.id.as_str() == parameters.id.as_str())
    });
    Ok(episode.and_then(|episode| episode.video_url.clone()))
}

#[derive(Debug)]
struct VideoCandidate {
    channel_match: Option<String>,
    url: String,
}

fn select_video_candidate(
    json: &Value,
    play: &JsonApiPlayStage,
    target_channel: Option<&str>,
) -> Result<String, SourceError> {
    play.validate()?;
    let candidates_path = play.select_candidates.trim();
    let video_path = play.select_video_url.trim();
    if candidates_path.is_empty() {
        let url = select_scalar(json, video_path)
            .map(|value| value.trim().to_owned())
            .filter(|value| is_absolute_http_url(value))
            .ok_or_else(|| parse_error("播放响应中没有有效的视频地址"))?;
        return Ok(url);
    }

    let channel_path = play.select_candidate_channel.trim();
    let mut candidates = Vec::new();
    for candidate in json_path_items(json, candidates_path) {
        let Some(url) = select_scalar(candidate, video_path)
            .map(|value| value.trim().to_owned())
            .filter(|value| is_absolute_http_url(value))
        else {
            continue;
        };
        let channel_match = if channel_path.is_empty() {
            None
        } else {
            select_scalar(candidate, channel_path)
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        candidates.push(VideoCandidate { channel_match, url });
    }
    let Some(first) = candidates.first() else {
        return Err(parse_error("播放响应中没有有效的视频候选"));
    };
    let target_channel = target_channel.filter(|channel| !channel.trim().is_empty());
    let Some(target_channel) = target_channel else {
        return Ok(first.url.clone());
    };
    if channel_path.is_empty() {
        return Ok(first.url.clone());
    }
    if let Some(matched) = candidates.iter().find(|candidate| {
        candidate
            .channel_match
            .as_deref()
            .is_some_and(|matched| matched.eq_ignore_ascii_case(target_channel))
    }) {
        return Ok(matched.url.clone());
    }
    if play.fallback_to_first_candidate {
        return Ok(first.url.clone());
    }
    Err(parse_error(format!(
        "没有匹配线路 {target_channel} 的播放候选"
    )))
}

fn video_headers(config: &JsonApiSearchConfig, variables: &Variables) -> Vec<(String, String)> {
    let mut headers = Vec::new();
    let user_agent = if config.user_agent.trim().is_empty() {
        DEFAULT_USER_AGENT
    } else {
        config.user_agent.trim()
    };
    upsert_header(&mut headers, "User-Agent", user_agent);
    if !config.play.referer.trim().is_empty() {
        upsert_header(&mut headers, "Referer", config.play.referer.trim());
    }
    for (name, template) in parse_header_lines(&config.play.video_headers) {
        let value = substitute(&template, variables, Escaping::None);
        if value
            .chars()
            .any(|character| character < ' ' || character == '\u{007f}')
        {
            continue;
        }
        upsert_header(&mut headers, &name, &value);
    }
    headers
}

fn token_string(token: &Value, keys: &[&str]) -> String {
    for key in keys {
        if let Some(value) = token.get(*key) {
            if let Some(text) = scalar_string(value) {
                if !text.trim().is_empty() {
                    return text;
                }
            }
        }
    }
    String::new()
}

fn json_path_items<'a>(root: &'a Value, path: &str) -> Vec<&'a Value> {
    let mut items = Vec::new();
    for value in jsonpath::select(root, path) {
        match value {
            Value::Null => {}
            Value::Array(values) => items.extend(values.iter()),
            other => items.push(other),
        }
    }
    items
}

fn select_scalar(root: &Value, path: &str) -> Option<String> {
    jsonpath::select(root, path)
        .into_iter()
        .find_map(scalar_string)
}

fn scalar_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Array(values) => values.first().and_then(scalar_string),
        Value::Object(map) => map.values().next().and_then(scalar_string),
        Value::Null => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use httpmock::prelude::*;
    use serde_json::json;

    fn fixture_arguments(base_url: &str) -> Value {
        json!({
            "name": "Synthetic Source",
            "searchConfig": {
                "baseUrl": base_url,
                "headers": "X-Api-Key: secret\nX-Client: fixture",
                "userAgent": "FixtureUA/1.0",
                "requestInterval": 0,
                "search": {
                    "request": {
                        "url": "/search",
                        "method": "POST",
                        "body": r#"{"keyword":"{keyword}","page":{page},"pageSize":{pageSize}}"#
                    },
                    "pageSize": 20,
                    "selectItems": "$.data[*]",
                    "selectName": "$.title",
                    "selectId": "$.id",
                    "selectAliases": "$.aliases",
                    "subjectUrlTemplate": "https://watch.example.test/subject/{id}"
                },
                "subject": {
                    "request": {
                        "url": "/subject",
                        "method": "POST",
                        "body": r#"{"subject_id":"{id}"}"#
                    },
                    "episodes": {
                        "selectEpisodes": "$.episodes[*]",
                        "selectName": "$.title",
                        "selectId": "$.id",
                        "selectSort": "$.sort",
                        "selectType": "$.kind",
                        "episodeUrlTemplate": "https://watch.example.test/episode/{id}",
                        "selectVideoUrl": ""
                    },
                    "channelFormatId": "grouped",
                    "channelFormatGrouped": {
                        "selectChannels": "$.channels[*]",
                        "selectChannelName": "$.name"
                    }
                },
                "play": {
                    "request": {
                        "url": "/play",
                        "method": "POST",
                        "body": r#"{"episode_id":"{id}"}"#
                    },
                    "selectCandidates": "$.candidates[*]",
                    "selectCandidateChannel": "$.source",
                    "selectVideoUrl": "$.url",
                    "fallbackToFirstCandidate": true,
                    "referer": "https://watch.example.test/",
                    "videoHeaders": "X-Play: {subjectId}-{id}"
                }
            }
        })
    }

    fn make_provider(arguments: &Value) -> Box<dyn Provider> {
        let source = AnimekoSource {
            id: "fixture".to_owned(),
            factory_id: "json-api".to_owned(),
            version: 1,
            arguments: arguments.clone(),
            tags: Vec::new(),
        };
        build_provider("sub:fixture:source", &source).expect("provider should build")
    }

    fn search_query(title: &str, episode: u32, alternate: Option<u32>) -> SourceQuery {
        SourceQuery {
            bgm_id: 0,
            episode: Some(episode),
            alternate_episode: alternate,
            episode_offset: 0,
            titles: vec![title.to_owned()],
        }
    }

    fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
        headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    #[test]
    fn renders_templates_merges_headers_and_validates_json_body() {
        let config = JsonApiSearchConfig {
            base_url: "https://api.example.test/v1/".to_owned(),
            headers: "X-Common: {keyword}\nUser-Agent: ignored\nContent-Type: application/json"
                .to_owned(),
            user_agent: "FixtureUA/1.0".to_owned(),
            ..JsonApiSearchConfig::default()
        };
        let request = JsonApiRequestConfig {
            url: "search/{keyword}?page={page}".to_owned(),
            method: JsonApiHttpMethod::Post,
            headers: "X-Common: stage-{keyword}\nX-Page: {page}".to_owned(),
            body: r#"{"keyword":"{keyword}","page":{page},"pageSize":{pageSize}}"#.to_owned(),
        };
        let variables = search_variables("a b/测试", &config.search);
        let prepared = prepare_request(&config, &request, &variables).expect("prepared");

        assert_eq!(
            prepared.url,
            "https://api.example.test/v1/search/a%20b%2F%E6%B5%8B%E8%AF%95?page=1"
        );
        assert_eq!(
            header_value(&prepared.headers, "X-Common"),
            Some("stage-a b/测试")
        );
        assert_eq!(header_value(&prepared.headers, "X-Page"), Some("1"));
        assert_eq!(
            prepared
                .headers
                .iter()
                .filter(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
                .count(),
            0
        );
        assert_eq!(prepared.user_agent, "FixtureUA/1.0");
        assert_eq!(
            header_value(&prepared.headers, "Content-Type"),
            Some("application/json")
        );
        let body: Value =
            serde_json::from_str(prepared.body.as_deref().expect("body")).expect("json body");
        assert_eq!(
            body,
            json!({"keyword": "a b/测试", "page": 1, "pageSize": 20})
        );

        let variables = search_variables("a\"b\\c\n", &config.search);
        let prepared = prepare_request(&config, &request, &variables).expect("escaped prepared");
        let body: Value = serde_json::from_str(prepared.body.as_deref().expect("body"))
            .expect("escaped json body");
        assert_eq!(body["keyword"], "a\"b\\c\n");

        let invalid_request = JsonApiRequestConfig {
            url: "search".to_owned(),
            method: JsonApiHttpMethod::Post,
            headers: String::new(),
            body: r#"{"keyword": {keyword}}"#.to_owned(),
        };
        let variables = search_variables("未加引号", &config.search);
        assert!(prepare_request(&config, &invalid_request, &variables).is_err());
    }

    #[test]
    fn grouped_post_search_returns_only_requested_episode_with_stream_token() {
        let server = MockServer::start();
        let arguments = fixture_arguments(&server.base_url());
        let search_mock = server.mock(|when, then| {
            when.method(httpmock::Method::POST)
                .path("/search")
                .header("X-Api-Key", "secret")
                .json_body(json!({"keyword": "合成番", "page": 1, "pageSize": 20}));
            then.status(200).json_body(json!({
                "data": [{"id": "s7", "title": "合成番 别名", "aliases": ["合成番"]}]
            }));
        });
        let subject_mock = server.mock(|when, then| {
            when.method(httpmock::Method::POST)
                .path("/subject")
                .json_body(json!({"subject_id": "s7"}));
            then.status(200).json_body(json!({
                "channels": [
                    {
                        "name": "线路A",
                        "episodes": [
                            {"id": "a1", "title": "第1话", "sort": 1, "kind": "main"},
                            {"id": "a2", "title": "第2话", "sort": 2, "kind": "main"}
                        ]
                    },
                    {
                        "name": "线路B",
                        "episodes": [
                            {"id": "b1", "title": "第1话", "sort": 1, "kind": "main"},
                            {"id": "b2", "title": "第2话", "sort": 2, "kind": "main"},
                            {"id": "bs", "title": "SP", "sort": 1, "kind": "sp"}
                        ]
                    }
                ]
            }));
        });

        let provider = make_provider(&arguments);
        let outcome = provider
            .search(&search_query("合成番", 2, None))
            .expect("search");

        search_mock.assert();
        subject_mock.assert();
        assert_eq!(outcome.releases.len(), 2);
        let mut episode_ids: Vec<_> = outcome
            .releases
            .iter()
            .map(|release| {
                release.stream.as_ref().expect("stream").token["episode_id"]
                    .as_str()
                    .expect("episode id")
                    .to_owned()
            })
            .collect();
        episode_ids.sort();
        assert_eq!(episode_ids, vec!["a2".to_owned(), "b2".to_owned()]);
        for release in &outcome.releases {
            assert_eq!(release.source, "Synthetic Source");
            assert_eq!(release.episode, Some(2));
            assert_eq!(release.source_episode, Some(2));
            assert_eq!(release.resolution, "1080P");
            assert_eq!(release.languages, vec!["CHS".to_owned()]);
            assert!(release.torrent_url.starts_with("anistream:v1:"));
            let stream = release.stream.as_ref().expect("stream");
            assert_eq!(stream.factory_id, "json-api");
            assert_eq!(stream.source_ref, "sub:fixture:source");
            assert_eq!(
                crate::decode_stream_uri(&release.torrent_url).as_ref(),
                Some(stream)
            );
            assert_eq!(stream.token["subject_id"], "s7");
            assert_eq!(stream.token["episode_name"], "2 第2话");
            assert_eq!(stream.subject_url, "https://watch.example.test/subject/s7");
            let episode_id = stream.token["episode_id"].as_str().expect("episode id");
            assert_eq!(
                release.page_url,
                format!("https://watch.example.test/episode/{episode_id}")
            );
        }
    }

    #[test]
    fn search_filters_other_seasons_and_prefers_explicit_season_match() {
        let server = MockServer::start();
        let arguments = fixture_arguments(&server.base_url());
        server.mock(|when, then| {
            when.method(httpmock::Method::POST).path("/search");
            then.status(200).json_body(json!({
                "data": [
                    {"id": "s2", "title": "葬送的芙莉莲 第二季"},
                    {"id": "s1", "title": "葬送的芙莉莲"}
                ]
            }));
        });
        let subject_s2 = server.mock(|when, then| {
            when.method(httpmock::Method::POST)
                .path("/subject")
                .json_body(json!({"subject_id": "s2"}));
            then.status(200).json_body(json!({
                "channels": [{
                    "name": "线路A",
                    "episodes": [{"id": "s2e1", "title": "第1话", "sort": 1, "kind": "main"}]
                }]
            }));
        });
        let subject_s1 = server.mock(|when, then| {
            when.method(httpmock::Method::POST)
                .path("/subject")
                .json_body(json!({"subject_id": "s1"}));
            then.status(200).json_body(json!({
                "channels": [{
                    "name": "线路A",
                    "episodes": [{"id": "s1e1", "title": "第1话", "sort": 1, "kind": "main"}]
                }]
            }));
        });

        let provider = make_provider(&arguments);
        let first = provider
            .search(&search_query("葬送的芙莉莲", 1, None))
            .expect("first season search");
        subject_s1.assert_calls(1);
        subject_s2.assert_calls(0);
        assert_eq!(first.releases.len(), 1);
        assert_eq!(
            first.releases[0].stream.as_ref().expect("stream").token["subject_id"],
            "s1"
        );

        let second = provider
            .search(&search_query("葬送的芙莉莲 第二季", 1, None))
            .expect("second season search");
        subject_s2.assert_calls(1);
        subject_s1.assert_calls(1);
        assert_eq!(second.releases.len(), 1);
        assert_eq!(
            second.releases[0].stream.as_ref().expect("stream").token["subject_id"],
            "s2"
        );
    }

    #[test]
    fn season_search_falls_back_to_base_title_when_rule_keeps_season() {
        let server = MockServer::start();
        let mut arguments = fixture_arguments(&server.base_url());
        arguments["searchConfig"]["autoMatch"] = json!({
            "enabled": true,
            "searchUseOnlyFirstWord": false,
            "searchRemoveSpecial": false,
            "searchUseSubjectNamesCount": 1
        });
        let full = server.mock(|when, then| {
            when.method(httpmock::Method::POST)
                .path("/search")
                .json_body(json!({
                    "keyword": "葬送的芙莉莲 第二季",
                    "page": 1,
                    "pageSize": 20
                }));
            then.status(200).json_body(json!({"data": []}));
        });
        let base = server.mock(|when, then| {
            when.method(httpmock::Method::POST)
                .path("/search")
                .json_body(json!({
                    "keyword": "葬送的芙莉莲",
                    "page": 1,
                    "pageSize": 20
                }));
            then.status(200)
                .json_body(json!({"data": [{"id": "s2", "title": "葬送的芙莉莲 第二季"}]}));
        });
        let subject = server.mock(|when, then| {
            when.method(httpmock::Method::POST)
                .path("/subject")
                .json_body(json!({"subject_id": "s2"}));
            then.status(200).json_body(json!({
                "channels": [{
                    "name": "线路A",
                    "episodes": [{"id": "s2e1", "title": "第1话", "sort": 1, "kind": "main"}]
                }]
            }));
        });

        let provider = make_provider(&arguments);
        let outcome = provider
            .search(&search_query("葬送的芙莉莲 第二季", 1, None))
            .expect("search");
        full.assert_calls(1);
        base.assert_calls(1);
        subject.assert_calls(1);
        assert_eq!(outcome.releases.len(), 1);
        assert_eq!(
            outcome.releases[0].stream.as_ref().expect("stream").token["subject_id"],
            "s2"
        );
    }

    #[test]
    fn continuous_episode_offset_allows_unmarked_combined_entry() {
        let server = MockServer::start();
        let arguments = fixture_arguments(&server.base_url());
        let search = server.mock(|when, then| {
            when.method(httpmock::Method::POST).path("/search");
            then.status(200)
                .json_body(json!({"data": [{"id": "combined", "title": "光阴之外"}]}));
        });
        let subject = server.mock(|when, then| {
            when.method(httpmock::Method::POST)
                .path("/subject")
                .json_body(json!({"subject_id": "combined"}));
            then.status(200).json_body(json!({
                "channels": [{
                    "name": "线路A",
                    "episodes": [
                        {"id": "e26", "title": "第26话", "sort": 26, "kind": "main"},
                        {"id": "e27", "title": "第27话", "sort": 27, "kind": "main"}
                    ]
                }]
            }));
        });

        let provider = make_provider(&arguments);
        let outcome = provider
            .search(&SourceQuery {
                bgm_id: 0,
                episode: Some(27),
                alternate_episode: None,
                episode_offset: 26,
                titles: vec!["光阴之外 第二季".to_owned()],
            })
            .expect("search");
        search.assert_calls(1);
        subject.assert_calls(1);
        assert_eq!(outcome.releases.len(), 1);
        assert_eq!(outcome.releases[0].episode, Some(27));
        assert_eq!(outcome.releases[0].title, "光阴之外 · 27 第27话");

        let rejected = provider
            .search(&SourceQuery {
                bgm_id: 0,
                episode: Some(27),
                alternate_episode: None,
                episode_offset: 0,
                titles: vec!["光阴之外 第二季".to_owned()],
            })
            .expect("search");
        assert!(rejected.releases.is_empty());
    }

    #[test]
    fn no_channel_get_and_single_video_object_resolve_headers() {
        let server = MockServer::start();
        let mut arguments = fixture_arguments(&server.base_url());
        arguments["searchConfig"]["search"]["request"] =
            json!({"url": "/search?q={keyword}&page={page}", "method": "GET"});
        arguments["searchConfig"]["search"]["selectItems"] = json!("$[*]");
        arguments["searchConfig"]["search"]["selectAliases"] = json!("");
        arguments["searchConfig"]["subject"]["request"] =
            json!({"url": "/subject/{id}", "method": "GET"});
        arguments["searchConfig"]["subject"]["episodes"]["selectSort"] = json!("");
        arguments["searchConfig"]["subject"]["episodes"]["selectType"] = json!("");
        arguments["searchConfig"]["subject"]["channelFormatId"] = json!("no-channel");
        arguments["searchConfig"]["play"] = json!({
            "request": {"url": "/play/{id}", "method": "GET"},
            "selectCandidates": "",
            "selectVideoUrl": "$.url",
            "referer": "https://watch.example.test/watch",
            "videoHeaders": "X-Play: {subjectId}-{id}"
        });

        let search_mock = server.mock(|when, then| {
            when.method(httpmock::Method::GET)
                .path("/search")
                .query_param("q", "单线番剧")
                .query_param("page", "1");
            then.status(200)
                .json_body(json!([{"id": "s1", "title": "单线番剧"}]));
        });
        let subject_mock = server.mock(|when, then| {
            when.method(httpmock::Method::GET).path("/subject/s1");
            then.status(200)
                .json_body(json!({"episodes": [{"id": "e1", "title": "第1话"}]}));
        });
        let play_mock = server.mock(|when, then| {
            when.method(httpmock::Method::GET).path("/play/e1");
            then.status(200)
                .json_body(json!({"url": "https://cdn.example.test/video.m3u8"}));
        });

        let provider = make_provider(&arguments);
        let outcome = provider
            .search(&search_query("单线番剧", 1, None))
            .expect("search");
        assert_eq!(outcome.releases.len(), 1);
        let stream = outcome.releases[0].stream.clone().expect("stream");
        assert_eq!(stream.channel, "");
        assert_eq!(stream.token["episode_id"], "e1");

        let target = resolve_stream(&arguments, &stream).expect("resolve");
        assert_eq!(target.url, "https://cdn.example.test/video.m3u8");
        assert_eq!(
            header_value(&target.headers, "User-Agent"),
            Some("FixtureUA/1.0")
        );
        assert_eq!(
            header_value(&target.headers, "Referer"),
            Some("https://watch.example.test/watch")
        );
        assert_eq!(header_value(&target.headers, "X-Play"), Some("s1-e1"));
        assert!(header_value(&target.headers, "X-Api-Key").is_none());
        search_mock.assert();
        subject_mock.assert();
        play_mock.assert();
    }

    #[test]
    fn filters_specials_and_accepts_alternate_episode() {
        let server = MockServer::start();
        let mut arguments = fixture_arguments(&server.base_url());
        arguments["searchConfig"]["search"]["request"] =
            json!({"url": "/search?q={keyword}", "method": "GET"});
        arguments["searchConfig"]["subject"]["request"] =
            json!({"url": "/subject/{id}", "method": "GET"});
        arguments["searchConfig"]["subject"]["channelFormatId"] = json!("no-channel");
        arguments["searchConfig"]["subject"]["episodes"]["episodeUrlTemplate"] =
            json!("https://watch.example.test/episode/{id}");

        let search_mock = server.mock(|when, then| {
            when.method(httpmock::Method::GET).path("/search");
            then.status(200)
                .json_body(json!({"data": [{"id": "s9", "title": "特殊集测试 第一季"}]}));
        });
        let subject_mock = server.mock(|when, then| {
            when.method(httpmock::Method::GET).path("/subject/s9");
            then.status(200).json_body(json!({
                "episodes": [
                    {"id": "m1", "title": "第1话", "sort": 1, "kind": "main"},
                    {"id": "sp1", "title": "SP第1话", "sort": 1, "kind": "sp"},
                    {"id": "m3", "title": "第3话", "sort": 3, "kind": "main"},
                    {"id": "ova1", "title": "OVA", "sort": 1, "kind": "ova"}
                ]
            }));
        });

        let provider = make_provider(&arguments);
        let outcome = provider
            .search(&search_query("特殊集测试", 3, Some(1)))
            .expect("search");
        search_mock.assert();
        subject_mock.assert();
        assert_eq!(outcome.releases.len(), 2);
        let mut episodes: Vec<_> = outcome
            .releases
            .iter()
            .map(|release| {
                (
                    release.stream.as_ref().expect("stream").token["episode_id"]
                        .as_str()
                        .expect("id")
                        .to_owned(),
                    release.episode,
                )
            })
            .collect();
        episodes.sort();
        assert_eq!(
            episodes,
            vec![("m1".to_owned(), Some(1)), ("m3".to_owned(), Some(3))]
        );
    }

    #[test]
    fn unmatched_title_and_disabled_auto_match_return_empty() {
        let server = MockServer::start();
        let arguments = fixture_arguments(&server.base_url());
        let search_mock = server.mock(|when, then| {
            when.method(httpmock::Method::POST).path("/search");
            then.status(200)
                .json_body(json!({"data": [{"id": "u1", "title": "无关条目"}]}));
        });
        let subject_mock = server.mock(|when, then| {
            when.method(httpmock::Method::POST).path("/subject");
            then.status(200).json_body(json!({"channels": []}));
        });

        let provider = make_provider(&arguments);
        let outcome = provider
            .search(&search_query("目标番剧", 1, None))
            .expect("search");
        assert!(outcome.releases.is_empty());
        subject_mock.assert_calls(0);

        let disabled_server = MockServer::start();
        let mut disabled_arguments = fixture_arguments(&disabled_server.base_url());
        disabled_arguments["searchConfig"]["autoMatch"] = json!({"enabled": false});
        let disabled_search = disabled_server.mock(|when, then| {
            when.method(httpmock::Method::POST).path("/search");
            then.status(200).json_body(json!({"data": []}));
        });
        let disabled_provider = make_provider(&disabled_arguments);
        let disabled_outcome = disabled_provider
            .search(&search_query("目标番剧", 1, None))
            .expect("search");
        assert!(disabled_outcome.releases.is_empty());
        assert!(disabled_outcome.note.is_some());
        disabled_search.assert_calls(0);
        search_mock.assert();
    }

    fn test_stream(token: Value, channel: &str) -> StreamRelease {
        StreamRelease {
            source_ref: "sub:fixture:source".to_owned(),
            factory_id: "json-api".to_owned(),
            token,
            channel: channel.to_owned(),
            icon_url: String::new(),
            subject_url: String::new(),
            resolution: "1080P".to_owned(),
            languages: vec!["CHS".to_owned()],
            url: String::new(),
            headers: Vec::new(),
        }
    }

    #[test]
    fn resolve_stream_selects_channel_and_honors_fallback() {
        let server = MockServer::start();
        let arguments = fixture_arguments(&server.base_url());
        let play_mock = server.mock(|when, then| {
            when.method(httpmock::Method::POST)
                .path("/play")
                .json_body(json!({"episode_id": "ep1"}));
            then.status(200).json_body(json!({
                "candidates": [
                    {"source": "线路B", "url": "https://cdn.example.test/b.m3u8"},
                    {"source": "线路A", "url": "https://cdn.example.test/a.m3u8"}
                ]
            }));
        });
        let token = json!({
            "subject_id": "s1",
            "subject_url": "https://watch.example.test/subject/s1",
            "subject_name": "测试条目",
            "episode_id": "ep1",
            "episode_name": "第1话",
            "episode_url": "https://watch.example.test/episode/ep1",
            "episode_sort": "1",
            "channel": "未知线路",
            "channel_match": "线路a"
        });
        let stream = test_stream(token.clone(), "未知线路");
        let target = resolve_stream(&arguments, &stream).expect("case-insensitive channel match");
        assert_eq!(target.url, "https://cdn.example.test/a.m3u8");
        assert!(header_value(&target.headers, "X-Api-Key").is_none());
        assert_eq!(header_value(&target.headers, "X-Play"), Some("s1-ep1"));

        let mut fallback_token = token.clone();
        fallback_token["channel_match"] = json!("不存在的线路");
        let fallback_stream = test_stream(fallback_token, "未知线路");
        let target = resolve_stream(&arguments, &fallback_stream).expect("fallback first");
        assert_eq!(target.url, "https://cdn.example.test/b.m3u8");

        let mut no_fallback_arguments = arguments.clone();
        no_fallback_arguments["searchConfig"]["play"]["fallbackToFirstCandidate"] = json!(false);
        let error = resolve_stream(&no_fallback_arguments, &fallback_stream)
            .expect_err("channel miss should fail without fallback");
        assert!(matches!(error, SourceError::Parse(_)));
        play_mock.assert_calls(3);
    }

    #[test]
    fn resolve_stream_refetches_episode_list_before_play_fallback() {
        let server = MockServer::start();
        let mut arguments = fixture_arguments(&server.base_url());
        arguments["searchConfig"]["subject"]["request"] =
            json!({"url": "/subject/{id}", "method": "GET"});
        arguments["searchConfig"]["subject"]["channelFormatId"] = json!("no-channel");
        arguments["searchConfig"]["subject"]["episodes"]["selectVideoUrl"] = json!("$.video");
        arguments["searchConfig"]["play"] = json!({
            "request": {"url": "/play/{id}", "method": "GET"},
            "selectCandidates": "",
            "selectVideoUrl": "$.url"
        });
        let subject_mock = server.mock(|when, then| {
            when.method(httpmock::Method::GET).path("/subject/s1");
            then.status(200).json_body(json!({
                "episodes": [{
                    "id": "e1",
                    "title": "第1话",
                    "sort": 1,
                    "kind": "main",
                    "video": "https://cdn.example.test/fresh.m3u8"
                }]
            }));
        });
        let play_mock = server.mock(|when, then| {
            when.method(httpmock::Method::GET).path("/play/e2");
            then.status(200).json_body(json!({
                "url": "https://cdn.example.test/fallback.m3u8"
            }));
        });
        let mut token = json!({
            "subject_id": "s1",
            "subject_url": "https://watch.example.test/subject/s1",
            "subject_name": "测试条目",
            "episode_id": "e1",
            "episode_name": "第1话",
            "episode_url": "https://watch.example.test/episode/e1",
            "episode_sort": "1",
            "channel": "",
            "channel_match": ""
        });
        let stream = test_stream(token.clone(), "");
        let target = resolve_stream(&arguments, &stream).expect("fresh episode url");
        assert_eq!(target.url, "https://cdn.example.test/fresh.m3u8");
        subject_mock.assert_calls(1);
        play_mock.assert_calls(0);

        token["episode_id"] = json!("e2");
        let missing_stream = test_stream(token, "");
        let target = resolve_stream(&arguments, &missing_stream).expect("play fallback");
        assert_eq!(target.url, "https://cdn.example.test/fallback.m3u8");
        subject_mock.assert_calls(2);
        play_mock.assert_calls(1);
    }

    #[test]
    fn maps_rate_limit_and_http_errors() {
        let rate_server = MockServer::start();
        let rate_arguments = fixture_arguments(&rate_server.base_url());
        let rate_mock = rate_server.mock(|when, then| {
            when.method(httpmock::Method::POST).path("/search");
            then.status(429).header("retry-after", "7");
        });
        let error = make_provider(&rate_arguments)
            .search(&search_query("限流测试", 1, None))
            .expect_err("rate limited");
        assert_eq!(
            error,
            SourceError::RateLimited {
                retry_after: Some(7)
            }
        );
        rate_mock.assert_calls(1);

        let http_server = MockServer::start();
        let http_arguments = fixture_arguments(&http_server.base_url());
        let http_mock = http_server.mock(|when, then| {
            when.method(httpmock::Method::POST).path("/search");
            then.status(503);
        });
        let error = make_provider(&http_arguments)
            .search(&search_query("错误测试", 1, None))
            .expect_err("http error");
        assert_eq!(error, SourceError::Http { status: 503 });
        http_mock.assert_calls(1);
    }

    #[test]
    fn rejects_newer_source_version() {
        let arguments = fixture_arguments("https://example.test");
        let supported = AnimekoSource {
            id: "fixture".to_owned(),
            factory_id: "json-api".to_owned(),
            version: 1,
            arguments: arguments.clone(),
            tags: Vec::new(),
        };
        assert!(build_provider("sub:fixture:source", &supported).is_ok());
        let newer = AnimekoSource {
            id: "fixture".to_owned(),
            factory_id: "json-api".to_owned(),
            version: 2,
            arguments,
            tags: Vec::new(),
        };
        assert!(matches!(
            build_provider("sub:fixture:source", &newer),
            Err(SourceError::Parse(_))
        ));
    }
}
