//! 从 RSS 标题里猜集数、字幕组、分辨率等字段。
//!
//! 只有 AniBT 提供结构化字段；动漫花园 / Mikan / Nyaa 的 RSS 只有标题，
//! 所以这里做一层保守的标题解析，宁可少标也不要把 `1080p`、`10bit` 当成集数。

use std::sync::OnceLock;

use regex::Regex;

/// 从标题里解析明确的季数，例如 `第三季`、`第3期`、`Season 3`、`S3`。
///
/// 没有写第几季时返回 `None`；`最终季`、`Part 2` 这类不带数字的说法也返回
/// `None`，避免把不确定的标题当成季数证据。
pub(crate) fn parse_season(title: &str) -> Option<u32> {
    if let Some(season) = regex_season_sxx()
        .captures(title)
        .and_then(|captures| capture_number(&captures, 1))
    {
        return Some(season);
    }

    if let Some(season) = regex_season_ordinal()
        .captures(title)
        .and_then(|captures| capture_number(&captures, 1))
    {
        return Some(season);
    }

    if let Some(season) = regex_season_word()
        .captures(title)
        .and_then(|captures| capture_number(&captures, 1))
    {
        return Some(season);
    }

    if let Some(captures) = regex_season_chinese().captures(title) {
        let number = captures.get(1)?;
        return parse_chinese_number(number.as_str());
    }

    None
}

/// 候选标题是否明确指向指定季数；没有季数标记的标题保持兼容。
pub(crate) fn season_matches(title: &str, expected: u32) -> bool {
    parse_season(title).is_none_or(|season| season == expected)
}

/// 流媒体候选与查询季数的匹配程度。
///
/// - `Some(2)`：查询明确要求第 N 季（N > 1），候选标题也明确写了第 N 季；
/// - `Some(1)`：查询未限定季数、第一季查询，或跨季连续集号查询遇到未标季数的
///   合并条目（站点合集可能把多季放进同一个基础标题，靠集号对到目标集）；
/// - `None`：候选标题明确标注为其它季，或续作查询遇到未标季数的同系列条目
///   （站点通常把未标季数的条目当作第一季，不能拿它冒充续作）。
pub(crate) fn season_rank(title: &str, expected: Option<u32>, episode_offset: u32) -> Option<u8> {
    let Some(expected) = expected else {
        return Some(1);
    };
    match parse_season(title) {
        Some(season) if season == expected => Some(if expected > 1 { 2 } else { 1 }),
        Some(_) => None,
        None if expected == 1 => Some(1),
        None if episode_offset > 0 => Some(1),
        None => None,
    }
}

/// 去掉标题里的季数标记，得到用于搜索兜底的基础标题。
pub(crate) fn base_title(title: &str) -> Option<String> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return None;
    }
    let stripped = strip_season_markers(trimmed);
    let mut base = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
    base = base
        .trim_matches(|character: char| {
            character.is_whitespace()
                || matches!(
                    character,
                    '-' | '–' | '—' | ':' | '：' | '·' | '/' | '／' | ',' | '，'
                )
        })
        .to_owned();
    (!base.is_empty() && base != trimmed).then_some(base)
}

/// 候选标题是否指向查询中的任一标题。
///
/// 先把标题按别名分隔符拆段，剔除开头的字幕组与元数据方括号，再去掉季数
/// 和集数尾巴，最后要求某个别名与查询标题的词组完全一致。这样
/// `[Naruto-Kun.Hu] Spy X Family`、`Naruto Shippuden` 都不会被 `Naruto`
/// 命中，同时仍能匹配 `日常/Nichijou`、`葬送的芙莉莲 / Sousou no Frieren`
/// 这类多别名标题。
pub(crate) fn matches_titles<'a>(
    release_title: &str,
    titles: impl IntoIterator<Item = &'a str>,
) -> bool {
    let candidates = candidate_titles(release_title);
    if candidates.is_empty() {
        return false;
    }
    titles.into_iter().any(|title| {
        let queries = query_titles(title);
        queries
            .iter()
            .any(|query| candidates.iter().any(|candidate| candidate == query))
    })
}

fn candidate_titles(title: &str) -> Vec<Vec<String>> {
    let normalized = normalize_brackets(title);
    let (rest, removed_group) = strip_leading_group(&normalized);
    let mut candidates = split_title_segments(&rest, true);
    if candidates.is_empty() && removed_group {
        // 没有字幕组、标题本身就在方括号里的发布，例如 `[Anime][03]`。
        candidates = split_title_segments(&normalized, true);
    }
    candidates
}

fn query_titles(title: &str) -> Vec<Vec<String>> {
    split_title_segments(&normalize_brackets(title), false)
}

