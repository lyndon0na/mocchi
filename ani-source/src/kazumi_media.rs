//! Kazumi 规则播放页的静态媒体地址解析。
//!
//! 不启动 WebView、不执行页面脚本，只通过 HTTP 与通用 HTML / 脚本内容提取
//! 直链（m3u8 / mp4 等）、嵌套 iframe 与常见播放器配置。无法静态解析的页面
//! 会明确报错，交给调用方提示需要 WebView 嗅探。

use std::collections::{HashSet, VecDeque};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use percent_encoding::percent_decode_str;
use regex::Regex;
use scraper::{Html, Selector};
use serde_json::Value;
use ureq::ResponseExt;
use url::Url;

use crate::{SourceError, StreamTarget};

const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";
const MAX_PAGES: usize = 4;
const MAX_DEPTH: usize = 3;
const MAX_BODY_BYTES: u64 = 2 * 1024 * 1024;
const MEDIA_EXTENSIONS: [&str; 5] = [".m3u8", ".mp4", ".webm", ".mkv", ".flv"];

/// 解析 Kazumi 规则最终给出的播放页或媒体地址。
pub fn resolve_page(
    url: &str,
    headers: &[(String, String)],
    timeout: Duration,
) -> Result<StreamTarget, SourceError> {
    let start = parse_http_url(url)?;
    let headers = effective_headers(headers);
    if is_media_url(&start) {
        return Ok(StreamTarget {
            url: url.trim().to_owned(),
            headers,
        });
    }

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(timeout.max(Duration::from_millis(1))))
        .build()
        .into();
    let deadline = Instant::now() + timeout;

    let mut queue = VecDeque::from([(start.clone(), 0usize, None::<Url>)]);
    let mut visited = HashSet::new();
    let mut fallback_media = Vec::new();
    let mut requests = 0usize;
    let mut successes = 0usize;
    let mut last_error = None;

    while let Some((page_url, depth, referer)) = queue.pop_front() {
        if requests >= MAX_PAGES {
            break;
        }
        if !visited.insert(page_url.to_string()) {
            continue;
        }
        requests += 1;

        let fetched = match fetch_page(&agent, &page_url, &headers, referer.as_ref(), deadline) {
            Ok(fetched) => fetched,
            Err(error) => {
                last_error = Some(error);
                continue;
            }
        };
        successes += 1;

        let page = match fetched {
            FetchOutcome::Media(media_url) => {
                return Ok(StreamTarget {
                    url: media_url.to_string(),
                    headers,
                });
            }
            FetchOutcome::Page(page) => page,
        };

        let links = extract_page_links(&page.body, &page.final_url);
        if let Some(media_url) = pick_best_media(&links.high_media) {
            return Ok(StreamTarget {
                url: media_url,
                headers,
            });
        }
        for media_url in links.low_media {
            if !fallback_media.contains(&media_url) {
                fallback_media.push(media_url);
            }
        }
        if depth < MAX_DEPTH {
            for next in links.high_pages {
                if !visited.contains(next.as_str()) {
                    queue.push_back((next, depth + 1, Some(page.final_url.clone())));
                }
            }
        }
    }

    if let Some(media_url) = pick_best_media(&fallback_media) {
        return Ok(StreamTarget {
            url: media_url,
            headers,
        });
    }

    if successes == 0 {
        return Err(last_error.unwrap_or_else(|| {
            SourceError::Parse("无法访问 Kazumi 播放页".to_owned())
        }));
    }

    Err(SourceError::Parse(
        "该 Kazumi 规则需要 WebView 嗅探，静态页面未找到视频地址".to_owned(),
    ))
}

struct FetchedPage {
    final_url: Url,
    body: String,
}

enum FetchOutcome {
    Media(Url),
    Page(FetchedPage),
}

