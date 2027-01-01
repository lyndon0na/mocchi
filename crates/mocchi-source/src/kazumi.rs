//! Kazumi 声明式规则引擎：XPath / JSON API 搜索与选集，以及静态播放页解析。
//!
//! 规则完全来自用户导入的 Kazumi 规则 JSON；本模块不内置站点规则、域名或
//! 默认仓库。本模块只做静态 HTTP 解析；需要 JavaScript 渲染的播放页由应用层
//! 的按需 `mocchi-sniff` 无头 WebView 嗅探兜底（与 Animeko `web-selector` 共用），验证码等
//! 人工交互不在支持范围内。

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};
use regex::{Regex, RegexBuilder};
use scraper::{ElementRef, Html};
use serde_json::{json, Value};
use url::Url;

use crate::jsonpath;
use crate::stream::{merge_headers, stream_release, upsert_header};
use crate::{
    PlaybackPageRequest, Provider, Release, SearchOutcome, SourceError, SourceQuery, StreamRelease,
    StreamTarget,
};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const SEARCH_BUDGET: Duration = Duration::from_secs(60);
const MAX_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_SUBJECTS_TO_TRY: usize = 3;
const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";
const CAPTCHA_PREFIX: &str = "该 Kazumi 规则需要浏览器验证";

const COMPONENT_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'$')
    .add(b'%')
    .add(b'&')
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

fn parse_error(message: impl Into<String>) -> SourceError {
    SourceError::Parse(message.into())
}