fn normalize_brackets(text: &str) -> String {
    text.replace('【', "[").replace('】', "]")
}

/// 去掉标题开头的字幕组和元数据方括号。
fn strip_leading_group(text: &str) -> (String, bool) {
    let mut rest = text.trim_start();
    let mut removed = false;
    while let Some(after) = rest.strip_prefix('[') {
        let Some(end) = after.find(']') else {
            break;
        };
        let inner = after[..end].trim();
        if !inner.is_empty() && !is_metadata_label(inner) {
            if removed {
                break;
            }
            removed = true;
            rest = after[end + 1..].trim_start();
            continue;
        }
        rest = after[end + 1..].trim_start();
    }
    (rest.to_owned(), removed)
}

fn split_title_segments(text: &str, relaxed_slash: bool) -> Vec<Vec<String>> {
    let mut segments = Vec::new();
    let mut current = String::new();
    for (index, character) in text.char_indices() {
        if matches!(character, '|' | '｜' | '[' | ']' | '(' | ')' | '（' | '）') {
            push_segment(&mut segments, &mut current);
            continue;
        }
        if matches!(character, '/' | '／')
            && (slash_separates_titles(text, index)
                || (relaxed_slash && relaxed_slash_separates_titles(text, index)))
        {
            push_segment(&mut segments, &mut current);
            continue;
        }
        current.push(character);
    }
    push_segment(&mut segments, &mut current);
    segments
}

fn push_segment(segments: &mut Vec<Vec<String>>, current: &mut String) {
    if let Some(tokens) = segment_tokens(current) {
        segments.push(tokens);
    }
    current.clear();
}

/// `/` 既可能是别名分隔符，也可能是标题的一部分（如 `Fate/Zero`）。
fn slash_separates_titles(text: &str, index: usize) -> bool {
    let Some(slash) = text[index..].chars().next() else {
        return false;
    };
    let after_start = index + slash.len_utf8();
    let before_char = text[..index].chars().next_back();
    let after_char = text[after_start..].chars().next();
    if before_char.is_some_and(char::is_whitespace) || after_char.is_some_and(char::is_whitespace) {
        return true;
    }
    let before = text[..index]
        .chars()
        .rev()
        .find(|character| !character.is_whitespace());
    let after = text[after_start..]
        .chars()
        .find(|character| !character.is_whitespace());
    matches!((before, after), (Some(before), Some(after)) if is_cjk(before) != is_cjk(after))
}

/// 发布标题里常见 `火影忍者/Naruto/NARUTO`、`K-On!!/K-ON!` 这类别名列表；
/// 它们可能没有空格，两侧也都是拉丁字母。只对确实像别名列表的斜杠放宽。
fn relaxed_slash_separates_titles(text: &str, index: usize) -> bool {
    if slash_separates_titles(text, index) {
        return true;
    }
    let Some(slash) = text[index..].chars().next() else {
        return false;
    };
    let after_start = index + slash.len_utf8();
    if text
        .chars()
        .filter(|character| matches!(character, '/' | '／'))
        .count()
        >= 2
    {
        return true;
    }
    let before = title_tokens(strip_episode_tail(text[..index].trim()));
    let after = title_tokens(strip_episode_tail(text[after_start..].trim()));
    !before.is_empty() && before == after
}

fn is_cjk(character: char) -> bool {
    matches!(
        character as u32,
        0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0xac00..=0xd7af
    )
}

fn segment_tokens(segment: &str) -> Option<Vec<String>> {
    let segment = segment.trim();
    if segment.is_empty() {
        return None;
    }
    let segment = strip_episode_tail(segment);
    let segment = strip_season_markers(segment);
    let tokens = title_tokens(&segment);
    if tokens.is_empty() || is_metadata_segment(&segment, &tokens) {
        return None;
    }
    Some(tokens)
}

fn title_tokens(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for character in text.chars() {
        if character.is_alphanumeric() {
            current.push(character);
        } else if !current.is_empty() {
            tokens.push(std::mem::take(&mut current).to_lowercase());
        }
    }
    if !current.is_empty() {
        tokens.push(current.to_lowercase());
    }
    tokens
}

fn strip_episode_tail(text: &str) -> &str {
    let starts = [
        regex_sxxexx().find(text).map(|value| value.start()),
        regex_chinese_episode()
            .find(text)
            .map(|value| value.start()),
        regex_chinese_range().find(text).map(|value| value.start()),
        regex_leading_zero_range()
            .find(text)
            .map(|value| value.start()),
        regex_dash_episode().find(text).map(|value| value.start()),
    ];
    let end = starts.into_iter().flatten().min().unwrap_or(text.len());
    &text[..end]
}

