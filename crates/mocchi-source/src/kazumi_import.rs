//! Kazumi 规则导入与规则仓库目录解析。
//!
//! 只处理声明式 JSON：单条规则、规则数组、`kazumi://` 分享链接，以及规则仓库
//! 的 `index.json`。不内置任何站点规则或仓库地址，仓库必须由调用方显式提供。

use std::collections::HashMap;
use std::time::Duration;

use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, CONTROLS};
use serde_json::Value;
use url::Url;

const MAX_REMOTE_BYTES: u64 = 4 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

const PATH_SEGMENT_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'/')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'}');

/// 一次 Kazumi 规则导入的结果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KazumiImportResult {
    pub rules: Vec<Value>,
    pub failures: Vec<String>,
}

/// 规则仓库目录中的一项。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KazumiCatalogItem {
    pub name: String,
    pub version: String,
    pub use_native_player: bool,
    pub anti_crawler_enabled: bool,
    pub author: String,
    pub last_update: i64,
}

/// 解析粘贴/文件内容：JSON 对象、JSON 数组，或文本中的一条或多条
/// `kazumi://` 分享链接。
///
/// 名称按不区分大小写去重，保留最后一次出现的规则与首次出现的位置，行为和
/// Kazumi 导入器一致。
pub fn parse_import(input: &str) -> KazumiImportResult {
    let value = input.trim_start_matches('\u{feff}').trim();
    if value.is_empty() {
        return KazumiImportResult {
            rules: Vec::new(),
            failures: vec!["导入内容为空".to_owned()],
        };
    }

    if let Ok(root) = serde_json::from_str::<Value>(value) {
        let mut result = KazumiImportResult::default();
        match root {
            Value::Object(object) => {
                let rule = Value::Object(object);
                match validate_rule(rule) {
                    Ok(rule) => result.rules.push(rule),
                    Err(error) => result.failures.push(format!("第 1 条：{error}")),
                }
            }
            Value::Array(items) => {
                if items.is_empty() {
                    result.failures.push("规则列表为空".to_owned());
                } else {
                    for (index, item) in items.into_iter().enumerate() {
                        parse_json_entry(item, index + 1, &mut result);
                    }
                }
            }
            Value::String(link) => parse_json_entry(Value::String(link), 1, &mut result),
            _ => result
                .failures
                .push("导入内容必须是 Kazumi 规则对象或规则数组".to_owned()),
        }
        return finish(result);
    }

    let mut result = KazumiImportResult::default();
    let schemes = find_kazumi_schemes(value);
    if schemes.is_empty() {
        result
            .failures
            .push("未找到有效的 JSON 或 kazumi:// 规则链接".to_owned());
        return result;
    }

    for (index, &(_, payload_start)) in schemes.iter().enumerate() {
        let segment_end = schemes
            .get(index + 1)
            .map(|(scheme_start, _)| *scheme_start)
            .unwrap_or(value.len());
        let payload = &value[payload_start..segment_end];
        match decode_payload_segment(payload).and_then(validate_rule) {
            Ok(rule) => result.rules.push(rule),
            Err(error) => result
                .failures
                .push(format!("第 {} 条：{error}", index + 1)),
        }
    }
    finish(result)
}

fn parse_json_entry(value: Value, index: usize, result: &mut KazumiImportResult) {
    let decoded = match value {
        Value::String(link) => decode_link_text(&link),
        other => Ok(other),
    };
    match decoded.and_then(validate_rule) {
        Ok(rule) => result.rules.push(rule),
        Err(error) => result.failures.push(format!("第 {index} 条：{error}")),
    }
}

fn finish(mut result: KazumiImportResult) -> KazumiImportResult {
    let mut deduped = Vec::with_capacity(result.rules.len());
    let mut positions = HashMap::new();
    for rule in result.rules.drain(..) {
        let key = rule
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        if let Some(&index) = positions.get(&key) {
            deduped[index] = rule;
        } else {
            positions.insert(key, deduped.len());
            deduped.push(rule);
        }
    }
    result.rules = deduped;
    result
}

fn validate_rule(value: Value) -> Result<Value, String> {
    let Some(object) = value.as_object() else {
        return Err("规则必须是 JSON 对象".to_owned());
    };
    let name = string_field_or_empty(object, "name", "name")?;
    if name.trim().is_empty() {
        return Err("规则名称不能为空".to_owned());
    }

    let api = parse_api_level(object.get("api"))?;
    if !(1..=10).contains(&api) {
        return Err(format!("规则 API 级别 {api} 不受支持（当前支持 1–10）"));
    }

    match object.get("type") {
        None | Some(Value::Null) => {}
        Some(Value::String(_)) => {}
        Some(_) => return Err("type 必须是字符串".to_owned()),
    }

    let base_url = string_field_or_empty(object, "baseURL", "baseURL")?;
    if !base_url.trim().is_empty() {
        validate_absolute_http_url(&base_url, "baseURL")?;
    }

    let search_mode = rule_mode(object, "searchMode")?;
    let chapter_mode = rule_mode(object, "chapterMode")?;
    if search_mode == "api" {
        validate_search_api_config(object)?;
    } else {
        validate_xpath_search_config(object)?;
    }
    if chapter_mode == "api" {
        validate_chapter_api_config(object, &base_url)?;
    } else {
        validate_xpath_chapter_config(object, &base_url)?;
    }
    Ok(value)
}

fn parse_api_level(value: Option<&Value>) -> Result<i64, String> {
    match value {
        None | Some(Value::Null) => Ok(1),
        Some(Value::String(text)) => text
            .trim()
            .parse::<i64>()
            .map_err(|_| format!("api 必须是 1–10 的整数，当前为 {text:?}")),
        Some(Value::Number(number)) => number
            .as_i64()
            .ok_or_else(|| "api 必须是 1–10 的整数".to_owned()),
        Some(_) => Err("api 必须是数字或数字字符串".to_owned()),
    }
}