fn known_api_string(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(text)) => text.trim().to_owned(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

fn known_api_bool(value: &Value, key: &str) -> bool {
    match value.get(key) {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => text.trim().eq_ignore_ascii_case("true"),
        Some(Value::Number(number)) => number.as_i64().unwrap_or(0) != 0,
        _ => false,
    }
}

fn normalize_rule_mode(value: Option<&Value>) -> String {
    match value.and_then(Value::as_str) {
        Some(text) if text.trim().eq_ignore_ascii_case("api") => "api".to_owned(),
        _ => "xpath".to_owned(),
    }
}

/// 一条 Kazumi 规则。保存原始 JSON 供执行时读取其余字段。
#[derive(Debug, Clone)]
pub struct KazumiRule {
    value: Value,
    name: String,
    version: String,
    api: i64,
    search_mode: String,
    chapter_mode: String,
}

impl KazumiRule {
    pub fn from_value(value: &Value) -> Result<Self, SourceError> {
        let Some(object) = value.as_object() else {
            return Err(parse_error("Kazumi 规则必须是 JSON 对象"));
        };
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        if name.is_empty() {
            return Err(parse_error("Kazumi 规则名称不能为空"));
        }
        let api = match object.get("api") {
            None | Some(Value::Null) => 1,
            Some(Value::Number(number)) => number
                .as_i64()
                .ok_or_else(|| parse_error("Kazumi 规则 api 字段无效"))?,
            Some(Value::String(text)) => {
                let text = text.trim();
                if text.is_empty() {
                    1
                } else {
                    text.parse::<i64>()
                        .map_err(|_| parse_error("Kazumi 规则 api 字段无效"))?
                }
            }
            Some(_) => return Err(parse_error("Kazumi 规则 api 字段无效")),
        };
        if api > 10 {
            return Err(parse_error(format!(
                "Kazumi 规则 API level {api} 高于当前支持的 10，请更新客户端"
            )));
        }
        if api < 1 {
            return Err(parse_error("Kazumi 规则 api 字段必须不小于 1"));
        }
        let version = known_api_string(value, "version");
        let search_mode = normalize_rule_mode(object.get("searchMode"));
        let chapter_mode = normalize_rule_mode(object.get("chapterMode"));
        Ok(Self {
            value: value.clone(),
            name: name.to_owned(),
            version,
            api,
            search_mode,
            chapter_mode,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn api(&self) -> i64 {
        self.api
    }

    pub fn search_mode(&self) -> &str {
        &self.search_mode
    }

    pub fn chapter_mode(&self) -> &str {
        &self.chapter_mode
    }

    fn value(&self) -> &Value {
        &self.value
    }

    fn base_url(&self) -> String {
        known_api_string(self.value(), "baseURL")
    }

    fn icon_url(&self) -> String {
        let base = Url::parse(&self.base_url()).ok();
        let explicit = {
            let icon = known_api_string(self.value(), "icon");
            if icon.is_empty() {
                known_api_string(self.value(), "ico")
            } else {
                icon
            }
        };
        if !explicit.is_empty() {
            let parsed = Url::parse(&explicit).ok().or_else(|| {
                base.as_ref()
                    .and_then(|base_url| base_url.join(&explicit).ok())
            });
            if let Some(url) = parsed.filter(|url| matches!(url.scheme(), "http" | "https")) {
                return url.to_string();
            }
            return String::new();
        }
        base.and_then(|base_url| base_url.join("/favicon.ico").ok())
            .filter(|url| matches!(url.scheme(), "http" | "https"))
            .map(|url| url.to_string())
            .unwrap_or_default()
    }

    fn search_url(&self) -> String {
        known_api_string(self.value(), "searchURL")
    }

    fn search_list(&self) -> String {
        known_api_string(self.value(), "searchList")
    }

    fn search_name(&self) -> String {
        known_api_string(self.value(), "searchName")
    }

    fn search_result(&self) -> String {
        known_api_string(self.value(), "searchResult")
    }

    fn chapter_roads(&self) -> String {
        known_api_string(self.value(), "chapterRoads")
    }

    fn chapter_result(&self) -> String {
        known_api_string(self.value(), "chapterResult")
    }

    fn user_agent(&self) -> String {
        known_api_string(self.value(), "userAgent")
    }

    fn referer(&self) -> String {
        known_api_string(self.value(), "referer")
    }

    fn use_post(&self) -> bool {
        known_api_bool(self.value(), "usePost")
    }

    fn anti_crawler(&self) -> AntiCrawlerConfig {
        AntiCrawlerConfig::from_value(self.value().get("antiCrawlerConfig"))
    }
}

#[derive(Debug, Clone, Default)]
struct ApiRequestSpec {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    query: Vec<(String, Value)>,
    body_type: String,
    body: Value,
}

fn parse_api_request(value: Option<&Value>) -> ApiRequestSpec {
    let Some(object) = value.and_then(Value::as_object) else {
        return ApiRequestSpec {
            method: "GET".to_owned(),
            body_type: "none".to_owned(),
            body: Value::Null,
            ..ApiRequestSpec::default()
        };
    };
    let method = object
        .get("method")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or("GET")
        .to_ascii_uppercase();
    let url = object
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_owned();
    let mut headers = Vec::new();
    if let Some(Value::Object(map)) = object.get("headers") {
        for (key, value) in map {
            if value.is_null() {
                continue;
            }
            headers.push((key.clone(), value_to_template_text(value)));
        }
    }
    let mut query = Vec::new();
    if let Some(Value::Object(map)) = object.get("query") {
        for (key, value) in map {
            query.push((key.clone(), value.clone()));
        }
    }
    let body_type = object
        .get("bodyType")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("none")
        .to_ascii_lowercase();
    let body = object.get("body").cloned().unwrap_or(Value::Null);
    ApiRequestSpec {
        method,
        url,
        headers,
        query,
        body_type,
        body,
    }
}

#[derive(Debug, Clone, Default)]
struct ApiSearchConfig {
    request: ApiRequestSpec,
    list_path: String,
    name_path: String,
    source_path: String,
    source_template: String,
}

fn string_field(object: &serde_json::Map<String, Value>, key: &str, default: &str) -> String {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .map(str::to_owned)
        .unwrap_or_else(|| default.to_owned())
}

fn parse_api_search_config(rule: &KazumiRule) -> ApiSearchConfig {
    let value = rule.value().get("searchApiConfig");
    let Some(object) = value.and_then(Value::as_object) else {
        return ApiSearchConfig {
            list_path: "$.data[*]".to_owned(),
            name_path: "$.name".to_owned(),
            source_path: "$.url".to_owned(),
            ..ApiSearchConfig::default()
        };
    };
    let request_value = object
        .get("request")
        .filter(|value| value.is_object())
        .or_else(|| {
            value.filter(|value| value.as_object().is_some_and(|obj| obj.contains_key("url")))
        });
    let request = parse_api_request(request_value);
    ApiSearchConfig {
        request,
        list_path: string_field(object, "listPath", "$.data[*]"),
        name_path: string_field(object, "namePath", "$.name"),
        source_path: string_field(object, "sourcePath", "$.url"),
        source_template: string_field(object, "sourceTemplate", ""),
    }
}

#[derive(Debug, Clone, Default)]
struct ApiEpisodePageConfig {
    url: String,
    query: Vec<(String, Value)>,
}

#[derive(Debug, Clone, Default)]
struct ApiChapterConfig {
    request: ApiRequestSpec,
    format: String,
    roads_path: String,
    road_name_path: String,
    episodes_path: String,
    episode_name_path: String,
    episode_url_path: String,
    road_names_path: String,
    road_episodes_path: String,
    road_separator: String,
    episode_separator: String,
    field_separator: String,
    variables: Vec<(String, String)>,
    episode_page: Option<ApiEpisodePageConfig>,
}

fn parse_episode_page(value: Option<&Value>) -> Option<ApiEpisodePageConfig> {
    let object = value?.as_object()?;
    let url = object
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_owned();
    let mut query = Vec::new();
    if let Some(Value::Object(map)) = object.get("query") {
        for (key, value) in map {
            query.push((key.clone(), value.clone()));
        }
    }
    Some(ApiEpisodePageConfig { url, query })
}

fn parse_api_chapter_config(rule: &KazumiRule) -> ApiChapterConfig {
    let value = rule.value().get("chapterApiConfig");
    let Some(object) = value.and_then(Value::as_object) else {
        return ApiChapterConfig {
            request: parse_api_request(None),
            format: "nested".to_owned(),
            roads_path: "$.data.roads[*]".to_owned(),
            road_name_path: "$.name".to_owned(),
            episodes_path: "$.episodes[*]".to_owned(),
            episode_name_path: "$.name".to_owned(),
            episode_url_path: "$.url".to_owned(),
            road_separator: "$$$".to_owned(),
            episode_separator: "#".to_owned(),
            field_separator: "$".to_owned(),
            ..ApiChapterConfig::default()
        };
    };
    let request_value = object
        .get("request")
        .filter(|value| value.is_object())
        .or_else(|| {
            value.filter(|value| value.as_object().is_some_and(|obj| obj.contains_key("url")))
        });
    let request = parse_api_request(request_value);
    let format = object
        .get("format")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| text.eq_ignore_ascii_case("delimited"))
        .map(|_| "delimited".to_owned())
        .unwrap_or_else(|| "nested".to_owned());
    let mut variables = Vec::new();
    if let Some(Value::Object(map)) = object.get("variables") {
        for (key, value) in map {
            let path = match value {
                Value::String(text) => text.trim().to_owned(),
                other => other.to_string(),
            };
            if !path.is_empty() {
                variables.push((key.clone(), path));
            }
        }
    }
    let road_separator = object
        .get("roadSeparator")
        .and_then(Value::as_str)
        .unwrap_or("$$$")
        .to_owned();
    let episode_separator = object
        .get("episodeSeparator")
        .and_then(Value::as_str)
        .unwrap_or("#")
        .to_owned();
    let field_separator = object
        .get("fieldSeparator")
        .and_then(Value::as_str)
        .unwrap_or("$")
        .to_owned();
    ApiChapterConfig {
        request,
        format,
        roads_path: string_field(object, "roadsPath", "$.data.roads[*]"),
        road_name_path: string_field(object, "roadNamePath", "$.name"),
        episodes_path: string_field(object, "episodesPath", "$.episodes[*]"),
        episode_name_path: string_field(object, "episodeNamePath", "$.name"),
        episode_url_path: string_field(object, "episodeUrlPath", "$.url"),
        road_names_path: string_field(object, "roadNamesPath", ""),
        road_episodes_path: string_field(object, "roadEpisodesPath", ""),
        road_separator,
        episode_separator,
        field_separator,
        variables,
        episode_page: parse_episode_page(object.get("episodePage")),
    }
}

#[derive(Debug, Clone, Default)]
struct AntiCrawlerConfig {
    enabled: bool,
    detect_type: u8,
    detect_value: String,
    captcha_image: String,
    captcha_button: String,
}

impl AntiCrawlerConfig {
    fn from_value(value: Option<&Value>) -> Self {
        let Some(object) = value.and_then(Value::as_object) else {
            return Self {
                detect_type: 1,
                ..Self::default()
            };
        };
        let detect_type = match object.get("captchaDetectType") {
            Some(Value::Number(number)) => number.as_u64().unwrap_or(1) as u8,
            Some(Value::String(text)) => match text.trim().to_ascii_lowercase().as_str() {
                "text" | "2" => 2,
                "regex" | "3" => 3,
                _ => 1,
            },
            _ => 1,
        };
        Self {
            enabled: object
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            detect_type,
            detect_value: string_field(object, "captchaDetectValue", ""),
            captcha_image: string_field(object, "captchaImage", ""),
            captcha_button: string_field(object, "captchaButton", ""),
        }
    }

    fn detects(&self, body: &str) -> bool {
        if !self.enabled {
            return false;
        }
        if !self.detect_value.is_empty() {
            return match self.detect_type {
                2 => body.contains(self.detect_value.as_str()),
                3 => RegexBuilder::new(&self.detect_value)
                    .case_insensitive(true)
                    .dot_matches_new_line(true)
                    .build()
                    .ok()
                    .is_some_and(|regex| regex.is_match(body)),
                _ => {
                    let html = Html::parse_document(body);
                    eval_xpath_nonempty(html.root_element(), &self.detect_value).unwrap_or(false)
                }
            };
        }
        if self.captcha_image.is_empty() && self.captcha_button.is_empty() {
            return false;
        }
        let html = Html::parse_document(body);
        let root = html.root_element();
        (!self.captcha_image.is_empty()
            && eval_xpath_nonempty(root, &self.captcha_image).unwrap_or(false))
            || (!self.captcha_button.is_empty()
                && eval_xpath_nonempty(root, &self.captcha_button).unwrap_or(false))
    }
}

fn captcha_error() -> SourceError {
    parse_error(format!(
        "{CAPTCHA_PREFIX}（验证码 / 反爬），Mocchi 不支持 WebView 自动验证"
    ))
}

fn eval_xpath_nonempty(context: ElementRef<'_>, expression: &str) -> Result<bool, SourceError> {
    let matches = eval_xpath(context, expression)?;
    Ok(!matches.is_empty())
}

fn validate_api_path(path: &str, context: &str) -> Result<(), SourceError> {
    if path.is_empty() || !path.starts_with('$') {
        return Err(parse_error(format!("{context} 必须是以 $ 开头的 JSONPath")));
    }
    Ok(())
}

pub fn build_provider(
    source_ref: &str,
    rule: &KazumiRule,
) -> Result<Box<dyn Provider>, SourceError> {
    if rule.search_mode() == "api" {
        let config = parse_api_search_config(rule);
        if config.request.url.is_empty() {
            return Err(parse_error("Kazumi 规则缺少 searchApiConfig.request.url"));
        }
        if !matches!(config.request.method.as_str(), "GET" | "POST") {
            return Err(parse_error("Kazumi 搜索请求仅支持 GET / POST"));
        }
        validate_api_path(&config.list_path, "searchApiConfig.listPath")?;
        validate_api_path(&config.name_path, "searchApiConfig.namePath")?;
        validate_api_path(&config.source_path, "searchApiConfig.sourcePath")?;
        if !config.source_template.is_empty() && !config.source_template.contains("@source") {
            return Err(parse_error(
                "searchApiConfig.sourceTemplate 必须引用 @source",
            ));
        }
    } else if rule.search_url().is_empty() {
        return Err(parse_error("Kazumi 规则缺少 searchURL"));
    } else if rule.search_list().is_empty()
        || rule.search_name().is_empty()
        || rule.search_result().is_empty()
    {
        return Err(parse_error(
            "Kazumi XPath 搜索规则缺少 searchList / searchName / searchResult",
        ));
    }

    if rule.chapter_mode() == "api" {
        let config = parse_api_chapter_config(rule);
        if config.request.url.is_empty() {
            return Err(parse_error("Kazumi 规则缺少 chapterApiConfig.request.url"));
        }
        if !matches!(config.request.method.as_str(), "GET" | "POST") {
            return Err(parse_error("Kazumi 选集请求仅支持 GET / POST"));
        }
        if config.format == "delimited" {
            validate_api_path(&config.road_names_path, "chapterApiConfig.roadNamesPath")?;
            validate_api_path(
                &config.road_episodes_path,
                "chapterApiConfig.roadEpisodesPath",
            )?;
            if config.road_separator.is_empty()
                || config.episode_separator.is_empty()
                || config.field_separator.is_empty()
            {
                return Err(parse_error("chapterApiConfig 章节分隔符不能为空"));
            }
        } else {
            if !config.roads_path.is_empty() {
                validate_api_path(&config.roads_path, "chapterApiConfig.roadsPath")?;
            }
            if !config.road_name_path.is_empty() {
                validate_api_path(&config.road_name_path, "chapterApiConfig.roadNamePath")?;
            }
            validate_api_path(&config.episodes_path, "chapterApiConfig.episodesPath")?;
            validate_api_path(
                &config.episode_name_path,
                "chapterApiConfig.episodeNamePath",
            )?;
            if !config.episode_url_path.is_empty() {
                validate_api_path(&config.episode_url_path, "chapterApiConfig.episodeUrlPath")?;
            }
            if config.episode_url_path.is_empty() && config.episode_page.is_none() {
                return Err(parse_error(
                    "chapterApiConfig 必须配置 episodeUrlPath 或 episodePage",
                ));
            }
            if config
                .episode_page
                .as_ref()
                .is_some_and(|page| page.url.trim().is_empty())
            {
                return Err(parse_error("chapterApiConfig.episodePage.url 不能为空"));
            }
        }
        for (_, path) in &config.variables {
            validate_api_path(path, "chapterApiConfig.variables")?;
        }
    } else if rule.chapter_result().is_empty() {
        return Err(parse_error("Kazumi 规则缺少 chapterResult"));
    }

    Ok(Box::new(KazumiProvider {
        source_ref: source_ref.to_owned(),
        rule: rule.clone(),
        agent: build_agent(),
    }))
}

fn build_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into()
}

struct KazumiProvider {
    source_ref: String,
    rule: KazumiRule,
    agent: ureq::Agent,
}

impl Provider for KazumiProvider {
    fn search(&self, query: &SourceQuery) -> Result<SearchOutcome, SourceError> {
        let deadline = Instant::now() + SEARCH_BUDGET;
        self.search_with_deadline(query, deadline)
    }

    fn search_with_deadline(
        &self,
        query: &SourceQuery,
        deadline: Instant,
    ) -> Result<SearchOutcome, SourceError> {
        if deadline.saturating_duration_since(Instant::now()).is_zero() {
            return Err(SourceError::Timeout);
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
                note: Some("缺少番剧标题，无法搜索 Kazumi 规则".to_owned()),
            });
        }
        let targets = query.episodes();
        let season = crate::title::query_season(titles.iter().copied());
        let anti = self.rule.anti_crawler();
        let mut first_error: Option<SourceError> = None;
        let mut any_success = false;
        let mut seen_keywords = HashSet::new();

        for title in titles.iter().take(6) {
            if deadline.saturating_duration_since(Instant::now()).is_zero() {
                return if any_success {
                    Ok(SearchOutcome {
                        releases: Vec::new(),
                        note: Some(format!("{}：Kazumi 规则搜索超时", self.rule.name())),
                    })
                } else {
                    Err(SourceError::Timeout)
                };
            }
            let keyword = collapse_whitespace(title);
            if keyword.is_empty() {
                continue;
            }
            let mut keywords = vec![keyword];
            if season.is_some_and(|season| season > 1) {
                if let Some(base) = crate::title::base_title(title) {
                    let base = collapse_whitespace(&base);
                    if !base.is_empty()
                        && !keywords
                            .iter()
                            .any(|existing| existing.eq_ignore_ascii_case(&base))
                    {
                        keywords.push(base);
                    }
                }
            }
            let keyword_count = keywords.len();
            let mut matched: Vec<(u8, SearchCandidate)> = Vec::new();
            let mut seen_sources = HashSet::new();
            for (index, keyword) in keywords.into_iter().enumerate() {
                if deadline.saturating_duration_since(Instant::now()).is_zero() {
                    return if any_success {
                        Ok(SearchOutcome {
                            releases: Vec::new(),
                            note: Some(format!("{}：Kazumi 规则搜索超时", self.rule.name())),
                        })
                    } else {
                        Err(SourceError::Timeout)
                    };
                }
                if !seen_keywords.insert(keyword.to_ascii_lowercase()) {
                    continue;
                }
                let candidates = match self.search_candidates(&keyword, deadline, &anti) {
                    Ok(candidates) => {
                        any_success = true;
                        candidates
                    }
                    Err(error) => {
                        if first_error.is_none() {
                            first_error = Some(error.clone());
                        }
                        if is_fatal_error(&error) {
                            return Err(error);
                        }
                        continue;
                    }
                };
                for candidate in candidates {
                    if !title_matches(&candidate.name, &titles) {
                        continue;
                    }
                    let Some(rank) =
                        crate::title::season_rank(&candidate.name, season, query.episode_offset)
                    else {
                        continue;
                    };
                    if seen_sources.insert(candidate.source.clone()) {
                        matched.push((rank, candidate));
                    }
                }
                if matched.iter().any(|(rank, _)| *rank >= 2) || index + 1 == keyword_count {
                    break;
                }
            }
            if matched.is_empty() {
                continue;
            }
            matched.sort_by_key(|(rank, _)| std::cmp::Reverse(*rank));
            for (_, subject) in matched.into_iter().take(MAX_SUBJECTS_TO_TRY) {
                if deadline.saturating_duration_since(Instant::now()).is_zero() {
                    return Err(SourceError::Timeout);
                }
                let chapters = match self.chapter_roads(&subject.source, deadline, &anti) {
                    Ok(roads) => roads,
                    Err(error) => {
                        if first_error.is_none() {
                            first_error = Some(error.clone());
                        }
                        if is_fatal_error(&error) {
                            return Err(error);
                        }
                        continue;
                    }
                };
                let releases = self.build_releases(&subject, chapters, &targets);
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
            note: Some(format!("{}：没有找到匹配的 Kazumi 资源", self.rule.name())),
        })
    }

    fn magnet(&self, _release: &Release) -> Result<String, SourceError> {
        Err(parse_error("Kazumi 在线播放源不提供磁力链接"))
    }
}

impl KazumiProvider {
    fn search_candidates(
        &self,
        keyword: &str,
        deadline: Instant,
        anti: &AntiCrawlerConfig,
    ) -> Result<Vec<SearchCandidate>, SourceError> {
        if self.rule.search_mode() == "api" {
            self.api_search(keyword, deadline)
        } else {
            self.xpath_search(keyword, deadline, anti)
        }
    }