fn fetch_page(
    agent: &ureq::Agent,
    url: &Url,
    headers: &[(String, String)],
    referer: Option<&Url>,
    deadline: Instant,
) -> Result<FetchOutcome, SourceError> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(SourceError::Timeout);
    }

    let mut request = agent.get(url.as_str());
    for (name, value) in headers {
        request = request.header(name.as_str(), value.as_str());
    }
    if let Some(referer) = referer {
        if !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("referer"))
        {
            request = request.header("referer", referer.as_str());
        }
    }
    let request = request.config().timeout_global(Some(remaining)).build();
    let mut response = request.call().map_err(map_ureq_error)?;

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

    let final_url = response
        .get_uri()
        .to_string()
        .parse::<Url>()
        .ok()
        .filter(is_http_url)
        .unwrap_or_else(|| url.clone());
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();

    if is_media_url(&final_url) || is_media_content_type(&content_type) {
        return Ok(FetchOutcome::Media(final_url));
    }

    let bytes = response
        .body_mut()
        .with_config()
        .limit(MAX_BODY_BYTES)
        .read_to_vec()
        .map_err(|error| match error {
            ureq::Error::BodyExceedsLimit(_) => {
                SourceError::Parse("播放页响应过大，无法解析".to_owned())
            }
            other => SourceError::Network(other.to_string()),
        })?;
    let body = String::from_utf8_lossy(&bytes).into_owned();
    if body.trim_start().starts_with("#EXTM3U") {
        return Ok(FetchOutcome::Media(final_url));
    }

    Ok(FetchOutcome::Page(FetchedPage { final_url, body }))
}

fn map_ureq_error(error: ureq::Error) -> SourceError {
    match error {
        ureq::Error::Timeout(_) => SourceError::Timeout,
        other => SourceError::Network(other.to_string()),
    }
}

struct PageLinks {
    high_media: Vec<String>,
    high_pages: Vec<Url>,
    low_media: Vec<String>,
}

impl PageLinks {
    fn new() -> Self {
        Self {
            high_media: Vec::new(),
            high_pages: Vec::new(),
            low_media: Vec::new(),
        }
    }

    fn push_media(&mut self, url: String) {
        if !self.high_media.contains(&url) {
            self.high_media.push(url);
        }
    }

    fn push_page(&mut self, url: Url) {
        if !self.high_pages.contains(&url) {
            self.high_pages.push(url);
        }
    }

    fn push_low_media(&mut self, url: String) {
        if !self.low_media.contains(&url) {
            self.low_media.push(url);
        }
    }
}

fn extract_page_links(body: &str, page_url: &Url) -> PageLinks {
    let mut links = PageLinks::new();
    let document = Html::parse_document(body);

    for (selector, attribute, media_only) in [
        ("video[src]", "src", true),
        ("video[data-src]", "data-src", true),
        ("source[src]", "src", true),
        ("source[data-src]", "data-src", true),
        ("iframe[src]", "src", false),
        ("iframe[data-src]", "data-src", false),
        ("frame[src]", "src", false),
        ("embed[src]", "src", false),
        ("object[data]", "data", false),
    ] {
        let Ok(selector) = Selector::parse(selector) else {
            continue;
        };
        for element in document.select(&selector) {
            let Some(raw) = element.value().attr(attribute) else {
                continue;
            };
            let Some(resolved) = resolve_against(page_url, raw) else {
                continue;
            };
            if is_media_url(&resolved) {
                links.push_media(resolved.to_string());
                continue;
            }
            if media_only {
                continue;
            }
            handle_page_candidate(resolved, &mut links);
        }
    }

    if let Some(player) = extract_player_config(body) {
        let primary = decode_encoded_url(&player.url, player.encrypt);
        let fallback = player
            .url_next
            .as_deref()
            .map(|value| decode_encoded_url(value, player.encrypt));
        for decoded in std::iter::once(primary)
            .chain(fallback.filter(|_| player.url.trim().is_empty()))
            .flatten()
        {
            if let Some(resolved) = resolve_against(page_url, &decoded) {
                if is_media_url(&resolved) {
                    links.push_media(resolved.to_string());
                } else {
                    handle_page_candidate(resolved, &mut links);
                }
            }
        }
    }

    scan_embedded_media(body, page_url, &mut links);
    links
}

fn handle_page_candidate(mut page: Url, links: &mut PageLinks) {
    if let Some(media) = media_from_query_params(&page) {
        links.push_media(media);
        return;
    }
    page.set_fragment(None);
    links.push_page(page);
}

fn media_from_query_params(url: &Url) -> Option<String> {
    for (_, value) in url.query_pairs() {
        let decoded = decode_nested_percent(value.as_ref());
        let normalized = unescape_js_like(&decode_html_entities(&decoded));
        for candidate in media_urls_in_text(&normalized) {
            let Some(resolved) = resolve_against(url, &candidate) else {
                continue;
            };
            if is_media_url(&resolved) {
                return Some(resolved.to_string());
            }
        }
    }
    None
}