fn rule_mode(object: &serde_json::Map<String, Value>, key: &str) -> Result<&'static str, String> {
    match object.get(key) {
        None | Some(Value::Null) => Ok("xpath"),
        Some(Value::String(mode)) => match mode.trim() {
            "xpath" => Ok("xpath"),
            "api" => Ok("api"),
            other => Err(format!("{key} 不支持模式 {other:?}")),
        },
        Some(_) => Err(format!("{key} 必须是字符串")),
    }
}

fn validate_xpath_search_config(object: &serde_json::Map<String, Value>) -> Result<(), String> {
    let search_url = require_nonempty_field(object, "searchURL", "searchURL")?;
    validate_absolute_http_url(&search_url, "searchURL")?;
    for (key, label) in [
        ("searchList", "searchList"),
        ("searchName", "searchName"),
        ("searchResult", "searchResult"),
    ] {
        let selector = require_nonempty_field(object, key, label)?;
        if selector.chars().any(char::is_control) {
            return Err(format!("{label} 不能包含控制字符"));
        }
    }
    Ok(())
}

fn validate_xpath_chapter_config(
    object: &serde_json::Map<String, Value>,
    base_url: &str,
) -> Result<(), String> {
    if base_url.trim().is_empty() {
        return Err("XPath 选集规则必须配置 baseURL".to_owned());
    }
    for (key, label) in [
        ("chapterRoads", "chapterRoads"),
        ("chapterResult", "chapterResult"),
    ] {
        let selector = require_nonempty_field(object, key, label)?;
        if selector.chars().any(char::is_control) {
            return Err(format!("{label} 不能包含控制字符"));
        }
    }
    Ok(())
}

fn validate_search_api_config(object: &serde_json::Map<String, Value>) -> Result<(), String> {
    let config = require_object_field(object, "searchApiConfig", "searchApiConfig")?;
    validate_api_request(config, "searchApiConfig")?;

    let list_path = string_field_or(config, "listPath", "$.data[*]", "searchApiConfig.listPath")?;
    validate_jsonpath(&list_path, "searchApiConfig.listPath")?;
    let name_path = string_field_or(config, "namePath", "$.name", "searchApiConfig.namePath")?;
    validate_jsonpath(&name_path, "searchApiConfig.namePath")?;
    let source_path = string_field_or(config, "sourcePath", "$.url", "searchApiConfig.sourcePath")?;
    validate_jsonpath(&source_path, "searchApiConfig.sourcePath")?;

    let source_template =
        string_field_or_empty(config, "sourceTemplate", "searchApiConfig.sourceTemplate")?;
    if !source_template.trim().is_empty() && !source_template.contains("@source") {
        return Err("searchApiConfig.sourceTemplate 必须包含 @source".to_owned());
    }
    Ok(())
}

fn validate_chapter_api_config(
    object: &serde_json::Map<String, Value>,
    base_url: &str,
) -> Result<(), String> {
    let config = require_object_field(object, "chapterApiConfig", "chapterApiConfig")?;
    validate_api_request(config, "chapterApiConfig")?;

    if let Some(variables) = config.get("variables") {
        if !variables.is_null() {
            let Some(variables) = variables.as_object() else {
                return Err("chapterApiConfig.variables 必须是对象".to_owned());
            };
            for (key, value) in variables {
                let Some(path) = value_to_string(value) else {
                    return Err(format!("chapterApiConfig.variables.{key} 必须是字符串"));
                };
                validate_jsonpath(&path, &format!("chapterApiConfig.variables.{key}"))?;
            }
        }
    }

    let format = string_field_or(config, "format", "nested", "chapterApiConfig.format")?;
    match format.trim() {
        "delimited" => {
            let names_path = string_field_or(
                config,
                "roadNamesPath",
                "",
                "chapterApiConfig.roadNamesPath",
            )?;
            validate_jsonpath(&names_path, "chapterApiConfig.roadNamesPath")?;
            let episodes_path = string_field_or(
                config,
                "roadEpisodesPath",
                "",
                "chapterApiConfig.roadEpisodesPath",
            )?;
            validate_jsonpath(&episodes_path, "chapterApiConfig.roadEpisodesPath")?;
            for (key, default) in [
                ("roadSeparator", "$$$"),
                ("episodeSeparator", "#"),
                ("fieldSeparator", "$"),
            ] {
                let label = format!("chapterApiConfig.{key}");
                let separator = string_field_or(config, key, default, &label)?;
                if separator.is_empty() {
                    return Err(format!("{label} 不能为空"));
                }
            }
            let _ = validate_chapter_episode_page(config, base_url)?;
        }
        "nested" => {
            let roads_path = string_field_or(
                config,
                "roadsPath",
                "$.data.roads[*]",
                "chapterApiConfig.roadsPath",
            )?;
            if !roads_path.trim().is_empty() {
                validate_jsonpath(&roads_path, "chapterApiConfig.roadsPath")?;
            }
            let road_name = string_field_or(
                config,
                "roadNamePath",
                "$.name",
                "chapterApiConfig.roadNamePath",
            )?;
            if !road_name.trim().is_empty() {
                validate_jsonpath(&road_name, "chapterApiConfig.roadNamePath")?;
            }
            let episodes_path = string_field_or(
                config,
                "episodesPath",
                "$.episodes[*]",
                "chapterApiConfig.episodesPath",
            )?;
            validate_jsonpath(&episodes_path, "chapterApiConfig.episodesPath")?;
            let episode_name = string_field_or(
                config,
                "episodeNamePath",
                "$.name",
                "chapterApiConfig.episodeNamePath",
            )?;
            validate_jsonpath(&episode_name, "chapterApiConfig.episodeNamePath")?;
            let episode_url = string_field_or(
                config,
                "episodeUrlPath",
                "$.url",
                "chapterApiConfig.episodeUrlPath",
            )?;
            if !episode_url.trim().is_empty() {
                validate_jsonpath(&episode_url, "chapterApiConfig.episodeUrlPath")?;
            }

            let has_episode_page = validate_chapter_episode_page(config, base_url)?;
            if episode_url.trim().is_empty() && !has_episode_page {
                return Err("嵌套 API 选集必须配置 episodeUrlPath 或 episodePage".to_owned());
            }
        }
        other => {
            return Err(format!(
                "chapterApiConfig.format 不支持 {other:?}（仅支持 nested / delimited）"
            ));
        }
    }
    Ok(())
}