    fn xpath_search(
        &self,
        keyword: &str,
        deadline: Instant,
        anti: &AntiCrawlerConfig,
    ) -> Result<Vec<SearchCandidate>, SourceError> {
        let base_url = self.rule.base_url();
        let list_expression = self.rule.search_list();
        if list_expression.is_empty() {
            return Err(parse_error("Kazumi 规则缺少 searchList"));
        }
        let name_expression = self.rule.search_name();
        let result_expression = self.rule.search_result();
        if name_expression.is_empty() || result_expression.is_empty() {
            return Err(parse_error("Kazumi 规则缺少 searchName / searchResult"));
        }
        let keyword_encoded =
            url::form_urlencoded::byte_serialize(keyword.as_bytes()).collect::<String>();
        let template = self.rule.search_url();
        if template.is_empty() {
            return Err(parse_error("Kazumi 规则缺少 searchURL"));
        }
        let rendered = template.replace("@keyword", &keyword_encoded);
        let mut search_url = resolve_http_url(&base_url, &rendered)?;
        let mut body = None;
        let mut headers = self.base_headers();
        if self.rule.use_post() {
            let parsed = Url::parse(&search_url)
                .map_err(|error| parse_error(format!("搜索地址无效：{error}")))?;
            let pairs: Vec<(String, String)> = parsed
                .query_pairs()
                .map(|(key, value)| (key.into_owned(), value.into_owned()))
                .collect();
            let mut post_url = parsed;
            post_url.set_query(None);
            search_url = post_url.to_string();
            let mut form = url::form_urlencoded::Serializer::new(String::new());
            for (key, value) in pairs {
                form.append_pair(&key, &value);
            }
            body = Some(form.finish());
            upsert_header(
                &mut headers,
                "Content-Type",
                "application/x-www-form-urlencoded",
            );
        }
        let response = http_send(
            &self.agent,
            deadline,
            if body.is_some() { "POST" } else { "GET" },
            &search_url,
            &headers,
            body.as_deref(),
        )?;
        ensure_http_ok(&response, Some(anti))?;
        let document = Html::parse_document(&response.body);
        let root = document.root_element();
        let items = eval_xpath(root, &list_expression)?;
        let mut candidates = Vec::new();
        for item in &items {
            let Some(element) = xmatch_element(item) else {
                continue;
            };
            let name = first_xpath_text(&eval_xpath(element, &name_expression)?);
            let source = first_xpath_source(&eval_xpath(element, &result_expression)?);
            let name = collapse_whitespace(&name);
            let source = source.trim().to_owned();
            if !name.is_empty() && !source.is_empty() {
                candidates.push(SearchCandidate { name, source });
            }
        }
        Ok(candidates)
    }

    fn api_search(
        &self,
        keyword: &str,
        deadline: Instant,
    ) -> Result<Vec<SearchCandidate>, SourceError> {
        let config = parse_api_search_config(&self.rule);
        let mut variables = HashMap::new();
        variables.insert("keyword".to_owned(), Value::String(keyword.to_owned()));
        let response = send_api_request(
            &self.agent,
            deadline,
            &self.rule,
            &config.request,
            &variables,
        )?;
        let document: Value = serde_json::from_str(&response)
            .map_err(|error| parse_error(format!("Kazumi API 响应不是合法 JSON：{error}")))?;
        let nodes = jsonpath::select(&document, &config.list_path);
        let mut candidates = Vec::new();
        for node in nodes {
            let name = jsonpath::select_string(node, &config.name_path).unwrap_or_default();
            let raw_source = jsonpath::select_string(node, &config.source_path).unwrap_or_default();
            let name = name.trim().to_owned();
            let raw_source = raw_source.trim().to_owned();
            if name.is_empty() || raw_source.is_empty() {
                continue;
            }
            let source = if config.source_template.is_empty() {
                raw_source
            } else {
                config.source_template.replace(
                    "@source",
                    &utf8_percent_encode(&raw_source, COMPONENT_ENCODE_SET).to_string(),
                )
            };
            candidates.push(SearchCandidate { name, source });
        }
        Ok(candidates)
    }

    fn chapter_roads(
        &self,
        source: &str,
        deadline: Instant,
        anti: &AntiCrawlerConfig,
    ) -> Result<Vec<ChapterRoad>, SourceError> {
        if self.rule.chapter_mode() == "api" {
            self.api_chapters(source, deadline)
        } else {
            self.xpath_chapters(source, deadline, anti)
        }
    }

    fn xpath_chapters(
        &self,
        source: &str,
        deadline: Instant,
        anti: &AntiCrawlerConfig,
    ) -> Result<Vec<ChapterRoad>, SourceError> {
        let base_url = self.rule.base_url();
        let detail_url = normalize_episode_url(&base_url, source);
        if detail_url.is_empty() {
            return Err(parse_error("Kazumi 搜索结果缺少详情页地址"));
        }
        let roads_expression = self.rule.chapter_roads();
        let result_expression = self.rule.chapter_result();
        if result_expression.is_empty() {
            return Err(parse_error("Kazumi 规则缺少 chapterResult"));
        }
        let headers = self.base_headers();
        let response = http_send(&self.agent, deadline, "GET", &detail_url, &headers, None)?;
        ensure_http_ok(&response, Some(anti))?;
        let document = Html::parse_document(&response.body);
        let root = document.root_element();
        let road_nodes = if roads_expression.is_empty() {
            Vec::new()
        } else {
            eval_xpath(root, &roads_expression)?
        };
        let mut roads = Vec::new();
        if road_nodes.is_empty() {
            if !roads_expression.is_empty() {
                return Err(parse_error("Kazumi 规则没有解析出播放线路"));
            }
            let episodes = parse_chapter_episodes(root, &result_expression, &base_url)?;
            if episodes.is_empty() {
                return Err(parse_error("Kazumi 规则没有解析出可播放的剧集"));
            }
            roads.push(ChapterRoad {
                name: "播放线路1".to_owned(),
                episodes,
            });
            return Ok(roads);
        }
        for node in road_nodes {
            let Some(road_element) = xmatch_element(&node) else {
                continue;
            };
            let episodes = parse_chapter_episodes(road_element, &result_expression, &base_url)?;
            if episodes.is_empty() {
                continue;
            }
            roads.push(ChapterRoad {
                name: format!("播放线路{}", roads.len() + 1),
                episodes,
            });
        }
        if roads.is_empty() {
            return Err(parse_error("Kazumi 规则没有解析出可播放的剧集"));
        }
        Ok(roads)
    }

    fn api_chapters(
        &self,
        source: &str,
        deadline: Instant,
    ) -> Result<Vec<ChapterRoad>, SourceError> {
        let config = parse_api_chapter_config(&self.rule);
        let mut variables = HashMap::new();
        variables.insert("source".to_owned(), Value::String(source.to_owned()));
        let response = send_api_request(
            &self.agent,
            deadline,
            &self.rule,
            &config.request,
            &variables,
        )?;
        let document: Value = serde_json::from_str(&response)
            .map_err(|error| parse_error(format!("Kazumi API 响应不是合法 JSON：{error}")))?;
        let mut root_variables = variables;
        for (key, path) in &config.variables {
            let value = jsonpath::select_string(&document, path)
                .ok_or_else(|| parse_error(format!("章节响应变量 {key} 未匹配到值：{path}")))?;
            root_variables.insert(key.clone(), Value::String(value));
        }
        if config.format == "delimited" {
            parse_delimited_chapters(&document, &config, &root_variables, &self.rule.base_url())
        } else {
            parse_nested_chapters(&document, &config, &root_variables, &self.rule.base_url())
        }
    }

    fn build_releases(
        &self,
        subject: &SearchCandidate,
        roads: Vec<ChapterRoad>,
        targets: &[u32],
    ) -> Vec<Release> {
        let mut releases = Vec::new();
        let playback_headers = playback_headers_value(&self.rule);
        let subject_url = subject_page_url(&self.rule, &subject.source);
        for road in roads {
            for episode in road.episodes {
                let Some(matched) = episode_match(&episode.name, episode.position, targets) else {
                    continue;
                };
                let number = matched.number;
                let token = json!({
                    "url": episode.url.clone(),
                    "page_url": episode.url.clone(),
                    "page": episode.url.clone(),
                    "headers": playback_headers.clone(),
                    "episode": number,
                    "episode_name": episode.name.clone(),
                    "road": road.name.clone(),
                    "title": subject.name.clone(),
                });
                let stream = StreamRelease {
                    source_ref: self.source_ref.clone(),
                    factory_id: "kazumi".to_owned(),
                    token,
                    channel: road.name.clone(),
                    icon_url: self.rule.icon_url(),
                    subject_url: subject_url.clone(),
                    resolution: "1080P".to_owned(),
                    languages: vec!["CHS".to_owned()],
                    url: String::new(),
                    headers: Vec::new(),
                };
                let title = format!("{} · {}", subject.name, episode.name);
                let mut release =
                    stream_release(self.rule.name(), &title, Some(number), &road.name, stream);
                if let Some(range_key) = matched.range_key {
                    release.episode_key = range_key;
                }
                release.full_collection = matched.full_collection;
                release.source_episode = Some(number);
                release.anime_title = subject.name.clone();
                release.page_url = episode.url;
                releases.push(release);
            }
        }
        releases
    }

    fn base_headers(&self) -> Vec<(String, String)> {
        provider_headers(&self.rule)
    }
}

#[derive(Debug, Clone, Default)]
struct SearchCandidate {
    name: String,
    source: String,
}

struct ChapterRoad {
    name: String,
    episodes: Vec<ChapterEpisode>,
}

struct ChapterEpisode {
    name: String,
    url: String,
    position: usize,
}

fn parse_chapter_episodes(
    context: ElementRef<'_>,
    expression: &str,
    base_url: &str,
) -> Result<Vec<ChapterEpisode>, SourceError> {
    let matches = eval_xpath(context, expression)?;
    let mut episodes = Vec::new();
    for (index, entry) in matches.iter().enumerate() {
        let url = xmatch_href(entry);
        let url = url.trim();
        if url.is_empty() {
            continue;
        }
        let url = normalize_episode_url(base_url, url);
        if url.is_empty() {
            continue;
        }
        let name = match entry {
            XMatch::Element(element) => collapse_whitespace(&element_text(*element)),
            XMatch::Attr(_, _, value) => collapse_whitespace(value),
            XMatch::Text(_, text) => collapse_whitespace(text),
        };
        let name = if name.is_empty() {
            format!("第{}集", index + 1)
        } else {
            name
        };
        episodes.push(ChapterEpisode {
            name,
            url,
            position: index + 1,
        });
    }
    Ok(episodes)
}

fn parse_nested_chapters(
    document: &Value,
    config: &ApiChapterConfig,
    root_variables: &HashMap<String, Value>,
    base_url: &str,
) -> Result<Vec<ChapterRoad>, SourceError> {
    let has_roads = !config.roads_path.is_empty();
    let road_nodes: Vec<&Value> = if has_roads {
        jsonpath::select(document, &config.roads_path)
    } else {
        vec![document]
    };
    let mut roads = Vec::new();
    for (road_index, road_node) in road_nodes.into_iter().enumerate() {
        let road_name = if has_roads && !config.road_name_path.is_empty() {
            jsonpath::select_string(road_node, &config.road_name_path).unwrap_or_default()
        } else {
            String::new()
        };
        let episode_nodes = jsonpath::select(road_node, &config.episodes_path);
        let mut episodes = Vec::new();
        for (episode_index, episode_node) in episode_nodes.into_iter().enumerate() {
            let episode_name = jsonpath::select_string(episode_node, &config.episode_name_path)
                .unwrap_or_default()
                .trim()
                .to_owned();
            let raw_url = if config.episode_url_path.is_empty() {
                String::new()
            } else {
                jsonpath::select_string(episode_node, &config.episode_url_path)
                    .unwrap_or_default()
                    .trim()
                    .to_owned()
            };
            let page_url = resolve_api_episode_url(
                config,
                root_variables,
                &raw_url,
                road_index,
                episode_index,
                base_url,
            )?;
            if page_url.is_empty() {
                continue;
            }
            let name = if episode_name.is_empty() {
                format!("第{}集", episode_index + 1)
            } else {
                episode_name
            };
            episodes.push(ChapterEpisode {
                name,
                url: page_url,
                position: episode_index + 1,
            });
        }
        if episodes.is_empty() {
            continue;
        }
        let name = if road_name.trim().is_empty() {
            format!("播放线路{}", roads.len() + 1)
        } else {
            road_name.trim().to_owned()
        };
        roads.push(ChapterRoad { name, episodes });
    }
    if roads.is_empty() {
        return Err(parse_error("Kazumi API 没有解析出可播放的剧集"));
    }
    Ok(roads)
}