fn is_metadata_segment(text: &str, tokens: &[String]) -> bool {
    if looks_like_metadata(text) {
        return true;
    }
    let trimmed = text.trim();
    if trimmed
        .chars()
        .all(|character| character.is_ascii_digit() || matches!(character, '-' | '+' | ' ' | '.'))
    {
        return true;
    }
    if parse_bracket_episode(trimmed).is_some() {
        return true;
    }
    const METADATA: &[&str] = &[
        "tv", "web", "bd", "dvd", "ova", "oad", "sp", "sps", "end", "fin", "complete", "batch",
        "multisub", "multi", "sub", "subs", "mkv", "mp4", "avi", "webm", "movie", "special",
    ];
    tokens.iter().all(|token| {
        METADATA.contains(&token.as_str())
            || token.chars().all(|character| character.is_ascii_digit())
            || (token.starts_with('v')
                && token[1..]
                    .chars()
                    .all(|character| character.is_ascii_digit()))
    })
}

fn is_metadata_label(text: &str) -> bool {
    let tokens = title_tokens(text);
    is_metadata_segment(text, &tokens)
}

fn strip_season_markers(text: &str) -> String {
    let mut text = text.to_owned();
    for pattern in season_markers() {
        text = pattern.replace_all(&text, " ").into_owned();
    }
    text
}

fn season_markers() -> &'static [Regex] {
    static VALUE: OnceLock<Vec<Regex>> = OnceLock::new();
    VALUE.get_or_init(|| {
        vec![
            Regex::new(r"(?i)\b(?:season|cour)\s*\d{1,2}\b").expect("season N"),
            Regex::new(r"(?i)\b\d{1,2}(?:st|nd|rd|th)\s+season\b").expect("ordinal season"),
            Regex::new(r"(?i)\bS\d{1,2}\b").expect("Sxx"),
            Regex::new(r"第\s*[0-9一二三四五六七八九十百零〇两]+\s*[季期]").expect("第N季"),
            Regex::new(r"(?i)\b(?:the\s+)?final\s+season\b").expect("final season"),
            Regex::new(r"(?:最终|最終|完结|完結)\s*(?:季|篇|編)").expect("最终季"),
            Regex::new(r"(?i)\bpart\s*\d{1,2}\b").expect("Part N"),
            Regex::new(r"第\s*[0-9一二三四五六七八九十百零〇两]+\s*[部章]").expect("第N部"),
        ]
    })
}

/// 推断查询标题对应的季数。
///
/// 标题明确写了季数时以它为准；没有写季数时，只有标题看不出续作 / 分部
/// 等歧义才按第一季处理。这样第一季的普通标题能过滤掉 `2nd Season` 之类
/// 的候选，而「最终季」「Part 2」这类无法确定季数的标题仍然保持不猜。
pub(crate) fn query_season<'a>(titles: impl IntoIterator<Item = &'a str>) -> Option<u32> {
    let mut has_title = false;
    let mut ambiguous = false;
    for title in titles {
        let title = title.trim();
        if title.is_empty() {
            continue;
        }
        has_title = true;
        if let Some(season) = parse_season(title) {
            return Some(season);
        }
        if has_unparsed_season_hint(title) {
            ambiguous = true;
        }
    }
    if !has_title || ambiguous {
        return None;
    }
    Some(1)
}

/// 返回 `(集数, episode_key)`；`episode_key` 可能是 `3`、`1-12` 或 `1-12+SPx2`。
pub(crate) fn parse_episode(title: &str) -> (Option<u32>, String) {
    if let Some(captures) = regex_sxxexx().captures(title) {
        if let Some(episode) = capture_number(&captures, 1) {
            return (Some(episode), episode.to_string());
        }
    }

    // 先看方括号里的发布集号，避免标题正文里的「第 1 话」抢先命中。
    for bracket in bracket_contents(title) {
        let content = bracket
            .trim()
            .trim_start_matches('第')
            .trim_end_matches(['话', '話', '集'])
            .trim();
        if let Some((episode, key)) = parse_bracket_episode(content) {
            return (Some(episode), key);
        }
    }

    if let Some(captures) = regex_chinese_episode().captures(title) {
        if let Some(episode) = capture_episode_number(&captures, 1) {
            return (Some(episode), episode.to_string());
        }
    }

    if let Some(captures) = regex_chinese_range().captures(title) {
        if let (Some(start), Some(end)) = (
            capture_episode_number(&captures, 1),
            capture_episode_number(&captures, 2),
        ) {
            if let Some((episode, key)) = range_key(start, end, None) {
                return (Some(episode), key);
            }
        }
    }

    if let Some(captures) = regex_leading_zero_range().captures(title) {
        let start = capture_number(&captures, 1);
        let end = capture_number(&captures, 2);
        let special = capture_number(&captures, 3);
        if let (Some(start), Some(end)) = (start, end) {
            if let Some((episode, key)) = range_key(start, end, special) {
                return (Some(episode), key);
            }
        }
    }

    if let Some(captures) = regex_dash_episode().captures(title) {
        if let Some(episode) = capture_number(&captures, 1) {
            return (Some(episode), episode.to_string());
        }
    }

    (None, String::new())
}