fn scan_embedded_media(body: &str, page_url: &Url, links: &mut PageLinks) {
    let normalized = unescape_js_like(&decode_html_entities(body));
    collect_media_from_text(&normalized, page_url, links);

    if normalized.contains('%') {
        let decoded = decode_nested_percent(&normalized);
        if decoded != normalized {
            collect_media_from_text(&decoded, page_url, links);
        }
    }
}

fn collect_media_from_text(text: &str, page_url: &Url, links: &mut PageLinks) {
    for found in media_urls_in_text(text) {
        if let Some(resolved) = resolve_against(page_url, &found) {
            if is_media_url(&resolved) {
                links.push_low_media(resolved.to_string());
            }
        }
    }

    let relative_regex = relative_media_regex();
    for captures in relative_regex.captures_iter(text) {
        let Some(raw) = captures.get(1).map(|value| value.as_str()) else {
            continue;
        };
        if let Some(resolved) = resolve_against(page_url, raw) {
            if is_media_url(&resolved) {
                links.push_low_media(resolved.to_string());
            }
        }
    }
}

fn media_urls_in_text(text: &str) -> Vec<String> {
    let regex = absolute_media_regex();
    regex
        .find_iter(text)
        .filter_map(|matched| clean_media_candidate(matched.as_str()))
        .collect()
}

fn absolute_media_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(
            r#"(?i)(?:https?:)?//[^\s"'<>\\]+?\.(?:m3u8|mp4|webm|mkv|flv)(?:\?[^\s"'<>\\]*)?"#,
        )
        .expect("valid absolute media regex")
    })
}

fn relative_media_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(
            r#"(?i)["']([^"'\s<>]+?\.(?:m3u8|mp4|webm|mkv|flv)(?:\?[^"'\s<>]*)?)["']"#,
        )
        .expect("valid relative media regex")
    })
}

fn clean_media_candidate(raw: &str) -> Option<String> {
    let value = raw
        .trim()
        .trim_end_matches(|character: char| {
            matches!(
                character,
                ')' | ']' | '}' | ',' | ';' | '。' | '，' | '；' | '）' | '】'
            )
        })
        .trim()
        .to_owned();
    (!value.is_empty()).then_some(value)
}

struct PlayerConfig {
    url: String,
    url_next: Option<String>,
    encrypt: u64,
}