fn parse_delimited_chapters(
    document: &Value,
    config: &ApiChapterConfig,
    root_variables: &HashMap<String, Value>,
    base_url: &str,
) -> Result<Vec<ChapterRoad>, SourceError> {
    if config.road_separator.is_empty()
        || config.episode_separator.is_empty()
        || config.field_separator.is_empty()
    {
        return Err(parse_error("chapterApiConfig 章节分隔符不能为空"));
    }
    let names_text = jsonpath::select_string(document, &config.road_names_path).unwrap_or_default();
    let episodes_text =
        jsonpath::select_string(document, &config.road_episodes_path).unwrap_or_default();
    if episodes_text.trim().is_empty() {
        return Err(parse_error("Kazumi API 没有解析出可播放的剧集"));
    }
    let road_names: Vec<&str> = names_text.split(config.road_separator.as_str()).collect();
    let groups: Vec<&str> = episodes_text
        .split(config.road_separator.as_str())
        .collect();
    let mut roads = Vec::new();
    for (road_index, group) in groups.iter().enumerate() {
        let mut episodes = Vec::new();
        for (episode_index, entry) in group.split(config.episode_separator.as_str()).enumerate() {
            let entry = entry.trim();
            if entry.is_empty() {
                continue;
            }
            let Some(separator_index) = entry.find(config.field_separator.as_str()) else {
                continue;
            };
            let name = entry[..separator_index].trim().to_owned();
            let raw_url = entry[separator_index + config.field_separator.len()..]
                .trim()
                .to_owned();
            let page_url = resolve_api_episode_url(
                config,
                root_variables,
                &raw_url,
                road_index,
                episode_index,
                base_url,
            )?;
            if page_url.is_empty() {
                continue;
            }
            let name = if name.is_empty() {
                format!("第{}集", episode_index + 1)
            } else {
                name
            };
            episodes.push(ChapterEpisode {
                name,
                url: page_url,
                position: episode_index + 1,
            });
        }
        if episodes.is_empty() {
            continue;
        }
        let configured_name = road_names
            .get(road_index)
            .map(|name| name.trim())
            .unwrap_or_default();
        let name = if configured_name.is_empty() {
            format!("播放线路{}", roads.len() + 1)
        } else {
            configured_name.to_owned()
        };
        roads.push(ChapterRoad { name, episodes });
    }
    if roads.is_empty() {
        return Err(parse_error("Kazumi API 没有解析出可播放的剧集"));
    }
    Ok(roads)
}

fn resolve_api_episode_url(
    config: &ApiChapterConfig,
    root_variables: &HashMap<String, Value>,
    raw_url: &str,
    road_index: usize,
    episode_index: usize,
    base_url: &str,
) -> Result<String, SourceError> {
    let Some(page) = &config.episode_page else {
        return Ok(normalize_episode_url(base_url, raw_url));
    };
    if page.url.trim().is_empty() {
        return Err(parse_error("chapterApiConfig.episodePage.url 不能为空"));
    }
    let mut variables = root_variables.clone();
    variables.insert("episodeUrl".to_owned(), Value::String(raw_url.to_owned()));
    variables.insert("roadIndex".to_owned(), json!(road_index));
    variables.insert("roadNumber".to_owned(), json!(road_index + 1));
    variables.insert("episodeIndex".to_owned(), json!(episode_index));
    variables.insert("episodeNumber".to_owned(), json!(episode_index + 1));
    let rendered_path = render_template(page.url.trim(), &variables, true)?;
    let mut url = Url::parse(&rendered_path)
        .or_else(|_| Url::parse(base_url).and_then(|base| base.join(&rendered_path)))
        .map_err(|error| parse_error(format!("剧集页面 URL 无效：{error}")))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(parse_error(format!(
            "剧集页面 URL 必须是 http(s) 地址：{rendered_path}"
        )));
    }
    let mut rendered_query = Vec::new();
    for (key, value) in &page.query {
        let rendered_key = render_template(key, &variables, false)?;
        let rendered_value = render_query_value(value, &variables)?;
        if rendered_value.is_empty() {
            continue;
        }
        rendered_query.push((rendered_key, rendered_value));
    }
    if !rendered_query.is_empty() {
        let mut pairs: Vec<(String, String)> = url
            .query_pairs()
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        for (key, _) in &rendered_query {
            pairs.retain(|(existing, _)| existing != key);
        }
        pairs.extend(rendered_query);
        url.set_query(None);
        let mut query = url.query_pairs_mut();
        for (key, value) in &pairs {
            query.append_pair(key, value);
        }
    }
    Ok(url.to_string())
}

fn send_api_request(
    agent: &ureq::Agent,
    deadline: Instant,
    rule: &KazumiRule,
    request: &ApiRequestSpec,
    variables: &HashMap<String, Value>,
) -> Result<String, SourceError> {
    if request.url.trim().is_empty() {
        return Err(parse_error("Kazumi API 请求 URL 不能为空"));
    }
    if !matches!(request.method.as_str(), "GET" | "POST") {
        return Err(parse_error(format!(
            "Kazumi API 仅支持 GET / POST，当前为 {}",
            request.method
        )));
    }
    let rendered_url = render_template(request.url.trim(), variables, true)?;
    let resolved_url = resolve_http_url(&rule.base_url(), &rendered_url)?;
    let mut url = Url::parse(&resolved_url)
        .map_err(|error| parse_error(format!("Kazumi API 请求 URL 无效：{error}")))?;
    let mut headers = provider_headers(rule);
    for (key, value) in &request.headers {
        let key = render_template(key, variables, false)?;
        let value = render_query_value(&Value::String(value.clone()), variables)?;
        upsert_header(&mut headers, &key, &value);
    }
    for (key, value) in &request.query {
        let key = render_template(key, variables, false)?;
        let value = render_query_value(value, variables)?;
        if value.is_empty() {
            continue;
        }
        url.query_pairs_mut().append_pair(&key, &value);
    }
    let mut body = None;
    if request.method == "POST" && request.body_type != "none" {
        let rendered_body = render_body_value(&request.body, variables)?;
        if request.body_type == "json" {
            let serialized = serde_json::to_string(&rendered_body)
                .map_err(|error| parse_error(format!("API 请求体序列化失败：{error}")))?;
            body = Some(serialized);
            if !headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
            {
                headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
            }
        } else if request.body_type == "form" {
            let encoded = match &rendered_body {
                Value::Object(map) => {
                    let mut form = url::form_urlencoded::Serializer::new(String::new());
                    for (key, value) in map {
                        form.append_pair(key, &value_to_template_text(value));
                    }
                    form.finish()
                }
                Value::String(text) => text.clone(),
                other => value_to_template_text(other),
            };
            body = Some(encoded);
            if !headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
            {
                headers.push((
                    "Content-Type".to_owned(),
                    "application/x-www-form-urlencoded".to_owned(),
                ));
            }
        } else {
            return Err(parse_error(format!(
                "不支持的 Kazumi API bodyType：{}",
                request.body_type
            )));
        }
    }
    let response = http_send(
        agent,
        deadline,
        &request.method,
        url.as_str(),
        &headers,
        body.as_deref(),
    )?;
    let anti = rule.anti_crawler();
    ensure_http_ok(&response, Some(&anti))?;
    Ok(response.body)
}

fn provider_headers(rule: &KazumiRule) -> Vec<(String, String)> {
    let mut headers = Vec::new();
    let user_agent = rule.user_agent();
    if !user_agent.is_empty() {
        headers.push(("User-Agent".to_owned(), user_agent));
    }
    let referer = base_referer(rule);
    if !referer.is_empty() {
        headers.push(("Referer".to_owned(), referer));
    }
    headers
}

fn base_referer(rule: &KazumiRule) -> String {
    let base = rule.base_url();
    let base = base.trim().trim_end_matches('/');
    if base.is_empty() {
        return String::new();
    }
    format!("{base}/")
}

fn playback_headers(rule: &KazumiRule) -> Vec<(String, String)> {
    let mut headers = Vec::new();
    let user_agent = rule.user_agent();
    if !user_agent.is_empty() {
        headers.push(("User-Agent".to_owned(), user_agent));
    }
    let referer = playback_referer(rule);
    if !referer.is_empty() {
        headers.push(("Referer".to_owned(), referer));
    }
    headers
}

fn playback_referer(rule: &KazumiRule) -> String {
    rule.referer().trim().to_owned()
}

struct HttpResponseData {
    status: u16,
    body: String,
    retry_after: Option<u64>,
    cf_mitigated_challenge: bool,
}

fn valid_header(name: &str, value: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
        && !value
            .bytes()
            .any(|byte| byte == 0 || (byte < 0x20 && byte != b'\t') || byte == 0x7f)
}

fn http_send(
    agent: &ureq::Agent,
    deadline: Instant,
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&str>,
) -> Result<HttpResponseData, SourceError> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(SourceError::Timeout);
    }
    let timeout = REQUEST_TIMEOUT.min(remaining);
    let mut all_headers = headers.to_vec();
    if !all_headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
    {
        all_headers.push(("User-Agent".to_owned(), DEFAULT_USER_AGENT.to_owned()));
    }
    let outcome = if method.eq_ignore_ascii_case("POST") {
        let mut request = agent.post(url);
        for (name, value) in &all_headers {
            if valid_header(name, value) {
                request = request.header(name.as_str(), value.as_str());
            }
        }
        let request = request.config().timeout_global(Some(timeout)).build();
        match body {
            Some(text) => request.send(text),
            None => request.send_empty(),
        }
    } else {
        let mut request = agent.get(url);
        for (name, value) in &all_headers {
            if valid_header(name, value) {
                request = request.header(name.as_str(), value.as_str());
            }
        }
        request
            .config()
            .timeout_global(Some(timeout))
            .build()
            .call()
    };
    let mut response = outcome.map_err(map_transport_error)?;
    let status = response.status().as_u16();
    let retry_after = response
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok());
    let cf_mitigated_challenge = response
        .headers()
        .get("cf-mitigated")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("challenge"));
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_RESPONSE_BYTES)
        .lossy_utf8(true)
        .read_to_string()
        .map_err(|error| match error {
            ureq::Error::BodyExceedsLimit(_) => parse_error("Kazumi 响应超过大小限制"),
            ureq::Error::Timeout(_) => SourceError::Timeout,
            other => SourceError::Network(other.to_string()),
        })?;
    Ok(HttpResponseData {
        status,
        body,
        retry_after,
        cf_mitigated_challenge,
    })
}

fn map_transport_error(error: ureq::Error) -> SourceError {
    match error {
        ureq::Error::Timeout(_) => SourceError::Timeout,
        other => SourceError::Network(other.to_string()),
    }
}