pub(crate) fn is_full_collection(title: &str) -> bool {
    if title.contains("全集") || title.contains("合集") {
        return true;
    }
    if title_tokens(title)
        .iter()
        .any(|token| token == "complete" || token == "batch")
    {
        return true;
    }
    regex_full_episode().is_match(title)
}

fn parse_bracket_episode(content: &str) -> Option<(u32, String)> {
    let content = content.trim();
    if content.is_empty() {
        return None;
    }

    if let Some(captures) = regex_bracket_exact().captures(content) {
        let episode = capture_number(&captures, 1)?;
        if is_year(episode) {
            return None;
        }
        return Some((episode, episode.to_string()));
    }

    if let Some(episode) = parse_chinese_number(content) {
        if !is_year(episode) {
            return Some((episode, episode.to_string()));
        }
    }

    if let Some(captures) = regex_bracket_range().captures(content) {
        let start = capture_episode_number(&captures, 1)?;
        let end = capture_episode_number(&captures, 2)?;
        let special = capture_number(&captures, 3);
        return range_key(start, end, special);
    }

    None
}

fn parse_chinese_number(text: &str) -> Option<u32> {
    if text.chars().all(|character| character.is_ascii_digit()) {
        return text.parse().ok();
    }

    let mut total = 0_u32;
    let mut current = 0_u32;
    for character in text.chars() {
        match character {
            '零' | '〇' => {}
            '一' => current = 1,
            '二' | '两' => current = 2,
            '三' => current = 3,
            '四' => current = 4,
            '五' => current = 5,
            '六' => current = 6,
            '七' => current = 7,
            '八' => current = 8,
            '九' => current = 9,
            '十' => {
                total += current.max(1) * 10;
                current = 0;
            }
            '百' => {
                total += current.max(1) * 100;
                current = 0;
            }
            _ => return None,
        }
    }

    let value = total + current;
    (value > 0).then_some(value)
}

fn range_key(start: u32, end: u32, special: Option<u32>) -> Option<(u32, String)> {
    if start == 0 || end == 0 || start > end {
        return None;
    }
    let mut key = format!("{start}-{end}");
    if let Some(special) = special {
        key.push_str(&format!("+SPx{special}"));
    }
    Some((start, key))
}

fn capture_number(captures: &regex::Captures<'_>, index: usize) -> Option<u32> {
    captures
        .get(index)
        .and_then(|value| value.as_str().parse().ok())
}

fn capture_episode_number(captures: &regex::Captures<'_>, index: usize) -> Option<u32> {
    captures
        .get(index)
        .and_then(|value| parse_chinese_number(value.as_str()))
}

fn is_year(value: u32) -> bool {
    (1900..=2099).contains(&value)
}

fn bracket_contents(title: &str) -> Vec<String> {
    regex_brackets()
        .captures_iter(title)
        .filter_map(|captures| captures.get(1).map(|value| value.as_str().to_owned()))
        .collect()
}

/// 标题开头的字幕组，例如 `【喵萌奶茶屋】`、`[7³ACG]`、`[Erai-raws]`。
pub(crate) fn group(title: &str) -> String {
    let normalized = title.replace('【', "[").replace('】', "]");
    let mut rest = normalized.trim_start();
    while let Some(after) = rest.strip_prefix('[') {
        let Some(end) = after.find(']') else {
            break;
        };
        let inner = after[..end].trim();
        if !inner.is_empty() && !looks_like_metadata(inner) {
            return inner.to_owned();
        }
        rest = after[end + 1..].trim_start();
    }
    String::new()
}