fn validate_chapter_episode_page(
    config: &serde_json::Map<String, Value>,
    base_url: &str,
) -> Result<bool, String> {
    match config.get("episodePage") {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Object(page)) => {
            let url = string_field_or_empty(page, "url", "chapterApiConfig.episodePage.url")?;
            if url.trim().is_empty() {
                return Err("chapterApiConfig.episodePage.url 不能为空".to_owned());
            }
            validate_page_url_template(&url, "chapterApiConfig.episodePage.url", base_url)?;
            if let Some(query) = page.get("query") {
                if !query.is_null() && !query.is_object() {
                    return Err("chapterApiConfig.episodePage.query 必须是对象".to_owned());
                }
            }
            Ok(true)
        }
        Some(_) => Err("chapterApiConfig.episodePage 必须是对象".to_owned()),
    }
}

fn validate_api_request(
    config: &serde_json::Map<String, Value>,
    label: &str,
) -> Result<(), String> {
    let request = require_object_field(config, "request", &format!("{label}.request"))?;
    let method = string_field_or(request, "method", "GET", &format!("{label}.request.method"))?;
    let method = method.trim().to_ascii_uppercase();
    if method != "GET" && method != "POST" {
        return Err(format!("{label}.request.method 仅支持 GET / POST"));
    }
    let url = string_field_or_empty(request, "url", &format!("{label}.request.url"))?;
    validate_absolute_http_url(&url, &format!("{label}.request.url"))
}

fn validate_absolute_http_url(raw: &str, label: &str) -> Result<(), String> {
    let value = raw.trim();
    if value.is_empty() {
        return Err(format!("{label} 不能为空"));
    }
    if value.chars().any(char::is_control) {
        return Err(format!("{label} 不能包含控制字符"));
    }
    let Ok(parsed) = Url::parse(value) else {
        return Err(format!("{label} 地址无效：{value}"));
    };
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(format!("{label} 必须使用 http:// 或 https:// 且包含主机名"));
    }
    Ok(())
}

fn validate_page_url_template(raw: &str, label: &str, base_url: &str) -> Result<(), String> {
    let value = raw.trim();
    if value.is_empty() {
        return Err(format!("{label} 不能为空"));
    }
    if value.chars().any(char::is_control) {
        return Err(format!("{label} 不能包含控制字符"));
    }
    match Url::parse(value) {
        Ok(parsed) => {
            if matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some() {
                Ok(())
            } else {
                Err(format!("{label} 必须使用 http:// 或 https://"))
            }
        }
        Err(url::ParseError::RelativeUrlWithoutBase) => {
            if base_url.trim().is_empty() {
                return Err(format!("{label} 是相对地址时必须配置 baseURL"));
            }
            Ok(())
        }
        Err(error) => Err(format!("{label} 地址无效：{error}")),
    }
}

fn validate_jsonpath(raw: &str, label: &str) -> Result<(), String> {
    let value = raw.trim();
    if !value.starts_with('$') {
        return Err(format!("{label} 不是有效 JSONPath：必须以 $ 开头"));
    }
    let bytes = value.as_bytes();
    let mut index = 1;
    while index < bytes.len() {
        match bytes[index] {
            b'.' => {
                index += 1;
                let start = index;
                while index < bytes.len()
                    && (bytes[index].is_ascii_alphanumeric()
                        || matches!(bytes[index], b'_' | b'-' | b'$'))
                {
                    index += 1;
                }
                if index == start {
                    return Err(format!("{label} 包含不支持的 JSONPath 字段：{value}"));
                }
            }
            b'[' => {
                let Some(end) = find_jsonpath_bracket_end(value, index) else {
                    return Err(format!("{label} 的 JSONPath 缺少 ]：{value}"));
                };
                let inside = &value[index + 1..end];
                if !is_supported_jsonpath_bracket(inside) {
                    return Err(format!(
                        "{label} 包含不支持的 JSONPath 片段：[{}]",
                        inside.trim()
                    ));
                }
                index = end + 1;
            }
            _ => {
                return Err(format!("{label} 包含不支持的 JSONPath：{value}"));
            }
        }
    }
    Ok(())
}

fn is_supported_jsonpath_bracket(inside: &str) -> bool {
    let inside = inside.trim();
    if inside == "*" {
        return true;
    }
    if !inside.is_empty() && inside.bytes().all(|byte| byte.is_ascii_digit()) {
        return true;
    }

    let mut rest = inside;
    loop {
        let Some(quote) = rest.chars().next() else {
            return false;
        };
        if quote != '\'' && quote != '"' {
            return false;
        }
        rest = &rest[quote.len_utf8()..];
        let mut chars = rest.char_indices();
        let mut end = None;
        while let Some((index, character)) = chars.next() {
            if character == '\\' {
                chars.next();
                continue;
            }
            if character == quote {
                end = Some(index);
                break;
            }
        }
        let Some(end) = end else {
            return false;
        };
        rest = rest[end + quote.len_utf8()..].trim_start();
        if rest.is_empty() {
            return true;
        }
        let Some(after_comma) = rest.strip_prefix(',') else {
            return false;
        };
        rest = after_comma.trim_start();
        if rest.is_empty() {
            return false;
        }
    }
}

fn find_jsonpath_bracket_end(input: &str, start: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut quote = None;
    let mut escaped = false;
    let mut index = start + 1;
    while index < bytes.len() {
        let byte = bytes[index];
        index += 1;
        if escaped {
            escaped = false;
            continue;
        }
        if byte == b'\\' {
            escaped = true;
            continue;
        }
        if let Some(active) = quote {
            if byte == active {
                quote = None;
            }
            continue;
        }
        if byte == b'\'' || byte == b'"' {
            quote = Some(byte);
            continue;
        }
        if byte == b']' {
            return Some(index - 1);
        }
    }
    None
}

