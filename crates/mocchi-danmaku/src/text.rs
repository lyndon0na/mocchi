//! 标题归一化、季数/年份解析、颜色与文本清洗。

use std::collections::HashSet;
use std::sync::OnceLock;

use regex::Regex;

pub fn strip_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    decode_entities(&out).trim().to_owned()
}

fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(index) = rest.find('&') {
        out.push_str(&rest[..index]);
        let after = &rest[index + 1..];
        let Some(end) = after.find(';') else {
            out.push('&');
            rest = after;
            continue;
        };
        if end > 12 {
            out.push('&');
            rest = after;
            continue;
        }
        let entity = &after[..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" | "#x27" => Some('\''),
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
        };
        match decoded {
            Some(ch) => {
                out.push(ch);
                rest = &after[end + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn normalize_title(input: &str) -> String {
    input
        .chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub fn has_kana(input: &str) -> bool {
    input
        .chars()
        .any(|ch| ('\u{3040}'..='\u{30ff}').contains(&ch))
}

fn bigrams(input: &str) -> HashSet<String> {
    let chars: Vec<char> = input.chars().collect();
    if chars.len() < 2 {
        return chars.into_iter().map(|ch| ch.to_string()).collect();
    }
    chars
        .windows(2)
        .map(|pair| pair.iter().collect::<String>())
        .collect()
}

/// 0..=1 的字符二元组 Dice 相似度；对中日文、英文都适用。
pub fn bigram_similarity(left: &str, right: &str) -> f32 {
    let a = normalize_title(left);
    let b = normalize_title(right);
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    if a.chars().count() == 1 || b.chars().count() == 1 {
        return if a == b { 1.0 } else { 0.0 };
    }
    let a_grams = bigrams(&a);
    let b_grams = bigrams(&b);
    if a_grams.is_empty() || b_grams.is_empty() {
        return 0.0;
    }
    let common = a_grams.intersection(&b_grams).count();
    (2.0 * common as f32) / (a_grams.len() + b_grams.len()) as f32
}

pub fn title_similarity(left: &str, right: &str) -> f32 {
    let a = normalize_title(left);
    let b = normalize_title(right);
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    if a.contains(&b) || b.contains(&a) {
        let (long, short) = if a.chars().count() >= b.chars().count() {
            (a, b)
        } else {
            (b, a)
        };
        let ratio = short.chars().count() as f32 / long.chars().count().max(1) as f32;
        return 0.6 + 0.35 * ratio;
    }
    bigram_similarity(&a, &b)
}

/// 返回两个标题集合之间的最高相似度（0..=1）。
pub fn best_title_similarity(candidates: &[String], queries: &[String]) -> f32 {
    let mut best = 0.0f32;
    for candidate in candidates {
        if candidate.trim().is_empty() {
            continue;
        }
        for query in queries {
            let score = title_similarity(candidate, query);
            if score > best {
                best = score;
            }
        }
    }
    best
}

fn season_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:第\s*([0-9]+|[一二三四五六七八九十两]+)\s*[季期部])|(?:season\s*([0-9]+))|(?:([0-9]+)(?:st|nd|rd|th)\s*season)|(?:(?:^|[^a-z0-9])s([0-9]{1,2})(?:[^a-z0-9]|$))",
        )
        .expect("season regex")
    })
}

fn parse_chinese_number(text: &str) -> Option<u32> {
    if let Ok(value) = text.parse::<u32>() {
        return Some(value);
    }
    let mut total = 0u32;
    let mut current = 0u32;
    let mut any = false;
    for ch in text.chars() {
        let digit = match ch {
            '零' | '〇' => 0,
            '一' => 1,
            '二' | '两' => 2,
            '三' => 3,
            '四' => 4,
            '五' => 5,
            '六' => 6,
            '七' => 7,
            '八' => 8,
            '九' => 9,
            '十' => 10,
            '百' => 100,
            _ => return None,
        };
        any = true;
        if digit == 10 || digit == 100 {
            if current == 0 {
                current = 1;
            }
            total += current * digit;
            current = 0;
        } else {
            current = current * 10 + digit;
        }
    }
    (any && total + current > 0).then_some(total + current)
}

/// 从标题中解析明确的季数，例如「第二季」「Season 2」「2nd Season」「S2」。
pub fn season_number(title: &str) -> Option<u32> {
    let captures = season_regex().captures(title)?;
    let raw = captures
        .get(1)
        .or_else(|| captures.get(2))
        .or_else(|| captures.get(3))
        .or_else(|| captures.get(4))?
        .as_str();
    parse_chinese_number(raw)
}

/// 标题集合中第一个明确的季数。
pub fn expected_season(titles: &[String]) -> Option<u32> {
    titles.iter().find_map(|title| season_number(title))
}