fn extract_player_config(body: &str) -> Option<PlayerConfig> {
    let marker = body.find("player_aaaa")?;
    let relative_open = body[marker..].find('{')?;
    let open = marker + relative_open;
    let end = matching_brace(body, open)?;
    let object = &body[open..=end];

    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(object) {
        let url = map
            .get("url")
            .and_then(Value::as_str)
            .or_else(|| map.get("url_next").and_then(Value::as_str))?
            .trim()
            .to_owned();
        let url_next = map
            .get("url_next")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        let encrypt = map
            .get("encrypt")
            .and_then(|value| {
                value
                    .as_u64()
                    .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
            })
            .unwrap_or(0);
        return Some(PlayerConfig {
            url,
            url_next,
            encrypt,
        });
    }

    let url = Regex::new(r#"(?s)["']url["']\s*:\s*["']([^"']*)["']"#)
        .ok()?
        .captures(object)?
        .get(1)?
        .as_str()
        .trim()
        .to_owned();
    let url_next = Regex::new(r#"(?s)["']url_next["']\s*:\s*["']([^"']*)["']"#)
        .ok()
        .and_then(|regex| {
            regex
                .captures(object)
                .and_then(|captures| captures.get(1))
                .map(|value| value.as_str().trim().to_owned())
        })
        .filter(|value| !value.is_empty());
    let encrypt = Regex::new(r#"(?s)["']encrypt["']\s*:\s*["']?(\d+)"#)
        .ok()
        .and_then(|regex| {
            regex
                .captures(object)
                .and_then(|captures| captures.get(1))
                .and_then(|value| value.as_str().parse::<u64>().ok())
        })
        .unwrap_or(0);
    Some(PlayerConfig {
        url,
        url_next,
        encrypt,
    })
}

fn matching_brace(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut quote = None;
    let mut escaped = false;
    for (offset, character) in text[open..].char_indices() {
        if let Some(active_quote) = quote {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == active_quote {
                quote = None;
            }
            continue;
        }
        match character {
            '"' | '\'' => quote = Some(character),
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(open + offset);
                }
            }
            _ => {}
        }
    }
    None
}

fn decode_encoded_url(raw: &str, encrypt: u64) -> Option<String> {
    let mut value = raw.trim().to_owned();
    if encrypt == 2 {
        if let Some(bytes) = decode_base64(&value) {
            let decoded = String::from_utf8_lossy(&bytes).into_owned();
            if !decoded.trim().is_empty() {
                value = decoded;
            }
        }
    }

    for _ in 0..3 {
        let trimmed = value.trim();
        if trimmed.starts_with("http://")
            || trimmed.starts_with("https://")
            || trimmed.starts_with("//")
        {
            break;
        }
        let next = percent_decode_str(&value).decode_utf8_lossy().into_owned();
        if next == value {
            break;
        }
        value = next;
    }

    let value = unescape_js_like(&decode_html_entities(&value));
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

fn decode_nested_percent(value: &str) -> String {
    let mut current = value.to_owned();
    for _ in 0..3 {
        if !current.contains('%') {
            break;
        }
        let next = percent_decode_str(&current)
            .decode_utf8_lossy()
            .into_owned();
        if next == current {
            break;
        }
        current = next;
    }
    current
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let bytes: Vec<u8> = input
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace() && *byte != b'=')
        .collect();
    if bytes.len() % 4 == 1 {
        return None;
    }

    let mut output = Vec::with_capacity(bytes.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for byte in bytes {
        let value = match byte {
            b'A'..=b'Z' => u32::from(byte - b'A'),
            b'a'..=b'z' => u32::from(byte - b'a') + 26,
            b'0'..=b'9' => u32::from(byte - b'0') + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push(((buffer >> bits) & 0xff) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(output)
}

fn decode_html_entities(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut remaining = text;
    while let Some(index) = remaining.find('&') {
        output.push_str(&remaining[..index]);
        remaining = &remaining[index..];
        let Some(end) = remaining
            .char_indices()
            .take(13)
            .find_map(|(position, character)| (character == ';').then_some(position))
        else {
            output.push('&');
            remaining = &remaining[1..];
            continue;
        };
        let entity = &remaining[1..end];
        let replacement = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" | "#34" | "#x22" | "#X22" => Some('"'),
            "apos" | "#39" | "#x27" | "#X27" => Some('\''),
            "sol" | "#47" | "#x2f" | "#X2F" => Some('/'),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => entity[1..]
                .parse::<u32>()
                .ok()
                .and_then(char::from_u32),
            _ => None,
        };
        if let Some(character) = replacement {
            output.push(character);
            remaining = &remaining[end + 1..];
        } else {
            output.push('&');
            remaining = &remaining[1..];
        }
    }
    output.push_str(remaining);
    output
}

fn unescape_js_like(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character != '\\' {
            output.push(character);
            continue;
        }
        match characters.peek().copied() {
            Some('/') => {
                characters.next();
                output.push('/');
            }
            Some('\\') => {
                characters.next();
                output.push('\\');
            }
            Some('"') => {
                characters.next();
                output.push('"');
            }
            Some('\'') => {
                characters.next();
                output.push('\'');
            }
            Some('u') => {
                let mut probe = characters.clone();
                probe.next();
                let digits: String = probe.by_ref().take(4).collect();
                if digits.len() == 4 && digits.chars().all(|digit| digit.is_ascii_hexdigit()) {
                    for _ in 0..5 {
                        characters.next();
                    }
                    if let Some(decoded) = u32::from_str_radix(&digits, 16)
                        .ok()
                        .and_then(char::from_u32)
                    {
                        output.push(decoded);
                    } else {
                        output.push('u');
                        output.push_str(&digits);
                    }
                } else {
                    output.push(character);
                }
            }
            _ => output.push(character),
        }
    }
    output
}

fn pick_best_media(candidates: &[String]) -> Option<String> {
    let mut unique = Vec::new();
    for candidate in candidates {
        if !unique.contains(candidate) {
            unique.push(candidate.clone());
        }
    }
    unique.sort_by_key(|candidate| media_rank(candidate));
    unique.into_iter().next()
}

fn media_rank(url: &str) -> u8 {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    if path.ends_with(".m3u8") {
        0
    } else if path.ends_with(".mp4") {
        1
    } else if path.ends_with(".webm") {
        2
    } else if path.ends_with(".mkv") {
        3
    } else if path.ends_with(".flv") {
        4
    } else {
        9
    }
}

pub(crate) fn effective_headers(headers: &[(String, String)]) -> Vec<(String, String)> {
    let mut output: Vec<(String, String)> = Vec::new();
    let mut has_user_agent = false;
    for (name, value) in headers {
        let name = name.trim();
        let value = value.trim();
        if !is_valid_header_name(name)
            || value.is_empty()
            || value
                .chars()
                .any(|character| matches!(character, '\r' | '\n' | '\0'))
        {
            continue;
        }
        if name.eq_ignore_ascii_case("user-agent") {
            has_user_agent = true;
        }
        if let Some(existing) = output
            .iter_mut()
            .find(|(existing_name, _)| existing_name.eq_ignore_ascii_case(name))
        {
            existing.1 = value.to_owned();
        } else {
            output.push((name.to_owned(), value.to_owned()));
        }
    }
    if !has_user_agent {
        output.push(("User-Agent".to_owned(), DEFAULT_USER_AGENT.to_owned()));
    }
    output
}

fn is_valid_header_name(name: &str) -> bool {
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
}

fn parse_http_url(raw: &str) -> Result<Url, SourceError> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(SourceError::Parse("播放页地址不能为空".to_owned()));
    }
    let url = Url::parse(raw)
        .map_err(|error| SourceError::Parse(format!("播放页地址无效：{error}")))?;
    if !is_http_url(&url) {
        return Err(SourceError::Parse(
            "播放页地址必须以 http:// 或 https:// 开头".to_owned(),
        ));
    }
    Ok(url)
}

fn resolve_against(base: &Url, raw: &str) -> Option<Url> {
    let raw = raw.trim();
    if raw.is_empty()
        || raw.starts_with("data:")
        || raw.starts_with("blob:")
        || raw.starts_with("javascript:")
        || raw.starts_with("mailto:")
        || raw.starts_with("about:")
    {
        return None;
    }
    let url = base.join(raw).ok()?;
    if !is_http_url(&url) || is_junk_url(&url) {
        return None;
    }
    Some(url)
}

fn is_http_url(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https") && url.host_str().is_some()
}

fn is_media_url(url: &Url) -> bool {
    if !is_http_url(url) || is_junk_url(url) {
        return false;
    }
    let path = url.path().to_ascii_lowercase();
    MEDIA_EXTENSIONS
        .iter()
        .any(|extension| path.ends_with(extension))
}

fn is_media_content_type(content_type: &str) -> bool {
    let content_type = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    content_type.starts_with("video/")
        || content_type.contains("mpegurl")
        || content_type == "application/x-mpegurl"
        || content_type == "audio/mpegurl"
        || content_type == "application/vnd.apple.mpegurl"
}

fn is_junk_url(url: &Url) -> bool {
    let lower = format!(
        "{}?{}",
        url.as_str().to_ascii_lowercase(),
        url.query().unwrap_or_default().to_ascii_lowercase()
    );
    [
        "googleads",
        "googlesyndication",
        "doubleclick",
        "prestrain",
        "adtrafficquality",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

#[cfg(test)]
mod tests {
    use super::*;
    use httpmock::prelude::*;

    fn resolve(url: &str) -> Result<StreamTarget, SourceError> {
        resolve_page(url, &[], Duration::from_secs(5))
    }

    #[test]
    fn direct_media_url_bypasses_network() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET).path("/direct.mp4");
            then.status(200).body("not actually fetched");
        });
        let url = format!("{}/direct.mp4", server.base_url());
        let target = resolve(&url).expect("direct media should resolve");
        assert_eq!(target.url, url);
        assert_eq!(mock.calls(), 0);
        assert!(target
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("user-agent")));
    }

    #[test]
    fn extracts_media_from_video_source_tag() {
        let server = MockServer::start();
        let page_url = format!("{}/watch/1", server.base_url());
        let mock = server.mock(|when, then| {
            when.method(GET).path("/watch/1");
            then.status(200)
                .header("content-type", "text/html")
                .body(r#"<html><body><video><source src="/cdn/episode.m3u8"></video></body></html>"#);
        });
        let target = resolve(&page_url).expect("video source should resolve");
        assert_eq!(target.url, format!("{}/cdn/episode.m3u8", server.base_url()));
        mock.assert_calls(1);
    }

    #[test]
    fn follows_nested_iframe_to_escaped_media_url() {
        let server = MockServer::start();
        let page_url = format!("{}/page", server.base_url());
        let page_mock = server.mock(|when, then| {
            when.method(GET).path("/page");
            then.status(200)
                .header("content-type", "text/html")
                .body(r#"<html><body><iframe src="/embed/1"></iframe></body></html>"#);
        });
        let embed_mock = server.mock(|when, then| {
            when.method(GET).path("/embed/1");
            then.status(200).header("content-type", "text/html").body(
                r#"<script>var video = "https:\/\/media.example.test\/hls\/master.m3u8?token=1\u0026x=2";</script>"#,
            );
        });

        let target = resolve(&page_url).expect("nested iframe should resolve");
        assert_eq!(
            target.url,
            "https://media.example.test/hls/master.m3u8?token=1&x=2"
        );
        page_mock.assert_calls(1);
        embed_mock.assert_calls(1);
    }

    #[test]
    fn decodes_player_config_with_base64_and_percent_encoding() {
        let server = MockServer::start();
        let page_url = format!("{}/play", server.base_url());
        let mock = server.mock(|when, then| {
            when.method(GET).path("/play");
            then.status(200)
                .header("content-type", "text/html")
                .body(
                    r#"<html><script>var player_aaaa={"encrypt":2,"url":"JTY4JTc0JTc0JTcwJTczJTNBJTJGJTJGJTYzJTY0JTZFJTJFJTY1JTc4JTYxJTZEJTcwJTZDJTY1JTJFJTc0JTY1JTczJTc0JTJGJTc2JTY5JTY0JTY1JTZGJTJFJTZEJTMzJTc1JTM4"};</script></html>"#,
                );
        });
        let target = resolve(&page_url).expect("player config should resolve");
        assert_eq!(
            target.url,
            "https://cdn.example.test/video.m3u8"
        );
        mock.assert_calls(1);
    }

    #[test]
    fn decodes_media_embedded_in_iframe_query_parameter() {
        let server = MockServer::start();
        let page_url = format!("{}/player", server.base_url());
        let mock = server.mock(|when, then| {
            when.method(GET).path("/player");
            then.status(200)
                .header("content-type", "text/html")
                .body(
                    r#"<html><iframe src="/frame?url=https%3A%2F%2Fmedia.example.test%2Fplay.m3u8"></iframe></html>"#,
                );
        });
        let target = resolve(&page_url).expect("query media should resolve");
        assert_eq!(target.url, "https://media.example.test/play.m3u8");
        mock.assert_calls(1);
    }

    #[test]
    fn prefers_hls_over_mp4_in_embedded_text() {
        let server = MockServer::start();
        let page_url = format!("{}/watch", server.base_url());
        let mock = server.mock(|when, then| {
            when.method(GET).path("/watch");
            then.status(200)
                .header("content-type", "text/html")
                .body(
                    r#"<html><script>
                    var mp4 = "https://media.example.test/video.mp4";
                    var hls = "https://media.example.test/video.m3u8";
                    </script></html>"#,
                );
        });
        let target = resolve(&page_url).expect("embedded media should resolve");
        assert_eq!(target.url, "https://media.example.test/video.m3u8");
        mock.assert_calls(1);
    }

    #[test]
    fn returns_clear_error_when_static_page_has_no_media() {
        let server = MockServer::start();
        let page_url = format!("{}/empty", server.base_url());
        let mock = server.mock(|when, then| {
            when.method(GET).path("/empty");
            then.status(200)
                .header("content-type", "text/html")
                .body("<html><body><p>需要浏览器执行脚本</p></body></html>");
        });
        let error = resolve(&page_url).expect_err("page without media should fail");
        let message = error.message();
        assert!(message.contains("Kazumi"));
        assert!(message.contains("WebView"));
        mock.assert_calls(1);
    }

    #[test]
    fn rejects_non_http_playback_page() {
        let error = resolve("file:///tmp/play.html").expect_err("file URL should fail");
        assert!(error.message().contains("http://"));
    }
}