fn require_nonempty_field(
    object: &serde_json::Map<String, Value>,
    key: &str,
    label: &str,
) -> Result<String, String> {
    let value = string_field_or_empty(object, key, label)?;
    if value.trim().is_empty() {
        return Err(format!("缺少必要字段 {label}"));
    }
    Ok(value)
}

fn require_object_field<'a>(
    object: &'a serde_json::Map<String, Value>,
    key: &str,
    label: &str,
) -> Result<&'a serde_json::Map<String, Value>, String> {
    match object.get(key) {
        Some(Value::Object(value)) => Ok(value),
        Some(Value::Null) | None => Err(format!("缺少必要配置 {label}")),
        Some(_) => Err(format!("{label} 必须是对象")),
    }
}

fn string_field_or(
    object: &serde_json::Map<String, Value>,
    key: &str,
    default: &str,
    label: &str,
) -> Result<String, String> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(default.to_owned()),
        Some(Value::String(value)) => Ok(value.clone()),
        Some(_) => Err(format!("{label} 必须是字符串")),
    }
}

fn string_field_or_empty(
    object: &serde_json::Map<String, Value>,
    key: &str,
    label: &str,
) -> Result<String, String> {
    string_field_or(object, key, "", label)
}

/// 找出文本中的所有 `kazumi:` 协议位置，返回 `(scheme 起点, payload 起点)`。
fn find_kazumi_schemes(input: &str) -> Vec<(usize, usize)> {
    const NEEDLE: &[u8] = b"kazumi:";
    let bytes = input.as_bytes();
    let mut matches = Vec::new();
    let mut index = 0;
    while index + NEEDLE.len() <= bytes.len() {
        if bytes[index..index + NEEDLE.len()].eq_ignore_ascii_case(NEEDLE) {
            let mut payload_start = index + NEEDLE.len();
            if payload_start + 2 <= bytes.len() && &bytes[payload_start..payload_start + 2] == b"//"
            {
                payload_start += 2;
            }
            matches.push((index, payload_start));
            index = payload_start;
        } else {
            index += 1;
        }
    }
    matches
}

fn decode_link_text(text: &str) -> Result<Value, String> {
    let schemes = find_kazumi_schemes(text);
    let Some(&(_, payload_start)) = schemes.first() else {
        return Err("规则链接必须以 kazumi:// 开头".to_owned());
    };
    let segment_end = schemes
        .get(1)
        .map(|(scheme_start, _)| *scheme_start)
        .unwrap_or(text.len());
    decode_payload_segment(&text[payload_start..segment_end])
}

fn decode_payload_segment(segment: &str) -> Result<Value, String> {
    let payload = allowed_payload_prefix(segment);
    if payload.is_empty() {
        return Err("Kazumi 规则链接缺少内容".to_owned());
    }

    let mut candidates = vec![payload];
    for (index, character) in payload.char_indices().rev() {
        if character.is_whitespace() {
            let candidate = payload[..index].trim_end();
            if !candidate.is_empty() && candidates.last().copied() != Some(candidate) {
                candidates.push(candidate);
            }
        }
    }

    for candidate in candidates {
        let Some(decoded) = percent_decode_strict(candidate) else {
            continue;
        };
        let compact: String = decoded
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect();
        let Some(bytes) = decode_base64(&compact) else {
            continue;
        };
        let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        if value.is_object() {
            return Ok(value);
        }
    }
    Err("Kazumi 规则链接内容不是有效的 JSON 对象".to_owned())
}

/// 与 Kazumi 导入器一致：取允许字符组成的最长前缀，并在末尾空白处截断。
fn allowed_payload_prefix(segment: &str) -> &str {
    let mut end = 0;
    for (index, character) in segment.char_indices() {
        let allowed = character.is_ascii_alphanumeric()
            || matches!(character, '+' | '/' | '_' | '=' | '%' | '-')
            || character.is_whitespace();
        if !allowed {
            break;
        }
        end = index + character.len_utf8();
    }
    segment[..end].trim_end()
}

fn percent_decode_strict(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len()
                || !bytes[index + 1].is_ascii_hexdigit()
                || !bytes[index + 2].is_ascii_hexdigit()
            {
                return None;
            }
            index += 3;
        } else {
            index += 1;
        }
    }
    let decoded = percent_decode_str(input).decode_utf8().ok()?;
    Some(decoded.into_owned())
}

/// 接受标准 / URL-safe Base64，允许有或没有尾部 `=`。
fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    let mut end = bytes.len();
    let mut padding = 0;
    while end > 0 && bytes[end - 1] == b'=' {
        end -= 1;
        padding += 1;
    }
    if padding > 2 || bytes[..end].contains(&b'=') {
        return None;
    }

    let mut values = Vec::with_capacity(end);
    for &byte in &bytes[..end] {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        values.push(value);
    }

    let remainder = values.len() % 4;
    if remainder == 1 {
        return None;
    }
    if padding > 0 {
        let expected = match remainder {
            2 => 2,
            3 => 1,
            _ => 0,
        };
        if padding != expected {
            return None;
        }
    }

    let mut output = Vec::with_capacity(values.len() / 4 * 3 + 2);
    let (chunks, tail) = values.as_chunks::<4>();
    for chunk in chunks {
        output.push((chunk[0] << 2) | (chunk[1] >> 4));
        output.push((chunk[1] << 4) | (chunk[2] >> 2));
        output.push((chunk[2] << 6) | chunk[3]);
    }
    if tail.len() == 2 {
        output.push((tail[0] << 2) | (tail[1] >> 4));
    } else if tail.len() == 3 {
        output.push((tail[0] << 2) | (tail[1] >> 4));
        output.push((tail[1] << 4) | (tail[2] >> 2));
    }
    Some(output)
}