fn ensure_http_ok(
    response: &HttpResponseData,
    anti: Option<&AntiCrawlerConfig>,
) -> Result<(), SourceError> {
    if response.cf_mitigated_challenge {
        return Err(captcha_error());
    }
    if let Some(config) = anti {
        if config.enabled && config.detects(&response.body) {
            return Err(captcha_error());
        }
    }
    if response.status == 429 {
        return Err(SourceError::RateLimited {
            retry_after: response.retry_after,
        });
    }
    if !(200..300).contains(&response.status) {
        return Err(SourceError::Http {
            status: response.status,
        });
    }
    Ok(())
}

fn is_fatal_error(error: &SourceError) -> bool {
    is_captcha_error(error)
        || matches!(
            error,
            SourceError::Timeout | SourceError::RateLimited { .. }
        )
}

fn is_captcha_error(error: &SourceError) -> bool {
    matches!(error, SourceError::Parse(message) if message.starts_with(CAPTCHA_PREFIX))
}

fn resolve_http_url(base_url: &str, raw: &str) -> Result<String, SourceError> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(parse_error("URL 不能为空"));
    }
    let parsed = Url::parse(raw).ok();
    let mut resolved = match parsed {
        Some(url) if matches!(url.scheme(), "http" | "https") && url.host_str().is_some() => url,
        _ => {
            let base = Url::parse(base_url.trim())
                .map_err(|error| parse_error(format!("baseURL 无效：{error}")))?;
            base.join(raw)
                .map_err(|error| parse_error(format!("URL 无效：{error}")))?
        }
    };
    if !matches!(resolved.scheme(), "http" | "https") || resolved.host_str().is_none() {
        return Err(parse_error(format!("URL 必须是 http(s) 地址：{raw}")));
    }
    if let Ok(base) = Url::parse(base_url.trim()) {
        if matches!(base.scheme(), "http" | "https")
            && resolved.host_str() == base.host_str()
            && resolved.port_or_known_default() == base.port_or_known_default()
            && resolved.scheme() != base.scheme()
        {
            let _ = resolved.set_scheme(base.scheme());
        }
    }
    if resolved.query() == Some("") {
        resolved.set_query(None);
    }
    if resolved.fragment() == Some("") {
        resolved.set_fragment(None);
    }
    Ok(resolved.to_string())
}

fn normalize_episode_url(base_url: &str, raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    resolve_http_url(base_url, trimmed).unwrap_or_default()
}

/// 来源站点的本番剧详情页地址。
///
/// XPath 搜索的 `source` 是番剧详情页地址；API 搜索的 `source` 往往只是传给
/// 章节接口的参数，只有明确是绝对地址或站内路径时才当作详情页，否则回退到
/// 站点首页，保证来源标题始终有可打开的地址。
fn subject_page_url(rule: &KazumiRule, source: &str) -> String {
    let base_url = rule.base_url();
    let raw = source.trim();
    let detail = if raw.is_empty() {
        String::new()
    } else if rule.search_mode() == "api" {
        if raw.starts_with("http://") || raw.starts_with("https://") || raw.starts_with('/') {
            normalize_episode_url(&base_url, raw)
        } else {
            String::new()
        }
    } else {
        normalize_episode_url(&base_url, raw)
    };
    if is_web_page_url(&detail) {
        return detail;
    }
    let homepage = normalize_episode_url(&base_url, &base_url);
    if is_web_page_url(&homepage) {
        homepage
    } else {
        String::new()
    }
}

fn is_web_page_url(value: &str) -> bool {
    Url::parse(value.trim())
        .ok()
        .is_some_and(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
}

fn playback_headers_value(rule: &KazumiRule) -> Value {
    let mut headers = serde_json::Map::new();
    let user_agent = rule.user_agent();
    if !user_agent.is_empty() {
        headers.insert("User-Agent".to_owned(), Value::String(user_agent));
    }
    let referer = playback_referer(rule);
    if !referer.is_empty() {
        headers.insert("Referer".to_owned(), Value::String(referer));
    }
    Value::Object(headers)
}

fn headers_from_token(value: Option<&Value>) -> Vec<(String, String)> {
    let mut headers = Vec::new();
    let Some(value) = value else {
        return headers;
    };
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                if value.is_null() {
                    continue;
                }
                headers.push((key.clone(), value_to_template_text(value)));
            }
        }
        Value::Array(items) => {
            for item in items {
                let Some(pair) = item.as_array() else {
                    continue;
                };
                if pair.len() < 2 {
                    continue;
                }
                let Some(name) = pair[0].as_str() else {
                    continue;
                };
                headers.push((name.to_owned(), value_to_template_text(&pair[1])));
            }
        }
        Value::String(text) => {
            for line in text.lines() {
                if let Some((name, value)) = line.split_once(':') {
                    let name = name.trim();
                    if !name.is_empty() {
                        headers.push((name.to_owned(), value.trim().to_owned()));
                    }
                }
            }
        }
        _ => {}
    }
    headers
}

/// 提取一次流媒体播放请求需要的播放页地址与请求头。
///
/// 规则头、token 头和候选自带的头按优先级合并，并补齐默认 User-Agent，
/// 保证静态解析与无头 WebView 嗅探使用同一份入口信息。
pub fn playback_page_request(
    arguments: &Value,
    stream: &StreamRelease,
) -> Result<PlaybackPageRequest, SourceError> {
    let rule = KazumiRule::from_value(arguments)?;
    let token = &stream.token;
    let page = ["url", "page_url", "page", "episode_url", "play_url"]
        .iter()
        .find_map(|key| token.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| parse_error("Kazumi 流媒体候选缺少播放页地址"))?
        .to_owned();
    let mut headers = playback_headers(&rule);
    merge_headers(&mut headers, &headers_from_token(token.get("headers")));
    merge_headers(&mut headers, &stream.headers);
    let headers = crate::kazumi_media::effective_headers(&headers);
    Ok(PlaybackPageRequest {
        page_url: page,
        headers,
    })
}

pub fn resolve_stream(
    arguments: &Value,
    stream: &StreamRelease,
) -> Result<StreamTarget, SourceError> {
    if !stream.url.trim().is_empty() {
        return Ok(StreamTarget {
            url: stream.url.clone(),
            headers: stream.headers.clone(),
        });
    }
    let request = playback_page_request(arguments, stream)?;
    crate::kazumi_media::resolve_page(&request.page_url, &request.headers, REQUEST_TIMEOUT)
}

fn value_to_template_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => String::new(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

fn render_query_value(
    value: &Value,
    variables: &HashMap<String, Value>,
) -> Result<String, SourceError> {
    match value {
        Value::String(text) => {
            if let Some(name) = exact_variable_name(text) {
                let variable = variables
                    .get(name)
                    .ok_or_else(|| parse_error(format!("缺少模板变量 @{name}")))?;
                Ok(value_to_template_text(variable))
            } else {
                render_template(text, variables, false)
            }
        }
        other => Ok(value_to_template_text(&render_body_value(
            other, variables,
        )?)),
    }
}

fn render_body_value(
    value: &Value,
    variables: &HashMap<String, Value>,
) -> Result<Value, SourceError> {
    match value {
        Value::String(text) => {
            if let Some(name) = exact_variable_name(text) {
                return variables
                    .get(name)
                    .cloned()
                    .ok_or_else(|| parse_error(format!("缺少模板变量 @{name}")));
            }
            Ok(Value::String(render_template(text, variables, false)?))
        }
        Value::Array(items) => {
            let mut rendered = Vec::with_capacity(items.len());
            for item in items {
                rendered.push(render_body_value(item, variables)?);
            }
            Ok(Value::Array(rendered))
        }
        Value::Object(map) => {
            let mut rendered = serde_json::Map::new();
            for (key, item) in map {
                rendered.insert(key.clone(), render_body_value(item, variables)?);
            }
            Ok(Value::Object(rendered))
        }
        other => Ok(other.clone()),
    }
}

fn exact_variable_name(text: &str) -> Option<&str> {
    let name = text.strip_prefix('@')?;
    let mut chars = name.chars();
    let first = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    if !chars.all(|character| character.is_ascii_alphanumeric() || character == '_') {
        return None;
    }
    Some(name)
}

fn render_template(
    template: &str,
    variables: &HashMap<String, Value>,
    encode: bool,
) -> Result<String, SourceError> {
    let mut output = String::with_capacity(template.len());
    let mut index = 0usize;
    while let Some(relative) = template[index..].find('@') {
        let at = index + relative;
        output.push_str(&template[index..at]);
        let previous_valid = template[..at]
            .chars()
            .next_back()
            .is_none_or(|character| !(character.is_ascii_alphanumeric() || character == '_'));
        let after = &template[at + 1..];
        let first_valid = after
            .chars()
            .next()
            .is_some_and(|character| character.is_ascii_alphabetic() || character == '_');
        if !previous_valid || !first_valid {
            output.push('@');
            index = at + 1;
            continue;
        }
        let name_len = after
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
            .count();
        let name = &after[..name_len];
        let Some(value) = variables.get(name) else {
            return Err(parse_error(format!("缺少模板变量 @{name}")));
        };
        let text = value_to_template_text(value);
        if encode {
            output.push_str(&utf8_percent_encode(&text, COMPONENT_ENCODE_SET).to_string());
        } else {
            output.push_str(&text);
        }
        index = at + 1 + name_len;
    }
    output.push_str(&template[index..]);
    Ok(output)
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn normalize_title(text: &str) -> String {
    text.chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(|character| character.to_lowercase())
        .collect()
}

fn title_matches(entry_name: &str, titles: &[&str]) -> bool {
    if crate::title::matches_titles(entry_name, titles.iter().copied()) {
        return true;
    }
    let entry = normalize_title(entry_name);
    if entry.is_empty() {
        return false;
    }
    titles.iter().any(|title| {
        let normalized = normalize_title(title);
        !normalized.is_empty() && entry == normalized
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MatchedEpisode {
    number: u32,
    range_key: Option<String>,
    full_collection: bool,
}

fn episode_match(name: &str, position: usize, targets: &[u32]) -> Option<MatchedEpisode> {
    let label = name.trim();
    if label.is_empty() || is_extra_label(label) {
        return None;
    }

    let (parsed, key) = crate::title::parse_episode(label);
    if let Some(episode) = parsed.filter(|value| *value > 0) {
        if key.contains('-') {
            if let Some((start, end)) = range_bounds(&key) {
                let number = choose_range_target(start, end, targets)?;
                return Some(MatchedEpisode {
                    number,
                    range_key: Some(key),
                    full_collection: false,
                });
            }
        }
        if targets.is_empty() || targets.contains(&episode) {
            return Some(MatchedEpisode {
                number: episode,
                range_key: None,
                full_collection: false,
            });
        }
        return None;
    }

    if let Some((start, end)) = numeric_range(label) {
        let number = choose_range_target(start, end, targets)?;
        return Some(MatchedEpisode {
            number,
            range_key: Some(format!("{start}-{end}")),
            full_collection: false,
        });
    }

    if let Some(episode) = plain_episode_number(label) {
        if targets.is_empty() || targets.contains(&episode) {
            return Some(MatchedEpisode {
                number: episode,
                range_key: None,
                full_collection: false,
            });
        }
        return None;
    }

    if crate::title::is_full_collection(label) {
        let number = if targets.is_empty() {
            1
        } else {
            *targets.first()?
        };
        return Some(MatchedEpisode {
            number,
            range_key: None,
            full_collection: true,
        });
    }

    if is_main_feature_label(label) {
        if targets.is_empty() || targets.contains(&1) {
            return Some(MatchedEpisode {
                number: 1,
                range_key: None,
                full_collection: false,
            });
        }
        return None;
    }

    let fallback = u32::try_from(position.max(1)).ok()?;
    if targets.is_empty() || targets.contains(&fallback) {
        Some(MatchedEpisode {
            number: fallback,
            range_key: None,
            full_collection: false,
        })
    } else {
        None
    }
}

fn range_bounds(key: &str) -> Option<(u32, u32)> {
    let first = key.split('+').next()?;
    let (start, end) = first.split_once('-')?;
    let start = start.trim().parse::<u32>().ok()?;
    let end = end.trim().parse::<u32>().ok()?;
    (start > 0 && start <= end).then_some((start, end))
}

fn choose_range_target(start: u32, end: u32, targets: &[u32]) -> Option<u32> {
    if targets.is_empty() {
        return Some(start);
    }
    targets
        .iter()
        .copied()
        .find(|target| start <= *target && *target <= end)
}

fn numeric_range_regex() -> &'static Regex {
    static RANGE: OnceLock<Regex> = OnceLock::new();
    RANGE.get_or_init(|| {
        Regex::new(
            r"^\s*(?:第\s*)?(\d{1,4})\s*[-~–—至到]\s*(?:第\s*)?(\d{1,4})\s*(?:[集话話回期])?\s*$",
        )
        .expect("Kazumi 集数范围正则有效")
    })
}

fn numeric_range(label: &str) -> Option<(u32, u32)> {
    let captures = numeric_range_regex().captures(label)?;
    let start = captures.get(1)?.as_str().parse::<u32>().ok()?;
    let end = captures.get(2)?.as_str().parse::<u32>().ok()?;
    (start > 0 && start <= end).then_some((start, end))
}

fn plain_episode_number(label: &str) -> Option<u32> {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return None;
    }
    let stripped = trimmed.strip_prefix('第').unwrap_or(trimmed).trim();
    if let Ok(number) = stripped.parse::<u32>() {
        return (number > 0).then_some(number);
    }
    for suffix in ['集', '话', '話', '回', '期'] {
        if let Some(rest) = stripped.strip_suffix(suffix) {
            if let Ok(number) = rest.trim().parse::<u32>() {
                return (number > 0).then_some(number);
            }
        }
    }
    let lower = trimmed.to_ascii_lowercase();
    for prefix in ["episode", "ep", "e"] {
        if let Some(after) = lower.strip_prefix(prefix) {
            let digits: String = after
                .chars()
                .skip_while(|character| !character.is_ascii_digit())
                .take_while(|character| character.is_ascii_digit())
                .collect();
            if let Ok(number) = digits.parse::<u32>() {
                if number > 0 {
                    return Some(number);
                }
            }
        }
    }
    None
}

fn is_main_feature_label(label: &str) -> bool {
    let lower = label.trim().to_ascii_lowercase();
    label.contains("正片")
        || label.contains("完整版")
        || label.contains("高清")
        || label.contains("超清")
        || matches!(
            lower.as_str(),
            "hd" | "hd中字" | "hd高清" | "movie" | "film" | "play" | "main"
        )
}

fn is_extra_label(label: &str) -> bool {
    let lower = label.to_ascii_lowercase();
    for marker in [
        "预告",
        "預告",
        "番外",
        "特别篇",
        "特別篇",
        "特典",
        "花絮",
        "总集篇",
        "総集編",
    ] {
        if lower.contains(marker) {
            return true;
        }
    }
    lower
        .split(|character: char| !character.is_ascii_alphanumeric())
        .any(|token| {
            matches!(
                token,
                "pv" | "sp" | "op" | "ed" | "ova" | "oad" | "ncop" | "nced" | "trailer"
            ) || ["pv", "sp", "op", "ed", "ova", "oad"]
                .into_iter()
                .any(|prefix| {
                    token.strip_prefix(prefix).is_some_and(|rest| {
                        !rest.is_empty() && rest.chars().all(|character| character.is_ascii_digit())
                    })
                })
        })
}

#[derive(Debug, Clone)]
struct XPathStep {
    descendant: bool,
    axis: Option<String>,
    test: XTest,
    predicates: Vec<String>,
}

#[derive(Debug, Clone)]
enum XTest {
    ElementName(String),
    AnyElement,
    AnyNode,
    Text,
    Attribute(String),
}

#[derive(Clone)]
enum XMatch<'a> {
    Element(ElementRef<'a>),
    Attr(ElementRef<'a>, String, String),
    Text(ElementRef<'a>, String),
}

impl<'a> XMatch<'a> {
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Element(left), Self::Element(right)) => left == right,
            (
                Self::Attr(left, left_name, left_value),
                Self::Attr(right, right_name, right_value),
            ) => left == right && left_name == right_name && left_value == right_value,
            (Self::Text(left, left_text), Self::Text(right, right_text)) => {
                left == right && left_text == right_text
            }
            _ => false,
        }
    }
}

fn xmatch_element<'a>(value: &XMatch<'a>) -> Option<ElementRef<'a>> {
    match value {
        XMatch::Element(element) => Some(*element),
        XMatch::Attr(element, _, _) => Some(*element),
        XMatch::Text(element, _) => Some(*element),
    }
}