fn looks_like_metadata(text: &str) -> bool {
    if text.contains("字幕组") || text.contains("字幕組") || text.contains("字幕社") {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    if text
        .chars()
        .all(|character| character.is_ascii_digit() || matches!(character, '-' | '+' | ' '))
    {
        return true;
    }
    const WORDS: &[&str] = &[
        "1080", "720", "2160", "4k", "bdrip", "webrip", "bluray", "hevc", "avc", "x265", "x264",
        "av1", "10bit", "8bit", "字幕", "双语", "雙語", "新番", "合集", "全集", "简日", "簡日",
        "繁日", "内封", "內封", "内嵌", "內嵌", "外挂", "外掛", "简繁", "簡繁", "繁简", "繁簡",
    ];
    WORDS.iter().any(|word| lower.contains(word))
}

pub(crate) fn resolution(title: &str) -> String {
    let lower = title.to_ascii_lowercase();
    if lower.contains("2160p") || lower.contains("4k") {
        "2160p".to_owned()
    } else if lower.contains("1080p") || lower.contains("1920x1080") {
        "1080p".to_owned()
    } else if lower.contains("720p") || lower.contains("1280x720") {
        "720p".to_owned()
    } else if lower.contains("480p") {
        "480p".to_owned()
    } else {
        String::new()
    }
}

pub(crate) fn languages(title: &str) -> Vec<String> {
    let upper = title.to_ascii_uppercase();
    let tokens: Vec<&str> = upper
        .split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .collect();
    let mut languages = Vec::new();
    if title.contains('简')
        || title.contains('簡')
        || tokens.contains(&"CHS")
        || tokens.contains(&"SC")
    {
        languages.push("CHS".to_owned());
    }
    if title.contains('繁') || tokens.contains(&"CHT") || tokens.contains(&"TC") {
        languages.push("CHT".to_owned());
    }
    languages
}

pub(crate) fn subtitle(title: &str) -> String {
    if title.contains("外挂") || title.contains("外掛") {
        "EXTERNAL".to_owned()
    } else if title.contains("内嵌")
        || title.contains("內嵌")
        || title.contains("硬字幕")
        || title.contains("硬sub")
    {
        "EMBEDDED".to_owned()
    } else if title.contains("内封") || title.contains("內封") {
        "INTERNAL".to_owned()
    } else {
        String::new()
    }
}

pub(crate) fn tags(title: &str) -> Vec<String> {
    let lower = title.to_ascii_lowercase();
    let mut tags = Vec::new();
    for tag in ["BDRip", "WebRip", "BluRay", "HEVC", "AVC", "AV1"] {
        if lower.contains(&tag.to_ascii_lowercase()) {
            tags.push(tag.to_owned());
        }
    }
    tags
}

pub(crate) fn format(title: &str) -> String {
    let upper = title.to_ascii_uppercase();
    for format in ["MKV", "MP4", "AVI", "WEBM"] {
        if upper.contains(format) {
            return format.to_owned();
        }
    }
    String::new()
}

/// Nyaa 的 `6.6 GiB` 或 `contentLength` 的纯数字。
pub(crate) fn parse_size(text: &str) -> u64 {
    let text = text.trim();
    if text.is_empty() {
        return 0;
    }
    if let Ok(bytes) = text.replace(',', "").parse::<u64>() {
        return bytes;
    }
    let cleaned = text.replace(',', "");
    let mut parts = cleaned.split_whitespace();
    let Some(number) = parts.next().and_then(|value| value.parse::<f64>().ok()) else {
        return 0;
    };
    let unit = parts.next().unwrap_or("B").trim().to_ascii_lowercase();
    let factor = match unit.as_str() {
        "kib" | "kb" => 1024_f64,
        "mib" | "mb" => 1024_f64.powi(2),
        "gib" | "gb" => 1024_f64.powi(3),
        "tib" | "tb" => 1024_f64.powi(4),
        _ => 1_f64,
    };
    (number * factor) as u64
}

fn regex_sxxexx() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| Regex::new(r"(?i)S\d{1,2}E(\d{1,4})").expect("SxxExx"))
}

fn regex_season_sxx() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^a-z0-9])S(\d{1,2})(?:E\d{1,4})?(?:[^a-z0-9]|$)").expect("Sxx")
    })
}

fn regex_season_ordinal() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^a-z0-9])(\d{1,2})(?:st|nd|rd|th)\s*season").expect("2nd Season")
    })
}

fn regex_season_word() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| Regex::new(r"(?i)season\s*(\d{1,2})(?:[^0-9]|$)").expect("Season N"))
}

fn regex_season_chinese() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| {
        Regex::new(r"第\s*([0-9一二三四五六七八九十百零〇两]+)\s*[季期]").expect("第N季")
    })
}

fn regex_part_number() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| {
        Regex::new(r"第\s*([0-9一二三四五六七八九十百零〇两]+)\s*[部章]").expect("第N部")
    })
}