/// 把 GitHub 仓库、目录或文件网页地址转换为 `raw.githubusercontent.com` 地址。
///
/// 其他主机地址原样返回。GitHub 仓库根地址使用 `HEAD` 引用，指向默认分支的
/// 最新内容；tree 目录保留分支与子目录，blob / raw 文件保留分支与文件路径。
/// 查询参数与片段会被忽略，方便直接粘贴浏览器地址栏里的仓库链接。
pub fn resolve_github_raw_url(url: &Url) -> Result<Url, String> {
    let host = url.host_str().unwrap_or_default();
    if !host.eq_ignore_ascii_case("github.com") && !host.eq_ignore_ascii_case("www.github.com") {
        return Ok(url.clone());
    }
    if url.port().is_some() {
        return Err("GitHub 地址不能包含端口".to_owned());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("GitHub 地址不能包含用户名或密码".to_owned());
    }

    let segments = url
        .path_segments()
        .map(|segments| {
            segments
                .filter(|segment| !segment.is_empty())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if segments.len() < 2 {
        return Err("GitHub 仓库地址需要包含 owner 和仓库名".to_owned());
    }
    let owner = segments[0];
    let repo = segments[1]
        .strip_suffix(".git")
        .filter(|name| !name.is_empty())
        .unwrap_or(segments[1]);
    let rest = &segments[2..];
    let mut raw_segments = vec![owner, repo];
    let mut directory = true;
    match rest.first().copied() {
        None => raw_segments.push("HEAD"),
        Some(kind @ ("tree" | "blob" | "raw")) => {
            let Some(branch) = rest.get(1).copied() else {
                return Err(format!("GitHub {kind} 地址缺少分支名"));
            };
            raw_segments.push(branch);
            raw_segments.extend_from_slice(&rest[2..]);
            directory = kind == "tree";
        }
        Some(_) => {
            return Err("不支持的 GitHub 地址：请填写仓库地址、tree 目录地址或文件地址".to_owned());
        }
    }

    let mut raw_path = format!("/{}", raw_segments.join("/"));
    if directory && !raw_path.ends_with('/') {
        raw_path.push('/');
    }
    let mut raw = Url::parse("https://raw.githubusercontent.com/")
        .map_err(|error| format!("GitHub raw 地址无效：{error}"))?;
    raw.set_path(&raw_path);
    Ok(raw)
}

/// 规范化调用方给出的规则仓库地址，返回带尾部 `/` 的目录 URL。
///
/// 支持 direct 目录 / `index.json` 地址与 GitHub 仓库、tree 目录网页地址。
/// 不提供默认仓库；空地址会直接报错。
pub fn normalize_repository_url(input: &str) -> Result<String, String> {
    let value = input.trim();
    if value.is_empty() {
        return Err("规则仓库地址不能为空".to_owned());
    }

    let parsed = Url::parse(value).map_err(|error| format!("规则仓库地址无效：{error}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("规则仓库地址必须以 http:// 或 https:// 开头".to_owned());
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err("规则仓库地址缺少主机名".to_owned());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("规则仓库地址不能包含用户名或密码".to_owned());
    }
    let parsed = resolve_github_raw_url(&parsed)?;
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("规则仓库地址不能包含查询参数或片段".to_owned());
    }
    let host = parsed.host_str().unwrap_or_default();
    let original_path = parsed.path();
    let path = original_path.trim_end_matches('/');
    let last_segment = path.rsplit('/').next().unwrap_or_default();
    let normalized_path = if last_segment.eq_ignore_ascii_case("index.json") {
        let without_index = path[..path.len() - last_segment.len()].trim_end_matches('/');
        without_index.to_owned()
    } else if last_segment.contains('.') && !original_path.ends_with('/') {
        return Err("规则仓库地址必须是目录或以 index.json 结尾".to_owned());
    } else {
        path.to_owned()
    };

    let authority = match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    };
    Ok(format!(
        "{}://{}{}/",
        parsed.scheme(),
        authority,
        normalized_path
    ))
}

/// 规则仓库目录地址。
pub fn catalog_url(repository: &str) -> Result<String, String> {
    let base = normalize_repository_url(repository)?;
    Ok(format!("{base}index.json"))
}

/// 单条规则 JSON 地址；规则名作为单个 URL 路径段安全编码。
pub fn rule_url(repository: &str, name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("规则名称不能为空".to_owned());
    }
    if name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name == "."
        || name.chars().any(char::is_control)
    {
        return Err("规则名称包含非法路径字符".to_owned());
    }
    let base = normalize_repository_url(repository)?;
    let encoded = utf8_percent_encode(name, PATH_SEGMENT_ENCODE_SET).to_string();
    Ok(format!("{base}{encoded}.json"))
}

/// 解析规则仓库的 `index.json`。损坏条目会被跳过；如果数组非空但没有任何
/// 有效条目，则返回错误。
pub fn parse_catalog(raw: &str) -> Result<Vec<KazumiCatalogItem>, String> {
    let value: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("规则目录不是有效 JSON：{error}"))?;
    let Value::Array(items) = value else {
        return Err("规则目录根节点必须是 JSON 数组".to_owned());
    };
    if items.is_empty() {
        return Ok(Vec::new());
    }

    let mut catalog = Vec::with_capacity(items.len());
    for item in items {
        let Some(object) = item.as_object() else {
            continue;
        };
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let Some(version) = object.get("version").and_then(value_to_string) else {
            continue;
        };
        let version = version.trim().to_owned();
        if version.is_empty() {
            continue;
        }

        let anti_crawler_enabled = object
            .get("antiCrawlerConfig")
            .and_then(Value::as_object)
            .and_then(|config| config.get("enabled"))
            .and_then(Value::as_bool)
            .or_else(|| object.get("antiCrawlerEnabled").and_then(Value::as_bool))
            .unwrap_or(false);
        let last_update = object
            .get("lastUpdate")
            .and_then(|value| {
                value
                    .as_i64()
                    .or_else(|| value.as_u64().and_then(|value| i64::try_from(value).ok()))
                    .or_else(|| value.as_str().and_then(|value| value.trim().parse().ok()))
            })
            .unwrap_or(0);

        catalog.push(KazumiCatalogItem {
            name: name.to_owned(),
            version,
            use_native_player: object
                .get("useNativePlayer")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            anti_crawler_enabled,
            author: object
                .get("author")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned(),
            last_update,
        });
    }

    if catalog.is_empty() {
        return Err("规则目录中没有有效条目".to_owned());
    }
    Ok(catalog)
}