pub fn year_from_unix(timestamp: i64) -> Option<u32> {
    if timestamp <= 0 {
        return None;
    }
    let days = timestamp.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = mp + if mp < 10 { 3 } else { -9 };
    if month <= 2 {
        year += 1;
    }
    (1900..=2200).contains(&year).then_some(year as u32)
}

pub fn parse_year_prefix(text: &str) -> Option<u32> {
    let digits: String = text
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .take(4)
        .collect();
    if digits.len() != 4 {
        return None;
    }
    let year = digits.parse::<u32>().ok()?;
    (1900..=2200).contains(&year).then_some(year)
}

pub fn extract_year(text: &str) -> Option<u32> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?:19|20)[0-9]{2}").expect("year regex"));
    re.find(text)
        .and_then(|m| m.as_str().parse::<u32>().ok())
        .filter(|year| (1900..=2200).contains(year))
}

pub fn color_from_rgb(rgb: u32) -> String {
    format!("#{:06X}", rgb & 0x00FF_FFFF)
}

pub fn parse_hex_color(text: &str) -> Option<String> {
    let raw = text.trim().strip_prefix('#')?;
    if raw.len() != 6 || !raw.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return None;
    }
    Some(format!("#{}", raw.to_ascii_uppercase()))
}

/// 清洗弹幕正文：去掉控制字符、换行变空格、限制长度。始终按纯文本处理。
pub fn sanitize_comment(input: &str) -> String {
    let mut out = String::with_capacity(input.len().min(240));
    for ch in input.chars() {
        if ch == '\r' || ch == '\n' || ch == '\t' {
            out.push(' ');
        } else if !ch.is_control() {
            out.push(ch);
        }
        if out.chars().count() >= 160 {
            break;
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn percent_encode(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len() * 3);
    for byte in input.as_bytes() {
        let unescaped = byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.' | b'~');
        if unescaped {
            out.push(*byte as char);
        } else {
            out.push('%');
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0f) as usize] as char);
        }
    }
    out
}

/// 去掉巴哈姆特视频标题末尾的 `[1]`、`[中文配音]` 等标记。
pub fn strip_baha_episode_suffix(title: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"\s*\[\s*[0-9]+\s*\]\s*(?:\[[^\]]*\])?\s*$").expect("baha suffix regex")
    });
    re.replace(title.trim(), "").trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_bilibili_highlight_tags_and_entities() {
        assert_eq!(
            strip_tags("<em class=\"keyword\">葬送的芙莉莲</em> 中配版"),
            "葬送的芙莉莲 中配版"
        );
        assert_eq!(strip_tags("A &amp; B &#x4E2D;"), "A & B 中");
    }

    #[test]
    fn title_similarity_prefers_exact_and_contained() {
        assert_eq!(title_similarity("葬送的芙莉莲", "葬送的芙莉莲"), 1.0);
        let contained = title_similarity("葬送的芙莉莲 中配版", "葬送的芙莉莲");
        assert!(contained > 0.6 && contained < 1.0);
        assert!(title_similarity("葬送のフリーレン", "葬送的芙莉莲") < 0.5);
    }

    #[test]
    fn parses_season_markers() {
        assert_eq!(season_number("我独自升级 第二季"), Some(2));
        assert_eq!(season_number("SPY×FAMILY Season 3"), Some(3));
        assert_eq!(season_number("2nd Season"), Some(2));
        assert_eq!(season_number("MASHLE S2"), Some(2));
        assert_eq!(season_number("葬送的芙莉莲"), None);
        assert_eq!(parse_chinese_number("十二"), Some(12));
        assert_eq!(parse_chinese_number("二十一"), Some(21));
    }

    #[test]
    fn parses_years() {
        assert_eq!(year_from_unix(1_695_945_600), Some(2023));
        assert_eq!(extract_year("年份：2023/09 共 28 集"), Some(2023));
        assert_eq!(parse_year_prefix("2024-01-06"), Some(2024));
    }

    #[test]
    fn maps_colors_and_percent_encoding() {
        assert_eq!(parse_hex_color("#ff00aa"), Some("#FF00AA".to_owned()));
        assert_eq!(parse_hex_color("red"), None);
        assert_eq!(color_from_rgb(16_777_215), "#FFFFFF");
        assert_eq!(percent_encode("a b&中"), "a%20b%26%E4%B8%AD");
    }

    #[test]
    fn sanitizes_comments() {
        assert_eq!(sanitize_comment("  hello\nworld\u{7}  "), "hello world");
        assert_eq!(
            strip_baha_episode_suffix("葬送的芙莉蓮 [1] [中文配音]"),
            "葬送的芙莉蓮"
        );
        assert_eq!(
            strip_baha_episode_suffix("葬送的芙莉蓮 [1]"),
            "葬送的芙莉蓮"
        );
    }
}