fn regex_roman_suffix() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[\s:：\-–—_/])(?:III|II|IV|V|VI|VII|VIII|IX|X)(?:$|[\s\[\]()（）])")
            .expect("roman suffix")
    })
}

fn regex_trailing_digit() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| {
        Regex::new(r"(?:^|[\s:：\-–—_/])(?:[0-9])(?:$|[\s\[\]()（）])").expect("trailing digit")
    })
}

fn regex_r2_suffix() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[\s:：\-–—_/])R2(?:$|[\s\[\]()（）])").expect("R2 suffix")
    })
}

fn has_unparsed_season_hint(title: &str) -> bool {
    let lower = title.to_ascii_lowercase();
    if lower.contains("season")
        || lower.contains("cour")
        || lower.contains("final")
        || lower.contains("last")
        || lower.contains("next")
        || lower.contains("part")
        || lower.contains("zoku")
    {
        return true;
    }
    if title.contains(['?', '？', '!', '！'])
        || title.contains('续')
        || title.contains('續')
        || title.contains('続')
        || title.contains("最终")
        || title.contains("最終")
        || title.contains("完结")
        || title.contains("完結")
        || title.contains('篇')
        || title.contains('編')
    {
        return true;
    }
    if let Some(captures) = regex_part_number().captures(title) {
        if captures
            .get(1)
            .and_then(|number| parse_chinese_number(number.as_str()))
            .is_some_and(|part| part > 1)
        {
            return true;
        }
    }
    regex_roman_suffix().is_match(title)
        || regex_trailing_digit().is_match(title)
        || regex_r2_suffix().is_match(title)
}

fn regex_chinese_episode() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| {
        Regex::new(r"第\s*([0-9一二三四五六七八九十百零〇两]+)\s*[话話集]").expect("第N话")
    })
}

fn regex_chinese_range() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| {
        Regex::new(r"第\s*([0-9一二三四五六七八九十百零〇两]+)\s*-\s*([0-9一二三四五六七八九十百零〇两]+)\s*[话話集]")
            .expect("第N-M话")
    })
}

fn regex_full_episode() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| {
        Regex::new(r"全\s*(?:[0-9]+|[一二三四五六七八九十百零〇两]+)\s*[话話集]").expect("全N话")
    })
}

fn regex_brackets() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| Regex::new(r"\[([^\]]{1,60})\]").expect("brackets"))
}

fn regex_bracket_exact() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| Regex::new(r"^(\d{1,4})(?:v\d+)?$").expect("bracket exact"))
}

fn regex_bracket_range() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| {
        Regex::new(
            r"^([0-9一二三四五六七八九十百零〇两]+)\s*-\s*([0-9一二三四五六七八九十百零〇两]+)(?:\s*\([^)]*\))?(?:\s*\+\s*SP\s*x?\s*(\d+))?$",
        )
        .expect("bracket range")
    })
}

fn regex_leading_zero_range() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| {
        Regex::new(r"(?:^|[^\d])(0\d{1,2})\s*-\s*(\d{1,3})(?:\s*\+\s*SP\s*x?\s*(\d+))?")
            .expect("leading zero range")
    })
}