fn value_to_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// 拉取规则或规则目录文本，限制响应大小和请求超时。
pub fn fetch_text(url: &str, timeout: Duration) -> Result<String, String> {
    let url = url.trim();
    let parsed = Url::parse(url).map_err(|error| format!("规则地址无效：{error}"))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err("规则地址必须以 http:// 或 https:// 开头".to_owned());
    }
    let timeout = if timeout.is_zero() {
        REQUEST_TIMEOUT
    } else {
        timeout
    };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .build()
        .into();
    let mut response = agent
        .get(parsed.as_str())
        .call()
        .map_err(|error| format!("规则请求失败：{error}"))?;
    let status = response.status().as_u16();
    if status == 429 {
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok());
        return Err(match retry_after {
            Some(seconds) => format!("规则服务请求过快，请 {seconds} 秒后重试"),
            None => "规则服务请求过快，请稍后重试".to_owned(),
        });
    }
    if !(200..300).contains(&status) {
        return Err(format!("规则服务返回 HTTP {status}"));
    }
    if let Some(length) = response
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
    {
        if length > MAX_REMOTE_BYTES {
            return Err("规则文件过大".to_owned());
        }
    }
    response
        .body_mut()
        .with_config()
        .limit(MAX_REMOTE_BYTES)
        .read_to_string()
        .map_err(|error| match error {
            ureq::Error::BodyExceedsLimit(_) => "规则文件过大".to_owned(),
            other => format!("读取规则失败：{other}"),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn base64_encode(input: &[u8], url_safe: bool, padded: bool) -> String {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut output = String::new();
        for chunk in input.chunks(3) {
            let first = chunk[0];
            let second = chunk.get(1).copied().unwrap_or(0);
            let third = chunk.get(2).copied().unwrap_or(0);
            output.push(ALPHABET[(first >> 2) as usize] as char);
            output.push(ALPHABET[(((first & 0x03) << 4) | (second >> 4)) as usize] as char);
            if chunk.len() > 1 {
                output.push(ALPHABET[(((second & 0x0f) << 2) | (third >> 6)) as usize] as char);
            } else if padded {
                output.push('=');
            }
            if chunk.len() > 2 {
                output.push(ALPHABET[(third & 0x3f) as usize] as char);
            } else if padded {
                output.push('=');
            }
        }
        if url_safe {
            output.replace('+', "-").replace('/', "_")
        } else {
            output
        }
    }

    fn rule(name: &str, version: &str) -> Value {
        json!({
            "api": "10",
            "type": "anime",
            "name": name,
            "version": version,
            "baseURL": "https://example.test/",
            "searchURL": "https://example.test/search?q=@keyword",
            "searchList": "//article",
            "searchName": "//a",
            "searchResult": "//a",
            "chapterRoads": "//ul",
            "chapterResult": "//a",
            "searchMode": "xpath",
            "chapterMode": "xpath"
        })
    }

    fn api_rule(name: &str) -> Value {
        json!({
            "api": "10",
            "type": "anime",
            "name": name,
            "version": "1.0",
            "baseURL": "https://example.test/",
            "searchMode": "api",
            "chapterMode": "api",
            "searchApiConfig": {
                "request": {
                    "method": "GET",
                    "url": "https://example.test/api/search",
                    "query": {"q": "@keyword"}
                },
                "listPath": "$.items[*]",
                "namePath": "$.title",
                "sourcePath": "$.id",
                "sourceTemplate": "https://example.test/detail/@source"
            },
            "chapterApiConfig": {
                "request": {
                    "method": "POST",
                    "url": "https://example.test/api/detail",
                    "bodyType": "json",
                    "body": {"id": "@source"}
                },
                "format": "nested",
                "roadsPath": "$.roads[*]",
                "roadNamePath": "$.name",
                "episodesPath": "$.episodes[*]",
                "episodeNamePath": "$.name",
                "episodeUrlPath": "$.url",
                "variables": {"token": "$.token"},
                "episodePage": {
                    "url": "https://example.test/watch/@source",
                    "query": {"ep": "@episodeIndex"}
                }
            }
        })
    }

    fn link(value: &Value) -> String {
        let raw = serde_json::to_vec(value).expect("rule json");
        format!("kazumi://{}", base64_encode(&raw, false, true))
    }

    fn import_failure(value: &Value) -> String {
        let result = parse_import(&value.to_string());
        assert!(result.rules.is_empty(), "unexpected rule imported: {value}");
        assert_eq!(result.failures.len(), 1, "{:?}", result.failures);
        result.failures.into_iter().next().unwrap_or_default()
    }

    #[test]
    fn imports_single_json_rule_and_array() {
        let single = parse_import(&rule("Demo", "1.0").to_string());
        assert_eq!(single.rules.len(), 1);
        assert_eq!(single.rules[0]["name"].as_str(), Some("Demo"));
        assert!(single.failures.is_empty());

        let array = parse_import(&format!("[{}, {}]", rule("One", "1.0"), rule("Two", "2.0")));
        let names: Vec<_> = array
            .rules
            .iter()
            .filter_map(|item| item["name"].as_str())
            .collect();
        assert_eq!(names, vec!["One", "Two"]);
        assert!(array.failures.is_empty());
    }

    #[test]
    fn imports_standard_url_safe_percent_encoded_and_wrapped_links() {
        let value = rule("Share", "1.0");
        let raw = serde_json::to_vec(&value).expect("rule json");
        let standard = format!("kazumi://{}", base64_encode(&raw, false, true));
        let url_safe = format!("KAZUMI://{}", base64_encode(&raw, true, false));
        let percent_encoded = format!(
            "kazumi:{}",
            base64_encode(&raw, false, true)
                .replace('+', "%2B")
                .replace('/', "%2F")
                .replace('=', "%3D")
        );
        let encoded = base64_encode(&raw, false, true);
        let split = encoded.len() / 2;
        let wrapped = format!(
            "kazumi://{} \n  {} 谢谢分享",
            &encoded[..split],
            &encoded[split..]
        );
        let with_english_prose = format!("{standard} thanks");

        for input in [
            standard,
            url_safe,
            percent_encoded,
            wrapped,
            with_english_prose,
        ] {
            let result = parse_import(&input);
            assert_eq!(result.rules.len(), 1, "input: {input}");
            assert_eq!(result.rules[0]["name"].as_str(), Some("Share"));
            assert!(result.failures.is_empty());
        }
    }

    #[test]
    fn imports_multiple_links_with_punctuation_and_reports_bad_links() {
        let first = link(&rule("First", "1.0"));
        let second = link(&rule("Second", "2.0"));
        let result = parse_import(&format!("{first}、{second}"));
        let names: Vec<_> = result
            .rules
            .iter()
            .filter_map(|item| item["name"].as_str())
            .collect();
        assert_eq!(names, vec!["First", "Second"]);
        assert!(result.failures.is_empty());

        let mixed = parse_import(&format!("kazumi://not-base64!\n{second}"));
        assert_eq!(mixed.rules.len(), 1);
        assert_eq!(mixed.rules[0]["name"].as_str(), Some("Second"));
        assert_eq!(mixed.failures.len(), 1);
    }

    #[test]
    fn deduplicates_case_insensitively_keeping_last_value() {
        let first = link(&rule("Same", "1.0"));
        let second = link(&rule("SAME", "2.0"));
        let result = parse_import(&format!("{first}\n{second}"));
        assert_eq!(result.rules.len(), 1);
        assert_eq!(result.rules[0]["name"].as_str(), Some("SAME"));
        assert_eq!(result.rules[0]["version"].as_str(), Some("2.0"));
    }

    #[test]
    fn rejects_empty_or_invalid_imports() {
        assert_eq!(parse_import("").failures.len(), 1);
        let invalid_json = parse_import("[42, null]");
        assert!(invalid_json.rules.is_empty());
        assert_eq!(invalid_json.failures.len(), 2);
        assert!(!parse_import("hello world").failures.is_empty());
        assert!(!parse_import("{\"version\":\"1.0\"}").failures.is_empty());
    }

    #[test]
    fn imports_api_rules_and_accepts_supported_jsonpath_forms() {
        let nested = parse_import(&api_rule("Api Demo").to_string());
        assert_eq!(nested.rules.len(), 1);
        assert!(nested.failures.is_empty());

        let mut union = api_rule("Api Union");
        union["searchApiConfig"]["listPath"] = json!("$[*]['url','link']");
        let union = parse_import(&union.to_string());
        assert_eq!(union.rules.len(), 1);
        assert!(union.failures.is_empty());

        let mut escaped_key = api_rule("Api Escaped Key");
        escaped_key["searchApiConfig"]["listPath"] = json!("$['it\\'s-list$']");
        let escaped_key = parse_import(&escaped_key.to_string());
        assert_eq!(escaped_key.rules.len(), 1);
        assert!(escaped_key.failures.is_empty());

        let mut display_name = api_rule("Api Display Name");
        display_name["searchApiConfig"]["listPath"] = json!("$.a-display$name");
        let display_name = parse_import(&display_name.to_string());
        assert_eq!(display_name.rules.len(), 1);
        assert!(display_name.failures.is_empty());

        let mut delimited = api_rule("Api Delimited");
        delimited["chapterApiConfig"]["format"] = json!("delimited");
        delimited["chapterApiConfig"]["roadNamesPath"] = json!("$.data.from");
        delimited["chapterApiConfig"]["roadEpisodesPath"] = json!("$.data.urls");
        let delimited = parse_import(&delimited.to_string());
        assert_eq!(delimited.rules.len(), 1);
        assert!(delimited.failures.is_empty());
    }

    #[test]
    fn accepts_legacy_api_only_rule_and_type_marker() {
        let api_only = json!({
            "api": "8",
            "name": "Api Only",
            "version": "1",
            "searchMode": "api",
            "chapterMode": "api",
            "searchApiConfig": {
                "request": {"url": "https://example.test/search"}
            },
            "chapterApiConfig": {
                "request": {"url": "https://example.test/detail/@source"}
            }
        });
        let result = parse_import(&api_only.to_string());
        assert_eq!(result.rules.len(), 1);
        assert!(result.failures.is_empty());

        let mut legacy_type = rule("Legacy Type", "1.0");
        legacy_type["type"] = json!("1");
        let result = parse_import(&legacy_type.to_string());
        assert_eq!(result.rules.len(), 1);
        assert!(result.failures.is_empty());
    }

    #[test]
    fn rejects_invalid_rule_configurations() {
        for api in ["0", "11", "nan"] {
            let mut value = rule("Bad API", "1.0");
            value["api"] = json!(api);
            import_failure(&value);
        }

        let mut wrong_type = rule("Wrong Type", "1.0");
        wrong_type["type"] = json!(1);
        import_failure(&wrong_type);

        let mut missing_search = rule("Missing Search", "1.0");
        missing_search.as_object_mut().unwrap().remove("searchURL");
        import_failure(&missing_search);

        let mut missing_search_api = rule("Missing Search API", "1.0");
        missing_search_api["searchMode"] = json!("api");
        import_failure(&missing_search_api);

        let mut recursive_path = api_rule("Recursive Path");
        recursive_path["searchApiConfig"]["listPath"] = json!("$..items[*]");
        assert!(import_failure(&recursive_path).contains("JSONPath"));

        let mut filter_path = api_rule("Filter Path");
        filter_path["searchApiConfig"]["listPath"] = json!("$.items[?(@.ok)]");
        assert!(import_failure(&filter_path).contains("JSONPath"));

        let mut invalid_method = api_rule("Invalid Method");
        invalid_method["searchApiConfig"]["request"]["method"] = json!("PUT");
        import_failure(&invalid_method);

        let mut missing_episode_url = api_rule("Missing Episode URL");
        missing_episode_url["chapterApiConfig"]["episodeUrlPath"] = json!("");
        missing_episode_url["chapterApiConfig"]
            .as_object_mut()
            .unwrap()
            .remove("episodePage");
        import_failure(&missing_episode_url);

        let mut missing_delimited_path = api_rule("Missing Delimited Path");
        missing_delimited_path["chapterApiConfig"]["format"] = json!("delimited");
        missing_delimited_path["chapterApiConfig"]["roadNamesPath"] = json!("");
        missing_delimited_path["chapterApiConfig"]["roadEpisodesPath"] = json!("$.data.urls");
        import_failure(&missing_delimited_path);

        let mut bad_episode_page = api_rule("Bad Episode Page");
        bad_episode_page["chapterApiConfig"]["episodePage"]["url"] = json!("javascript:alert(1)");
        import_failure(&bad_episode_page);
    }

    #[test]
    fn validates_remote_rule_urls_before_network() {
        assert!(fetch_text("", Duration::from_secs(1)).is_err());
        assert!(fetch_text("file:///tmp/example-rule.json", Duration::from_secs(1)).is_err());
        assert!(fetch_text("not a url", Duration::from_secs(1)).is_err());
    }

    #[test]
    fn normalizes_repository_urls_without_builtin_default() {
        assert!(normalize_repository_url("").is_err());
        assert_eq!(
            normalize_repository_url("https://rules.example.test/repo").unwrap(),
            "https://rules.example.test/repo/"
        );
        assert_eq!(
            normalize_repository_url("https://rules.example.test/repo/index.json").unwrap(),
            "https://rules.example.test/repo/"
        );
        assert_eq!(
            normalize_repository_url(
                "https://proxy.example.test/https://raw.example.test/rules/main/"
            )
            .unwrap(),
            "https://proxy.example.test/https://raw.example.test/rules/main/"
        );
        assert!(normalize_repository_url("https://rules.example.test/repo.json").is_err());
        assert!(normalize_repository_url("https://user:pass@rules.example.test/repo/").is_err());
        assert!(normalize_repository_url("https://rules.example.test/repo/?x=1").is_err());
        assert!(normalize_repository_url("https://rules.example.test/repo/#x").is_err());
        assert!(normalize_repository_url("file:///tmp/rules").is_err());
    }

    #[test]
    fn resolves_github_repository_urls_to_raw_addresses() {
        let cases = [
            (
                "https://github.com/Predidit/KazumiRules",
                "https://raw.githubusercontent.com/Predidit/KazumiRules/HEAD/",
            ),
            (
                "https://github.com/Predidit/KazumiRules/",
                "https://raw.githubusercontent.com/Predidit/KazumiRules/HEAD/",
            ),
            (
                "https://github.com/Predidit/KazumiRules.git",
                "https://raw.githubusercontent.com/Predidit/KazumiRules/HEAD/",
            ),
            (
                "https://github.com/Predidit/KazumiRules?tab=readme-ov-file",
                "https://raw.githubusercontent.com/Predidit/KazumiRules/HEAD/",
            ),
            (
                "https://github.com/Predidit/KazumiRules/tree/main",
                "https://raw.githubusercontent.com/Predidit/KazumiRules/main/",
            ),
            (
                "https://github.com/Predidit/KazumiRules/tree/main/sub",
                "https://raw.githubusercontent.com/Predidit/KazumiRules/main/sub/",
            ),
            (
                "https://github.com/Predidit/KazumiRules/blob/main/index.json",
                "https://raw.githubusercontent.com/Predidit/KazumiRules/main/",
            ),
            (
                "https://github.com/Predidit/KazumiRules/blob/main/sub/index.json",
                "https://raw.githubusercontent.com/Predidit/KazumiRules/main/sub/",
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(
                normalize_repository_url(input).unwrap(),
                expected,
                "input: {input}"
            );
        }

        let file = resolve_github_raw_url(
            &Url::parse("https://github.com/Predidit/KazumiRules/blob/main/rules/AGE.json")
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            file.as_str(),
            "https://raw.githubusercontent.com/Predidit/KazumiRules/main/rules/AGE.json"
        );

        assert!(normalize_repository_url("https://github.com/Predidit").is_err());
        assert!(
            normalize_repository_url("https://github.com/Predidit/KazumiRules/issues").is_err()
        );
        assert!(normalize_repository_url("https://github.com/Predidit/KazumiRules/tree").is_err());
    }

    #[test]
    fn builds_catalog_and_rule_urls_safely() {
        let base = "https://rules.example.test/repo/";
        assert_eq!(
            catalog_url(base).unwrap(),
            "https://rules.example.test/repo/index.json"
        );
        assert_eq!(
            rule_url(base, "测试 rule").unwrap(),
            "https://rules.example.test/repo/%E6%B5%8B%E8%AF%95%20rule.json"
        );
        assert!(rule_url(base, "").is_err());
        assert!(rule_url(base, "../escape").is_err());
        assert!(rule_url(base, "a/b").is_err());
        assert!(rule_url(base, "a\\b").is_err());
    }

    #[test]
    fn parses_catalog_and_skips_malformed_items() {
        let raw = r#"[
            {
                "name": "Alpha",
                "version": "1.0",
                "useNativePlayer": true,
                "author": "tester",
                "lastUpdate": 123,
                "antiCrawlerEnabled": true
            },
            {
                "name": "Beta",
                "version": 2,
                "antiCrawlerConfig": {"enabled": true}
            },
            {"name": "", "version": "1.0"},
            null
        ]"#;
        let catalog = parse_catalog(raw).unwrap();
        assert_eq!(catalog.len(), 2);
        assert_eq!(catalog[0].name, "Alpha");
        assert_eq!(catalog[0].version, "1.0");
        assert!(catalog[0].use_native_player);
        assert!(catalog[0].anti_crawler_enabled);
        assert_eq!(catalog[0].author, "tester");
        assert_eq!(catalog[0].last_update, 123);
        assert_eq!(catalog[1].name, "Beta");
        assert_eq!(catalog[1].version, "2");
        assert!(catalog[1].anti_crawler_enabled);

        assert!(parse_catalog("{}").is_err());
        assert!(parse_catalog("[null, {\"name\":\"\"}]").is_err());
        assert_eq!(parse_catalog("[]").unwrap().len(), 0);
        assert_eq!(parse_catalog("\u{feff}[]").unwrap().len(), 0);
    }
}