fn xmatch_href(value: &XMatch<'_>) -> String {
    match value {
        XMatch::Attr(_, name, value) => {
            if name.eq_ignore_ascii_case("href") || name.eq_ignore_ascii_case("src") {
                value.clone()
            } else {
                String::new()
            }
        }
        XMatch::Element(element) => element
            .attr("href")
            .or_else(|| element.attr("src"))
            .unwrap_or_default()
            .to_owned(),
        XMatch::Text(_, _) => String::new(),
    }
}

fn first_xpath_text(matches: &[XMatch<'_>]) -> String {
    for value in matches {
        let text = match value {
            XMatch::Element(element) => element_text(*element),
            XMatch::Attr(_, _, value) => value.clone(),
            XMatch::Text(_, text) => text.clone(),
        };
        let text = text.trim();
        if !text.is_empty() {
            return text.to_owned();
        }
    }
    String::new()
}

fn first_xpath_source(matches: &[XMatch<'_>]) -> String {
    for value in matches {
        let text = xmatch_href(value);
        let text = text.trim();
        if !text.is_empty() {
            return text.to_owned();
        }
    }
    String::new()
}

fn push_unique<'a>(matches: &mut Vec<XMatch<'a>>, value: XMatch<'a>) {
    if !matches.iter().any(|existing| existing.same(&value)) {
        matches.push(value);
    }
}

fn element_text(element: ElementRef<'_>) -> String {
    element.text().collect::<Vec<_>>().join("")
}

fn eval_xpath<'a>(
    context: ElementRef<'a>,
    expression: &str,
) -> Result<Vec<XMatch<'a>>, SourceError> {
    let expression = expression.trim();
    if expression.is_empty() {
        return Err(parse_error("XPath 不能为空"));
    }
    let groups = split_top_level(expression, '|');
    let mut result = Vec::new();
    for group in groups {
        let group = group.trim();
        if group.is_empty() {
            continue;
        }
        let steps = parse_xpath_steps(group)?;
        let mut current = vec![XMatch::Element(context)];
        for step in steps {
            if current.is_empty() {
                break;
            }
            current = apply_xpath_step(&current, &step)?;
        }
        for value in current {
            push_unique(&mut result, value);
        }
    }
    Ok(result)
}