fn regex_dash_episode() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| {
        Regex::new(r"(?:^|\s)-\s*(\d{1,4})(?:v\d+)?(?:\s|$|[\[\(])").expect("dash episode")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_episode_shapes() {
        for (title, episode, key) in [
            ("[Group] Anime - 03 [1080p]", 3, "3"),
            ("[Group] Anime [03][1080p][CHS]", 3, "3"),
            ("[Group] Anime 第03话 [1080p]", 3, "3"),
            ("[Group] Anime 第三话 [1080p]", 3, "3"),
            ("[Group] Anime 第十一话 [1080p]", 11, "11"),
            ("[Group] Anime S01E03 [1080p]", 3, "3"),
            ("[Group] Anime [01-12][1080p]", 1, "1-12"),
            ("[Group] Anime 01-28+SPx11 [1080p]", 1, "1-28+SPx11"),
            ("[Group] Anime 第29-38话 [1080p]", 29, "29-38"),
            (
                "[Group] Anime [494-495(714-715)] 第1話 [1080p]",
                494,
                "494-495",
            ),
            ("[Group] Anime [第三话][1080p]", 3, "3"),
        ] {
            let (found_episode, found_key) = parse_episode(title);
            assert_eq!(found_episode, Some(episode), "{title}");
            assert_eq!(found_key, key, "{title}");
        }
    }

    #[test]
    fn recognizes_explicit_full_collection_markers() {
        for title in [
            "[Group] Anime [全集][1080p]",
            "[Group] Anime [合集][BDRip]",
            "[Group] Anime 全12话",
            "[Group] Anime Complete Batch [1080p]",
        ] {
            assert!(is_full_collection(title), "{title}");
        }
        for title in [
            "[Group] Anime - 03 [1080p]",
            "[Group] Anime [01-12][1080p]",
            "[Group] Incomplete Collection - 03 [1080p]",
        ] {
            assert!(!is_full_collection(title), "{title}");
        }
    }

    #[test]
    fn parses_explicit_seasons_without_guessing() {
        for (title, season) in [
            ("药屋少女的呢喃 第三季", Some(3)),
            ("薬屋のひとりごと 第3期", Some(3)),
            ("[DBD-Raws][Kusuriya no Hitorigoto S2][08][1080P]", Some(2)),
            ("[Group] Anime S01E03 [1080p]", Some(1)),
            ("The Apothecary Diaries Season 3", Some(3)),
            ("Mob Psycho 100 2nd Season", Some(2)),
            ("葬送的芙莉莲", None),
            ("进击的巨人 最终季", None),
            ("[Group] Anime [1080p][10bit][2023]", None),
        ] {
            assert_eq!(parse_season(title), season, "{title}");
        }
    }

    #[test]
    fn season_matches_keeps_titles_without_a_marker() {
        assert!(season_matches("Kusuriya no Hitorigoto S3 - 08", 3));
        assert!(season_matches("Kusuriya no Hitorigoto - 08", 3));
        assert!(!season_matches("Kusuriya no Hitorigoto S2 - 08", 3));
        assert!(!season_matches("药屋少女的呢喃 第二季", 3));
    }

    #[test]
    fn season_rank_prefers_explicit_matches_and_rejects_other_seasons() {
        assert_eq!(season_rank("葬送的芙莉莲 第二季", Some(2), 0), Some(2));
        assert_eq!(season_rank("葬送的芙莉莲", Some(2), 0), None);
        assert_eq!(season_rank("葬送的芙莉莲", Some(2), 26), Some(1));
        assert_eq!(season_rank("葬送的芙莉莲 第二季", Some(2), 26), Some(2));
        assert_eq!(season_rank("葬送的芙莉莲 第三季", Some(2), 26), None);
        assert_eq!(season_rank("葬送的芙莉莲", Some(1), 0), Some(1));
        assert_eq!(season_rank("葬送的芙莉莲 第一季", Some(1), 0), Some(1));
        assert_eq!(season_rank("葬送的芙莉莲 第二季", Some(1), 26), None);
        assert_eq!(season_rank("葬送的芙莉莲", None, 0), Some(1));
        assert_eq!(season_rank("葬送的芙莉莲 最终季", None, 0), Some(1));
    }

    #[test]
    fn base_title_strips_season_markers_for_fallback_search() {
        assert_eq!(
            base_title("葬送的芙莉莲 第二季").as_deref(),
            Some("葬送的芙莉莲")
        );
        assert_eq!(
            base_title("葬送のフリーレン 第2期").as_deref(),
            Some("葬送のフリーレン")
        );
        assert_eq!(
            base_title("Sousou no Frieren Season 2").as_deref(),
            Some("Sousou no Frieren")
        );
        assert_eq!(base_title("葬送的芙莉莲"), None);
    }

    #[test]
    fn title_matching_requires_a_whole_title_not_a_substring() {
        assert!(matches_titles(
            "[7³ACG] 日常/Nichijou S01 | 01-26+SPx1 [简繁字幕]",
            ["日常"]
        ));
        assert!(matches_titles(
            "[LoliHouse] Maid-san wa Taberu dake - 01 [WebRip 1080p]",
            ["Maid-san wa Taberu Dake"]
        ));
        assert!(!matches_titles(
            "[LoliHouse] 女仆小姐的贪吃日常 / Maid-san wa Taberu dake - 01",
            ["日常"]
        ));
        assert!(!matches_titles(
            "[7³ACG] 29岁单身中坚冒险家的日常 | 01-12 [BDRip 1080p]",
            ["日常"]
        ));
        assert!(!matches_titles(
            "[LoliHouse] 29岁单身中坚冒险家的日常 / 29-sai Dokushin Chuuken Boukensha no Nichijou - 01",
            ["日常", "Nichijou"]
        ));
        assert!(!matches_titles(
            "[Naruto-Kun.Hu] Spy X Family 3 - 01 [1080p]",
            ["Naruto"]
        ));
        assert!(!matches_titles(
            "[Group] Naruto Shippuden - 01 [1080p]",
            ["Naruto"]
        ));
        assert!(!matches_titles(
            "[BYYM][博人传 -火影忍者新时代- / Boruto -Naruto Next Generations-][2017][01][Web-Dl 4K]",
            ["Naruto"]
        ));
        assert!(matches_titles("[Group][Naruto][01][1080p]", ["Naruto"]));
        assert!(matches_titles("[Naruto][01][1080p]", ["Naruto"]));
        assert!(matches_titles(
            "[DBD-Raws][火影忍者/Naruto/NARUTO -ナルト-][001-220TV全集+OVA+特典映像][1080P]",
            ["Naruto"]
        ));
        assert!(matches_titles(
            "[Group] K-On!!/K-ON! - 01 [1080p]",
            ["K-On!!"]
        ));
    }

    #[test]
    fn title_matching_keeps_slashes_inside_a_title() {
        assert!(matches_titles(
            "[Group] Fate/Zero - 01 [1080p]",
            ["Fate/Zero"]
        ));
        assert!(!matches_titles("[Group] Fate/Zero - 01 [1080p]", ["Fate"]));
        assert!(matches_titles(
            "[Group] Frieren: Beyond Journey's End - 03 [1080p]",
            ["Frieren: Beyond Journey's End"]
        ));
    }

    #[test]
    fn title_matching_ignores_season_markers() {
        assert!(matches_titles(
            "[DBD-Raws][Kusuriya no Hitorigoto 第三季][08][1080P]",
            ["Kusuriya no Hitorigoto 3rd Season"]
        ));
        assert!(matches_titles(
            "[Group] Boku no Kokoro no Yabai Yatsu 2nd Season - 02",
            ["Boku no Kokoro no Yabai Yatsu"]
        ));
        assert!(matches_titles(
            "[Group] Kusuriya no Hitorigoto S3 - 08",
            ["Kusuriya no Hitorigoto 最终季"]
        ));
    }

    #[test]
    fn query_season_treats_plain_titles_as_first_season() {
        assert_eq!(
            query_season(["我心里危险的东西", "僕の心のヤバイやつ"]),
            Some(1)
        );
        assert_eq!(query_season(["葬送的芙莉莲"]), Some(1));
        assert_eq!(query_season(["药屋少女的呢喃 第三季"]), Some(3));
        assert_eq!(
            query_season(["Kusuriya no Hitorigoto", "药屋少女的呢喃 第二季"]),
            Some(2)
        );
        assert_eq!(query_season(Vec::<&str>::new()), None);
    }

    #[test]
    fn query_season_does_not_guess_ambiguous_sequels() {
        for title in [
            "进击的巨人 最终季",
            "Fruits Basket The Final Season",
            "Mob Psycho 100 II",
            "Kaguya-sama wa Kokurasetai?",
            "K-On!!",
            "Steins;Gate 0",
            "Code Geass R2",
            "Foo Part 2",
            "Foo 第二部",
            "Foo Cour 2",
            "鬼灭之刃 游郭篇",
        ] {
            assert_eq!(query_season([title]), None, "{title}");
        }
    }

    #[test]
    fn avoids_resolution_year_and_bit_depth() {
        for title in [
            "[Group] Anime [1080p][10bit][2023]",
            "[Group] Anime Season 2 [1080p]",
            "[Group] Anime (BD 1920x1080 x265 10bit FLAC)",
        ] {
            assert_eq!(parse_episode(title), (None, String::new()), "{title}");
        }
    }

    #[test]
    fn guesses_group_resolution_and_subtitle() {
        let title = "【喵萌奶茶屋】★01月新番★[葬送的芙莉莲 / Sousou no Frieren][29-38][BDRip][1080p][繁日双语]";
        assert_eq!(group(title), "喵萌奶茶屋");
        assert_eq!(resolution(title), "1080p");
        assert_eq!(languages(title), vec!["CHT"]);
        assert!(tags(title).iter().any(|tag| tag == "BDRip"));

        let title = "[北宇治字幕组] 葬送的芙莉莲 [38][WebRip][HEVC_AAC][简繁日内封]";
        assert_eq!(group(title), "北宇治字幕组");
        assert_eq!(languages(title), vec!["CHS", "CHT"]);
        assert_eq!(subtitle(title), "INTERNAL");

        let title = "[爱恋&漫猫字幕社][1月新番][葬送的芙莉莲][03][1080P][GB][MP4]";
        assert_eq!(group(title), "爱恋&漫猫字幕社");
    }

    #[test]
    fn parses_human_sizes() {
        assert_eq!(parse_size("8160437760"), 8160437760);
        assert_eq!(parse_size("6.6 GiB"), 7_086_696_038);
        assert_eq!(parse_size("500 MiB"), 524_288_000);
        assert_eq!(parse_size(""), 0);
    }
}
