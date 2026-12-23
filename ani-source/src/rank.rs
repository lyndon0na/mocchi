//! 候选排序：先把「能播、对口」的排前面，质量差异可以改变单集 / 合集次序。

use crate::rss::Release;

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

/// `1-28` 是否覆盖第 N 集。
pub fn episode_covers(key: &str, episode: u32) -> bool {
    let first = key.split('+').next().unwrap_or("");
    if let Some((start, end)) = first.split_once('-') {
        let (Ok(start), Ok(end)) = (start.trim().parse::<u32>(), end.trim().parse::<u32>()) else {
            return false;
        };
        return start <= episode && episode <= end;
    }
    first.trim().parse::<u32>() == Ok(episode)
}

/// `key` 是否覆盖任意一个目标集号。
pub fn episode_covers_any(key: &str, episodes: &[u32]) -> bool {
    episodes.iter().any(|episode| episode_covers(key, *episode))
}

pub fn release_covers_any(release: &Release, episodes: &[u32]) -> bool {
    release.full_collection || episode_covers_any(&release.episode_key, episodes)
}

pub fn rank(releases: &mut [Release], target: Option<u32>) {
    rank_for_episodes(releases, target.as_slice());
}

/// 同时接受多套集号排序；同一候选只按最高匹配档计一次分。
pub fn rank_for_episodes(releases: &mut [Release], episodes: &[u32]) {
    for release in releases.iter_mut() {
        release.score = score(release, episodes);
    }
    releases.sort_by(|left, right| {
        right
            .score
            .cmp(&left.score)
            .then_with(|| date_key(&right.published_at).cmp(&date_key(&left.published_at)))
            .then_with(|| left.title.cmp(&right.title))
    });
}

fn score(release: &Release, episodes: &[u32]) -> i32 {
    let mut score = 0;

    if !episodes.is_empty() {
        if release
            .episode
            .is_some_and(|episode| episodes.contains(&episode))
            && !release.is_batch()
        {
            score += 35;
        } else if release_covers_any(release, episodes) {
            score += 25;
        }
    }

    if release.has_chinese_subtitle() {
        score += 25;
    } else if title_has_chinese(&release.title) {
        score += 20;
    }
    let upper = release.languages.join(",").to_ascii_uppercase();
    if upper.contains("CHS") && upper.contains("CHT") {
        score += 15;
    }
    match release.subtitle.to_ascii_uppercase().as_str() {
        "INTERNAL" => score += 15,
        "EMBEDDED" => score += 10,
        "EXTERNAL" => score += 5,
        "NONE" => score -= 10,
        _ => {}
    }

    match release.resolution.to_ascii_lowercase().as_str() {
        "1080p" => score += 30,
        "2160p" => score += 20,
        "720p" => score += 10,
        _ => {}
    }

    let per_episode = match release.episode_range() {
        Some((start, end)) if end >= start => Some(release.file_size / u64::from(end - start + 1)),
        None if release.full_collection => None,
        _ => Some(release.file_size),
    };
    if let Some(per_episode) = per_episode {
        if release.file_size == 0 {
            // 公开 RSS 不一定给大小，未知不应比「明显太小」更差。
        } else if (200 * MIB..=2 * GIB).contains(&per_episode) {
            score += 25;
        } else if per_episode > 6 * GIB {
            score -= 25;
        } else if per_episode < 80 * MIB {
            score -= 15;
        }
    }

    if release
        .tags
        .iter()
        .any(|tag| tag.eq_ignore_ascii_case("BDRip") || tag.eq_ignore_ascii_case("WebRip"))
    {
        score += 5;
    }

    score
}

fn title_has_chinese(title: &str) -> bool {
    let upper = title.to_ascii_uppercase();
    title.contains('简')
        || title.contains('繁')
        || upper.contains("CHS")
        || upper.contains("CHT")
        || upper.contains("CHI ")
}

/// RFC 2822 日期只取年月日，用于同分排序；解析失败时排最后。
fn date_key(text: &str) -> (i32, u32, u32) {
    if let Some(date) = text.get(0..10) {
        let mut parts = date.split('-');
        if let (Some(year), Some(month), Some(day)) = (parts.next(), parts.next(), parts.next()) {
            if let (Ok(year), Ok(month), Ok(day)) = (
                year.parse::<i32>(),
                month.parse::<u32>(),
                day.parse::<u32>(),
            ) {
                return (year, month, day);
            }
        }
    }

    let parts: Vec<&str> = text.split_whitespace().collect();
    if parts.len() < 4 {
        return (0, 0, 0);
    }
    let day = parts[1].parse().unwrap_or(0);
    let month = match parts[2].to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => 0,
    };
    let year = parts[3].parse().unwrap_or(0);
    (year, month, day)
}