fn split_top_level(input: &str, separator: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    for (index, character) in input.char_indices() {
        if let Some(active) = quote {
            if character == active {
                quote = None;
            }
            continue;
        }
        match character {
            '\'' | '"' => quote = Some(character),
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if character == separator && depth == 0 => {
                parts.push(&input[start..index]);
                start = index + character.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(&input[start..]);
    parts
}

fn parse_xpath_steps(group: &str) -> Result<Vec<XPathStep>, SourceError> {
    let chars: Vec<char> = group.trim().chars().collect();
    let mut index = 0usize;
    while index < chars.len() && chars[index].is_whitespace() {
        index += 1;
    }
    let mut descendant = false;
    if index + 3 <= chars.len()
        && chars[index] == '.'
        && chars[index + 1] == '/'
        && chars[index + 2] == '/'
    {
        index += 3;
        descendant = true;
    } else if index + 2 <= chars.len() && chars[index] == '/' && chars[index + 1] == '/' {
        index += 2;
        descendant = true;
    } else if index + 2 <= chars.len() && chars[index] == '.' && chars[index + 1] == '/' {
        index += 2;
    } else if index < chars.len() && chars[index] == '/' {
        index += 1;
    }
    let mut steps = Vec::new();
    let mut segment = String::new();
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    while index < chars.len() {
        let character = chars[index];
        if let Some(active) = quote {
            segment.push(character);
            if character == active {
                quote = None;
            }
            index += 1;
            continue;
        }
        match character {
            '\'' | '"' => {
                quote = Some(character);
                segment.push(character);
                index += 1;
            }
            '[' => {
                depth += 1;
                segment.push(character);
                index += 1;
            }
            ']' => {
                depth = depth.saturating_sub(1);
                segment.push(character);
                index += 1;
            }
            '/' if depth == 0 => {
                let trimmed = segment.trim();
                if !trimmed.is_empty() {
                    steps.push(parse_xpath_step(trimmed, descendant)?);
                }
                segment.clear();
                if index + 1 < chars.len() && chars[index + 1] == '/' {
                    descendant = true;
                    index += 2;
                } else {
                    descendant = false;
                    index += 1;
                }
            }
            _ => {
                segment.push(character);
                index += 1;
            }
        }
    }
    let trimmed = segment.trim();
    if !trimmed.is_empty() {
        steps.push(parse_xpath_step(trimmed, descendant)?);
    }
    if steps.is_empty() {
        return Err(parse_error(format!("XPath 不能为空：{group}")));
    }
    Ok(steps)
}

fn parse_xpath_step(raw: &str, descendant: bool) -> Result<XPathStep, SourceError> {
    let (test_text, predicates) = split_xpath_predicates(raw)?;
    let mut test_text = test_text.trim().to_owned();
    let mut axis = None;
    if let Some(position) = test_text.find("::") {
        let name = test_text[..position].trim().to_ascii_lowercase();
        test_text = test_text[position + 2..].trim().to_owned();
        axis = Some(name);
    }
    let test = if test_text == "*" {
        XTest::AnyElement
    } else if test_text == "." {
        axis = Some("self".to_owned());
        XTest::AnyElement
    } else if test_text == ".." {
        axis = Some("parent".to_owned());
        XTest::AnyElement
    } else if test_text == "text()" || test_text == "string()" {
        XTest::Text
    } else if test_text == "node()" {
        XTest::AnyNode
    } else if let Some(attribute) = test_text.strip_prefix('@') {
        XTest::Attribute(attribute.trim().to_owned())
    } else if test_text.is_empty() {
        XTest::AnyElement
    } else {
        XTest::ElementName(test_text.to_ascii_lowercase())
    };
    if axis.as_deref() == Some("attribute") {
        let attribute = match &test {
            XTest::ElementName(name) => name.clone(),
            XTest::AnyElement => "*".to_owned(),
            _ => return Err(parse_error(format!("不支持的 attribute 轴：{raw}"))),
        };
        return Ok(XPathStep {
            descendant: false,
            axis: Some("self".to_owned()),
            test: XTest::Attribute(attribute),
            predicates,
        });
    }
    Ok(XPathStep {
        descendant,
        axis,
        test,
        predicates,
    })
}

fn split_xpath_predicates(raw: &str) -> Result<(String, Vec<String>), SourceError> {
    let chars: Vec<char> = raw.chars().collect();
    let mut test = String::new();
    let mut predicates = Vec::new();
    let mut index = 0usize;
    while index < chars.len() {
        let character = chars[index];
        if character == '[' {
            let mut depth = 1usize;
            let mut quote: Option<char> = None;
            let mut content = String::new();
            index += 1;
            while index < chars.len() {
                let current = chars[index];
                if let Some(active) = quote {
                    content.push(current);
                    if current == active {
                        quote = None;
                    }
                } else if current == '\'' || current == '"' {
                    quote = Some(current);
                    content.push(current);
                } else if current == '[' {
                    depth += 1;
                    content.push(current);
                } else if current == ']' {
                    depth -= 1;
                    if depth == 0 {
                        index += 1;
                        break;
                    }
                    content.push(current);
                } else {
                    content.push(current);
                }
                index += 1;
            }
            if depth != 0 {
                return Err(parse_error(format!("XPath 谓词缺少 ]：{raw}")));
            }
            predicates.push(content.trim().to_owned());
            continue;
        }
        test.push(character);
        index += 1;
    }
    Ok((test.trim().to_owned(), predicates))
}

fn apply_xpath_step<'a>(
    current: &[XMatch<'a>],
    step: &XPathStep,
) -> Result<Vec<XMatch<'a>>, SourceError> {
    match &step.test {
        XTest::Attribute(name) => {
            let mut matches = Vec::new();
            for value in current {
                let Some(element) = xmatch_element(value) else {
                    continue;
                };
                let mut contexts = vec![element];
                if step.descendant {
                    contexts.extend(element.descendants().skip(1).filter_map(ElementRef::wrap));
                }
                for context in contexts {
                    if name == "*" {
                        for (attribute_name, attribute_value) in context.value().attrs() {
                            push_unique(
                                &mut matches,
                                XMatch::Attr(
                                    context,
                                    attribute_name.to_string(),
                                    attribute_value.to_string(),
                                ),
                            );
                        }
                    } else if let Some(attribute_value) = context.attr(name) {
                        push_unique(
                            &mut matches,
                            XMatch::Attr(context, name.clone(), attribute_value.to_owned()),
                        );
                    }
                }
            }
            return Ok(matches);
        }
        XTest::Text => {
            let mut matches = Vec::new();
            for value in current {
                let Some(element) = xmatch_element(value) else {
                    continue;
                };
                let mut contexts = vec![element];
                if step.descendant {
                    contexts.extend(element.descendants().skip(1).filter_map(ElementRef::wrap));
                }
                for context in contexts {
                    push_unique(&mut matches, XMatch::Text(context, element_text(context)));
                }
            }
            return Ok(matches);
        }
        _ => {}
    }
    let axis_name = step
        .axis
        .as_deref()
        .unwrap_or(if step.descendant { "" } else { "child" });
    let mut matches = Vec::new();
    for value in current {
        let Some(element) = xmatch_element(value) else {
            continue;
        };
        if axis_name.is_empty() {
            let parents: Vec<ElementRef<'a>> = std::iter::once(element)
                .chain(element.descendants().skip(1).filter_map(ElementRef::wrap))
                .collect();
            for parent in parents {
                let children: Vec<ElementRef<'a>> =
                    parent.children().filter_map(ElementRef::wrap).collect();
                apply_xpath_group(children, step, &mut matches)?;
            }
        } else {
            let candidates = axis_candidates(element, axis_name)?;
            apply_xpath_group(candidates, step, &mut matches)?;
        }
    }
    Ok(matches)
}

fn axis_candidates<'a>(
    element: ElementRef<'a>,
    axis: &str,
) -> Result<Vec<ElementRef<'a>>, SourceError> {
    match axis {
        "self" => Ok(vec![element]),
        "parent" => Ok(element
            .parent()
            .and_then(ElementRef::wrap)
            .into_iter()
            .collect()),
        "child" => Ok(element.children().filter_map(ElementRef::wrap).collect()),
        "descendant" => Ok(element
            .descendants()
            .skip(1)
            .filter_map(ElementRef::wrap)
            .collect()),
        "descendant-or-self" => Ok(std::iter::once(element)
            .chain(element.descendants().skip(1).filter_map(ElementRef::wrap))
            .collect()),
        "ancestor" => {
            let mut ancestors = Vec::new();
            let mut cursor = element.parent();
            while let Some(node) = cursor {
                if let Some(parent) = ElementRef::wrap(node) {
                    ancestors.push(parent);
                }
                cursor = node.parent();
            }
            Ok(ancestors)
        }
        "ancestor-or-self" => {
            let mut ancestors = vec![element];
            let mut cursor = element.parent();
            while let Some(node) = cursor {
                if let Some(parent) = ElementRef::wrap(node) {
                    ancestors.push(parent);
                }
                cursor = node.parent();
            }
            Ok(ancestors)
        }
        "following-sibling" => {
            let mut siblings = Vec::new();
            let mut cursor = element.next_sibling();
            while let Some(node) = cursor {
                if let Some(sibling) = ElementRef::wrap(node) {
                    siblings.push(sibling);
                }
                cursor = node.next_sibling();
            }
            Ok(siblings)
        }
        "preceding-sibling" => {
            let mut siblings = Vec::new();
            let mut cursor = element.prev_sibling();
            while let Some(node) = cursor {
                if let Some(sibling) = ElementRef::wrap(node) {
                    siblings.push(sibling);
                }
                cursor = node.prev_sibling();
            }
            siblings.reverse();
            Ok(siblings)
        }
        other => Err(parse_error(format!("不支持的 XPath 轴：{other}"))),
    }
}

fn apply_xpath_group<'a>(
    candidates: Vec<ElementRef<'a>>,
    step: &XPathStep,
    output: &mut Vec<XMatch<'a>>,
) -> Result<(), SourceError> {
    let mut filtered: Vec<ElementRef<'a>> = candidates
        .into_iter()
        .filter(|element| xpath_element_matches(*element, &step.test))
        .collect();
    for predicate in &step.predicates {
        let total = filtered.len();
        let mut next = Vec::with_capacity(total);
        for (index, element) in filtered.into_iter().enumerate() {
            if eval_xpath_predicate(element, predicate, index + 1, total)? {
                next.push(element);
            }
        }
        filtered = next;
    }
    for element in filtered {
        push_unique(output, XMatch::Element(element));
    }
    Ok(())
}

fn xpath_element_matches(element: ElementRef<'_>, test: &XTest) -> bool {
    match test {
        XTest::ElementName(name) => element.value().name().eq_ignore_ascii_case(name),
        XTest::AnyElement | XTest::AnyNode => true,
        XTest::Text | XTest::Attribute(_) => false,
    }
}

fn eval_xpath_predicate(
    element: ElementRef<'_>,
    predicate: &str,
    position: usize,
    length: usize,
) -> Result<bool, SourceError> {
    let predicate = predicate.trim();
    if predicate.is_empty() {
        return Ok(true);
    }
    if let Some(parts) = split_top_level_keyword(predicate, " or ") {
        for part in parts {
            if eval_xpath_predicate(element, part, position, length)? {
                return Ok(true);
            }
        }
        return Ok(false);
    }
    if let Some(parts) = split_top_level_keyword(predicate, " and ") {
        for part in parts {
            if !eval_xpath_predicate(element, part, position, length)? {
                return Ok(false);
            }
        }
        return Ok(true);
    }
    if let Some(inner) = strip_function_call(predicate, "not") {
        return Ok(!eval_xpath_predicate(element, inner, position, length)?);
    }
    if let Ok(number) = predicate.parse::<usize>() {
        return Ok(position == number);
    }
    if predicate
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect::<String>()
        == "last()"
    {
        return Ok(position == length);
    }
    for function in ["contains", "starts-with", "ends-with"] {
        if let Some(body) = strip_function_call(predicate, function) {
            let args = split_top_level(body, ',');
            if args.len() != 2 {
                return Err(parse_error(format!("XPath 函数参数无效：{predicate}")));
            }
            let left = eval_predicate_operand(element, args[0], position, length);
            let right = eval_predicate_operand(element, args[1], position, length);
            let result = match function {
                "contains" => left.contains(right.as_str()),
                "starts-with" => left.starts_with(right.as_str()),
                _ => left.ends_with(right.as_str()),
            };
            return Ok(result);
        }
    }
    if let Some((left, operator, right)) = split_comparison(predicate) {
        let left_value = eval_predicate_operand(element, left, position, length);
        let right_value = eval_predicate_operand(element, right, position, length);
        return Ok(compare_predicate_values(
            &left_value,
            &right_value,
            operator,
        ));
    }
    if let Some(attribute) = predicate.strip_prefix('@') {
        let attribute = attribute.trim();
        if attribute == "*" {
            return Ok(element.value().attrs().next().is_some());
        }
        return Ok(element.attr(attribute).is_some());
    }
    Err(parse_error(format!("不支持的 XPath 谓词：{predicate}")))
}

fn strip_function_call<'a>(input: &'a str, name: &str) -> Option<&'a str> {
    let trimmed = input.trim();
    if trimmed.len() <= name.len() {
        return None;
    }
    if !trimmed.get(..name.len())?.eq_ignore_ascii_case(name) {
        return None;
    }
    let rest = trimmed.get(name.len()..)?.trim_start();
    if !rest.starts_with('(') || !rest.ends_with(')') {
        return None;
    }
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    for (index, character) in rest.char_indices() {
        if let Some(active) = quote {
            if character == active {
                quote = None;
            }
            continue;
        }
        match character {
            '\'' | '"' => quote = Some(character),
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 && index + character.len_utf8() != rest.len() {
                    return None;
                }
            }
            _ => {}
        }
    }
    (depth == 0).then(|| &rest[1..rest.len() - 1])
}

fn split_top_level_keyword<'a>(input: &'a str, keyword: &str) -> Option<Vec<&'a str>> {
    let entries: Vec<(usize, char)> = input.char_indices().collect();
    let keyword_chars: Vec<char> = keyword.chars().collect();
    if keyword_chars.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut index = 0usize;
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    while index < entries.len() {
        let (byte_index, character) = entries[index];
        if let Some(active) = quote {
            if character == active {
                quote = None;
            }
            index += 1;
            continue;
        }
        match character {
            '\'' | '"' => {
                quote = Some(character);
                index += 1;
            }
            '(' | '[' => {
                depth += 1;
                index += 1;
            }
            ')' | ']' => {
                depth -= 1;
                index += 1;
            }
            _ if depth == 0 && index + keyword_chars.len() <= entries.len() => {
                let matched = keyword_chars.iter().enumerate().all(|(offset, expected)| {
                    entries[index + offset].1.eq_ignore_ascii_case(expected)
                });
                if matched {
                    parts.push(input[start..byte_index].trim());
                    index += keyword_chars.len();
                    start = if index < entries.len() {
                        entries[index].0
                    } else {
                        input.len()
                    };
                    continue;
                }
                index += 1;
            }
            _ => index += 1,
        }
    }
    if parts.is_empty() {
        return None;
    }
    parts.push(input[start..].trim());
    Some(parts)
}

fn split_comparison(input: &str) -> Option<(&str, &'static str, &str)> {
    let entries: Vec<(usize, char)> = input.char_indices().collect();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut index = 0usize;
    while index < entries.len() {
        let (byte_index, character) = entries[index];
        if let Some(active) = quote {
            if character == active {
                quote = None;
            }
            index += 1;
            continue;
        }
        match character {
            '\'' | '"' => {
                quote = Some(character);
                index += 1;
            }
            '(' | '[' => {
                depth += 1;
                index += 1;
            }
            ')' | ']' => {
                depth -= 1;
                index += 1;
            }
            _ if depth == 0 => {
                let next = entries.get(index + 1).map(|entry| entry.1);
                let operator = match (character, next) {
                    ('!', Some('=')) => Some(("!=", 2usize)),
                    ('>', Some('=')) => Some((">=", 2usize)),
                    ('<', Some('=')) => Some(("<=", 2usize)),
                    ('*', Some('=')) => Some(("*=", 2usize)),
                    ('^', Some('=')) => Some(("^=", 2usize)),
                    ('$', Some('=')) => Some(("$=", 2usize)),
                    ('~', Some('=')) => Some(("~=", 2usize)),
                    ('=', _) => Some(("=", 1usize)),
                    ('>', _) => Some((">", 1usize)),
                    ('<', _) => Some(("<", 1usize)),
                    _ => None,
                };
                if let Some((operator, width)) = operator {
                    let right_start = if width == 2 {
                        entries
                            .get(index + 2)
                            .map(|entry| entry.0)
                            .unwrap_or(input.len())
                    } else {
                        entries
                            .get(index + 1)
                            .map(|entry| entry.0)
                            .unwrap_or(input.len())
                    };
                    return Some((
                        input[..byte_index].trim(),
                        operator,
                        input[right_start..].trim(),
                    ));
                }
                index += 1;
            }
            _ => index += 1,
        }
    }
    None
}

fn eval_predicate_operand(
    element: ElementRef<'_>,
    operand: &str,
    position: usize,
    length: usize,
) -> String {
    let operand = operand.trim();
    if let Some(unquoted) = unquote_literal(operand) {
        return unquoted;
    }
    let compact: String = operand
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    match compact.as_str() {
        "position()" => return position.to_string(),
        "last()" => return length.to_string(),
        "text()" | "string()" | "." => return element_text(element).trim().to_owned(),
        _ => {}
    }
    if let Some(attribute) = compact.strip_prefix('@') {
        return element.attr(attribute).unwrap_or_default().to_owned();
    }
    operand.to_owned()
}

fn unquote_literal(text: &str) -> Option<String> {
    let trimmed = text.trim();
    let first = trimmed.chars().next()?;
    let last = trimmed.chars().next_back()?;
    if !matches!(first, '\'' | '"') || first != last || trimmed.len() < 2 {
        return None;
    }
    Some(trimmed[first.len_utf8()..trimmed.len() - last.len_utf8()].to_owned())
}

fn compare_predicate_values(left: &str, right: &str, operator: &str) -> bool {
    match operator {
        "=" => left == right,
        "!=" => left != right,
        "~=" => left.split_whitespace().any(|part| part == right),
        "*=" => left.contains(right),
        "^=" => left.starts_with(right),
        "$=" => left.ends_with(right),
        ">" | ">=" | "<" | "<=" => {
            let (Ok(left), Ok(right)) = (left.parse::<f64>(), right.parse::<f64>()) else {
                return false;
            };
            match operator {
                ">" => left > right,
                ">=" => left >= right,
                "<" => left < right,
                _ => left <= right,
            }
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn season_search_falls_back_to_base_title_and_prefers_matching_season() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let base = server.base_url();
        let original = server.mock(|when, then| {
            when.method(GET)
                .path("/search")
                .query_param("wd", "葬送的芙莉莲 第二季");
            then.status(200).body("<html></html>");
        });
        let fallback = server.mock(|when, then| {
            when.method(GET)
                .path("/search")
                .query_param("wd", "葬送的芙莉莲");
            then.status(200).body(
                r#"<html><body>
                <div class="item"><a class="name" href="/v/1">葬送的芙莉莲</a></div>
                <div class="item"><a class="name" href="/v/2">葬送的芙莉莲 第二季</a></div>
                </body></html>"#,
            );
        });
        let season1 = server.mock(|when, then| {
            when.method(GET).path("/v/1");
            then.status(200)
                .body(r#"<html><body><a href="/play/1-1">第1集</a></body></html>"#);
        });
        let season2 = server.mock(|when, then| {
            when.method(GET).path("/v/2");
            then.status(200)
                .body(r#"<html><body><a href="/play/2-1">第1集</a></body></html>"#);
        });
        let rule = KazumiRule::from_value(&json!({
            "api": 5,
            "name": "季数测试",
            "version": "1",
            "baseURL": format!("{base}/"),
            "searchMode": "xpath",
            "chapterMode": "xpath",
            "searchURL": format!("{base}/search?wd=@keyword"),
            "searchList": "//div[@class='item']",
            "searchName": ".//a",
            "searchResult": ".//a",
            "chapterRoads": "",
            "chapterResult": "//a"
        }))
        .expect("rule");
        let provider = build_provider("kz:season", &rule).expect("provider");
        let outcome = provider
            .search(&SourceQuery {
                bgm_id: 0,
                episode: Some(1),
                alternate_episode: None,
                episode_offset: 0,
                titles: vec!["葬送的芙莉莲 第二季".to_owned()],
            })
            .expect("search");
        original.assert_calls(1);
        fallback.assert_calls(1);
        season2.assert_calls(1);
        season1.assert_calls(0);
        assert_eq!(outcome.releases.len(), 1);
        let release = &outcome.releases[0];
        assert_eq!(release.anime_title, "葬送的芙莉莲 第二季");
        assert_eq!(
            release.stream.as_ref().expect("stream").subject_url,
            format!("{base}/v/2")
        );
    }

    #[test]
    fn subject_page_url_resolves_detail_page_and_falls_back_to_homepage() {
        let xpath_rule = KazumiRule::from_value(&json!({
            "api": 5,
            "type": "anime",
            "name": "详情页测试",
            "version": "1",
            "baseURL": "https://example.test/anime/",
            "searchMode": "xpath"
        }))
        .expect("xpath rule");
        assert_eq!(
            subject_page_url(&xpath_rule, "/v/42"),
            "https://example.test/v/42"
        );
        assert_eq!(
            subject_page_url(&xpath_rule, ""),
            "https://example.test/anime/"
        );

        let api_rule = KazumiRule::from_value(&json!({
            "api": 5,
            "type": "anime",
            "name": "API 测试",
            "version": "1",
            "baseURL": "https://api.example.test/",
            "searchMode": "api"
        }))
        .expect("api rule");
        assert_eq!(
            subject_page_url(&api_rule, "subject-id-only"),
            "https://api.example.test/"
        );
        assert_eq!(
            subject_page_url(&api_rule, "https://www.example.test/anime/7"),
            "https://www.example.test/anime/7"
        );
        assert_eq!(
            subject_page_url(&api_rule, "/anime/8"),
            "https://api.example.test/anime/8"
        );
    }

    #[test]
    fn validates_minimal_rule_and_rejects_high_api_level() {
        let rule = json!({
            "api": "10",
            "type": "anime",
            "name": "Demo",
            "version": "1.0",
            "baseURL": "https://example.test/",
            "searchMode": "xpath",
            "chapterMode": "xpath"
        });
        let parsed = KazumiRule::from_value(&rule).expect("valid rule");
        assert_eq!(parsed.name(), "Demo");
        assert_eq!(parsed.api(), 10);
        assert_eq!(parsed.search_mode(), "xpath");

        let mut too_high = rule.clone();
        too_high["api"] = json!("11");
        assert!(KazumiRule::from_value(&too_high).is_err());

        let mut unnamed = rule;
        unnamed["name"] = json!("");
        assert!(KazumiRule::from_value(&unnamed).is_err());
    }

    #[test]
    fn xpath_extracts_search_items_and_chapters_relative_to_context() {
        let html = Html::parse_document(
            r##"<html><body>
                <div class="search-list">
                    <div class="item"><a href="/detail/1">Demo Show</a></div>
                </div>
            </body></html>"##,
        );
        let root = html.root_element();
        let items = eval_xpath(root, "//div[contains(@class,'search-list')]/div").unwrap();
        assert_eq!(items.len(), 1);
        let item = xmatch_element(&items[0]).unwrap();
        let names = eval_xpath(item, "//a").unwrap();
        assert_eq!(first_xpath_text(&names), "Demo Show");
        let sources = eval_xpath(item, "//a/@href").unwrap();
        assert_eq!(first_xpath_source(&sources), "/detail/1");

        let detail = Html::parse_document(
            r##"<html><body>
                <ul class="playlist"><li><a href="/play/1-1.html">第1集</a></li>
                <li><a href="/play/1-2.html">第2集</a></li></ul>
            </body></html>"##,
        );
        let root = detail.root_element();
        let roads = eval_xpath(root, "//ul[starts-with(@class,'playlist')]").unwrap();
        assert_eq!(roads.len(), 1);
        let road = xmatch_element(&roads[0]).unwrap();
        let episodes = eval_xpath(road, ".//a[contains(@href, '/play/')]").unwrap();
        assert_eq!(episodes.len(), 2);
        assert_eq!(first_xpath_text(&episodes[0..1]), "第1集");
        assert_eq!(first_xpath_source(&episodes[1..2]), "/play/1-2.html");
    }

    #[test]
    fn resolves_direct_media_with_rule_headers() {
        let rule = json!({
            "api": "10",
            "name": "Demo",
            "baseURL": "https://example.test/",
            "userAgent": "DemoAgent/1.0",
            "referer": "https://example.test/play/"
        });
        let stream = StreamRelease {
            source_ref: "kz:demo".to_owned(),
            factory_id: "kazumi".to_owned(),
            token: json!({
                "page_url": "https://cdn.example.test/video.m3u8",
                "headers": {
                    "Referer": "https://example.test/play/",
                    "User-Agent": "DemoAgent/1.0"
                }
            }),
            ..StreamRelease::default()
        };
        let target = resolve_stream(&rule, &stream).expect("direct target");
        assert_eq!(target.url, "https://cdn.example.test/video.m3u8");
        assert!(target
            .headers
            .iter()
            .any(|(name, value)| name == "User-Agent" && value == "DemoAgent/1.0"));
    }

    #[test]
    fn playback_headers_only_send_explicit_referer() {
        let rule = KazumiRule::from_value(&json!({
            "api": "10",
            "name": "Demo",
            "baseURL": "https://example.test/",
            "userAgent": "DemoAgent/1.0"
        }))
        .expect("valid rule");

        let headers = playback_headers(&rule);
        assert!(headers
            .iter()
            .any(|(name, value)| name == "User-Agent" && value == "DemoAgent/1.0"));
        assert!(!headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("referer")));
        assert_eq!(
            playback_headers_value(&rule),
            json!({"User-Agent": "DemoAgent/1.0"})
        );
    }

    #[test]
    fn playback_headers_keep_explicit_referer() {
        let rule = KazumiRule::from_value(&json!({
            "api": "10",
            "name": "Demo",
            "baseURL": "https://example.test/",
            "referer": "https://example.test/play/"
        }))
        .expect("valid rule");

        let headers = playback_headers(&rule);
        assert!(headers
            .iter()
            .any(|(name, value)| name == "Referer" && value == "https://example.test/play/"));
        assert_eq!(
            playback_headers_value(&rule),
            json!({"Referer": "https://example.test/play/"})
        );
    }

    #[test]
    fn parses_delimited_chapter_url_template() {
        let config = ApiChapterConfig {
            request: parse_api_request(None),
            format: "delimited".to_owned(),
            road_names_path: "$.from".to_owned(),
            road_episodes_path: "$.urls".to_owned(),
            road_separator: "$$$".to_owned(),
            episode_separator: "#".to_owned(),
            field_separator: "$".to_owned(),
            episode_page: Some(ApiEpisodePageConfig {
                url: "https://example.test/play/@source-@episodeNumber-@roadNumber.html".to_owned(),
                query: Vec::new(),
            }),
            ..ApiChapterConfig::default()
        };
        let document = json!({
            "from": "线路A",
            "urls": "第1集$1-1#第2集$1-2"
        });
        let mut variables = HashMap::new();
        variables.insert("source".to_owned(), json!("42"));
        let roads =
            parse_delimited_chapters(&document, &config, &variables, "https://example.test/")
                .expect("chapters");
        assert_eq!(roads.len(), 1);
        assert_eq!(roads[0].name, "线路A");
        assert_eq!(roads[0].episodes.len(), 2);
        assert_eq!(
            roads[0].episodes[0].url,
            "https://example.test/play/42-1-1.html"
        );
        assert_eq!(
            roads[0].episodes[1].url,
            "https://example.test/play/42-2-1.html"
        );
    }
}
