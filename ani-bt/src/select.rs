use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;

use crate::{Entry, VideoFile};

const VIDEO_EXTS: &[&str] = &[
    "mkv", "mp4", "webm", "avi", "mov", "ts", "m2ts", "m4v", "flv", "wmv",
];
const SUBTITLE_EXTS: &[&str] = &["ass", "srt", "ssa", "vtt"];
const MAX_SUBTITLES: usize = 8;

/// 一次播放要用到的文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Selection {
    pub video: Entry,
    pub subtitles: Vec<Entry>,
}

/// 列出可播放视频，按集数升序；识别不到集数的排在最后，同集数按大小降序。
pub(crate) fn video_files(entries: &[Entry]) -> Vec<VideoFile> {
    let mut videos: Vec<&Entry> = entries
        .iter()
        .filter(|entry| is_video(entry) && entry.len > 0 && !ignored_video(&entry.path))
        .collect();
    if videos.is_empty() {
        videos = entries
            .iter()
            .filter(|entry| is_video(entry) && entry.len > 0)
            .collect();
    }
    let mut files: Vec<VideoFile> = videos
        .into_iter()
        .map(|entry| VideoFile {
            index: entry.index,
            path: entry.path.clone(),
            len: entry.len,
            episode: episode_number(&entry.path),
        })
        .collect();
    files.sort_by(|left, right| match (left.episode, right.episode) {
        (Some(left_episode), Some(right_episode)) => left_episode
            .cmp(&right_episode)
            .then_with(|| right.len.cmp(&left.len)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => right.len.cmp(&left.len),
    });
    files
}

/// 有集数上下文时优先选对应集；只有一个视频时直接用它。
pub(crate) fn auto_video(videos: &[VideoFile], episode: Option<u32>) -> Option<VideoFile> {
    if let Some(episode) = episode {
        if let Some(video) = videos
            .iter()
            .filter(|video| video.episode == Some(episode))
            .max_by_key(|video| video.len)
        {
            return Some(video.clone());
        }
    }
    if videos.len() == 1 {
        return videos.first().cloned();
    }
    None
}

/// 按用户选中的文件生成播放选择；字幕跟随这个视频重新匹配。
pub(crate) fn selection(
    entries: &[Entry],
    tags: &[String],
    video_index: usize,
) -> Result<Selection, String> {
    let video = entries
        .iter()
        .find(|entry| entry.index == video_index && is_video(entry) && entry.len > 0)
        .cloned()
        .ok_or_else(|| "所选文件不是可播放视频".to_owned())?;
    let subtitle_entries: Vec<&Entry> = entries
        .iter()
        .filter(|entry| is_subtitle(entry) && entry.len > 0)
        .collect();
    let subtitles = match_subtitles(&video, &subtitle_entries, tags);

    Ok(Selection { video, subtitles })
}

pub(crate) fn is_video(entry: &Entry) -> bool {
    entry
        .path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            VIDEO_EXTS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

pub(crate) fn is_subtitle(entry: &Entry) -> bool {
    entry
        .path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            SUBTITLE_EXTS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

fn ignored_video(path: &Path) -> bool {
    const IGNORED: &[&str] = &[
        "sample", "trailer", "preview", "promo", "menu", "ncop", "nced", "pv", "cm", "extra",
        "bonus", "特典", "映像", "预告", "花絮", "广告",
    ];
    path.iter().any(|component| {
        let lower = component.to_string_lossy().to_lowercase();
        if lower.contains('特')
            || lower.contains('预')
            || lower.contains('花')
            || lower.contains('广')
        {
            return IGNORED.iter().any(|word| lower.contains(word));
        }
        split_tokens(&lower)
            .iter()
            .any(|token| IGNORED.iter().any(|word| token == word))
    })
}

fn split_tokens(value: &str) -> Vec<String> {
    value
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn match_subtitles(video: &Entry, subtitles: &[&Entry], tags: &[String]) -> Vec<Entry> {
    let video_episode = episode_number(&video.path);
    let video_stem = stem_lower(&video.path);
    let video_dir = video.path.parent();
    let mut scored: Vec<(u32, usize, &Entry)> = subtitles
        .iter()
        .filter_map(|subtitle| {
            let score = subtitle_score(subtitle, &video_stem, video_dir, video_episode, tags)?;
            Some((score, subtitle.index, *subtitle))
        })
        .collect();

    if scored.is_empty() && subtitles.len() == 1 {
        // 只有一个字幕文件时，文件名完全没有集数线索也允许挂上；
        // 这是「单集磁力 + sub.ass」这类手工种子的常见情况。
        let subtitle = subtitles[0];
        let explicit_mismatch = matches!(
            (video_episode, episode_number(&subtitle.path)),
            (Some(video), Some(other)) if video != other
        );
        if !explicit_mismatch && subtitle.len <= 16 * 1024 * 1024 {
            scored.push((10, subtitle.index, subtitle));
        }
    }

    scored.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    scored
        .into_iter()
        .take(MAX_SUBTITLES)
        .map(|(_, _, entry)| entry.clone())
        .collect()
}

fn subtitle_score(
    subtitle: &Entry,
    video_stem: &str,
    video_dir: Option<&Path>,
    video_episode: Option<u32>,
    tags: &[String],
) -> Option<u32> {
    let subtitle_stem = stem_lower(&subtitle.path);
    let same_dir = subtitle.path.parent() == video_dir;
    let exact_stem = !video_stem.is_empty() && subtitle_stem == video_stem;
    let subtitle_episode = episode_number(&subtitle.path);

    let mut score = if exact_stem {
        if same_dir {
            1000
        } else {
            900
        }
    } else {
        match (video_episode, subtitle_episode) {
            (Some(video), Some(subtitle)) if video == subtitle => {
                if same_dir {
                    840
                } else {
                    800
                }
            }
            (Some(_), Some(_)) => return None,
            (Some(_), None) if same_dir => 500,
            (None, None) if same_dir => 600,
            (None, None) => 300,
            _ => return None,
        }
    };

    if let Some(rank) = language_rank(&subtitle.path, tags) {
        score += 100u32.saturating_sub(rank as u32 * 8);
    }
    if is_forced_or_signs(&subtitle.path) {
        score = score.saturating_sub(220);
    }
    Some(score)
}

fn stem_lower(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn language_rank(path: &Path, tags: &[String]) -> Option<usize> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let tokens = split_tokens(&name);
    tags.iter().position(|tag| {
        let tag = tag.to_lowercase();
        if tag.is_ascii() {
            tokens.iter().any(|token| token == &tag)
        } else {
            name.contains(&tag)
        }
    })
}

fn is_forced_or_signs(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    const MARKERS: &[&str] = &[
        "sign", "signs", "song", "songs", "lyric", "lyrics", "karaoke", "forced", "歌词", "特效",
    ];
    let tokens = split_tokens(&name);
    MARKERS.iter().any(|marker| {
        if marker.is_ascii() {
            tokens.iter().any(|token| token == marker)
        } else {
            name.contains(marker)
        }
    })
}

fn episode_number(path: &Path) -> Option<u32> {
    let stem = path.file_stem()?.to_string_lossy();
    let lower = stem.to_lowercase();
    for regex in episode_patterns() {
        for capture in regex.captures_iter(&lower) {
            if let Some(value) = capture
                .get(1)
                .and_then(|value| value.as_str().parse::<u32>().ok())
                .filter(|value| valid_episode(*value))
            {
                return Some(value);
            }
        }
    }
    None
}

fn episode_patterns() -> &'static [Regex] {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        [
            r"(?i)(?:^|[^a-z0-9])s\d{1,2}e(\d{1,4})(?:[^0-9]|$)",
            r"第\s*(\d{1,4})\s*[话話集]",
            r"(?i)(?:^|[^a-z0-9])ep?(?:isode)?[\s._-]*(\d{1,4})(?:[^0-9]|$)",
            r"\[(\d{1,4})(?:v\d+)?\]",
            r"(?:^|[^a-z0-9])-\s*(\d{1,4})(?:v\d)?(?:[\s._\-\[]|$)",
            r"(?:^|[\s._\-\[])(\d{1,4})(?:v\d)?(?:[\s._\-\]]|$)",
        ]
        .into_iter()
        .map(|pattern| Regex::new(pattern).expect("内置集数正则有效"))
        .collect()
    })
}

fn valid_episode(value: u32) -> bool {
    if value == 0 || value >= 10_000 {
        return false;
    }
    if matches!(
        value,
        264 | 265 | 266 | 480 | 540 | 576 | 720 | 1080 | 1440 | 2160 | 4320
    ) {
        return false;
    }
    !(1900..=2100).contains(&value)
}

pub(crate) fn video_title(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| "BT 视频".to_owned())
}

pub(crate) fn safe_file_name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "subtitle".to_owned());
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| {
            ext.chars()
                .filter(|ch| ch.is_ascii_alphanumeric())
                .collect::<String>()
        })
        .filter(|ext| !ext.is_empty());
    let stem: String = stem
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || matches!(ch, '.' | '_' | '-' | '(' | ')' | '[' | ']') {
                ch
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let mut safe = if stem.is_empty() {
        "subtitle".to_owned()
    } else {
        stem
    };
    if let Some(extension) = extension {
        safe.push('.');
        safe.push_str(&extension);
    }
    safe
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn entry(index: usize, path: &str, len: u64) -> Entry {
        Entry {
            index,
            path: PathBuf::from(path),
            len,
        }
    }

    fn tags() -> Vec<String> {
        vec!["chs".into(), "cht".into()]
    }

    #[test]
    fn requested_episode_wins_in_a_batch() {
        let entries = vec![
            entry(0, "Show/Sample/sample.mkv", 900 * 1024 * 1024),
            entry(1, "Show/Show - 03.mkv", 300 * 1024 * 1024),
            entry(2, "Show/Show - 04.mkv", 700 * 1024 * 1024),
            entry(3, "Show/readme.txt", 10),
        ];
        let videos = video_files(&entries);
        assert_eq!(auto_video(&videos, Some(3)).unwrap().index, 1);
        assert_eq!(auto_video(&videos, Some(4)).unwrap().index, 2);
    }

    #[test]
    fn same_episode_prefers_the_larger_version() {
        let entries = vec![
            entry(0, "Show/Show - 03.720p.mkv", 300),
            entry(1, "Show/Show - 03.1080p.mkv", 700),
        ];
        let videos = video_files(&entries);
        assert_eq!(auto_video(&videos, Some(3)).unwrap().index, 1);
    }

    #[test]
    fn a_missing_episode_asks_for_a_choice_instead_of_guessing() {
        let entries = vec![
            entry(0, "Show/Show - 01.mkv", 300),
            entry(1, "Show/Show - 02.mkv", 700),
        ];
        let videos = video_files(&entries);
        assert!(auto_video(&videos, Some(3)).is_none());
        assert!(auto_video(&videos, None).is_none());
    }

    #[test]
    fn a_single_video_plays_without_a_choice() {
        let entries = vec![entry(0, "Show/Show.mkv", 700)];
        let videos = video_files(&entries);
        assert_eq!(auto_video(&videos, None).unwrap().index, 0);
        assert_eq!(auto_video(&videos, Some(3)).unwrap().index, 0);
    }

    #[test]
    fn samples_are_not_used_when_the_only_other_video_is_small() {
        let entries = vec![
            entry(0, "Show/Sample/sample.mkv", 900 * 1024 * 1024),
            entry(1, "Show/Show - 03.mp4", 200 * 1024 * 1024),
        ];
        let videos = video_files(&entries);
        assert_eq!(videos.len(), 1);
        assert_eq!(videos[0].index, 1);
    }

    #[test]
    fn no_video_reports_a_readable_error() {
        let entries = vec![entry(0, "Show/readme.txt", 10)];
        assert!(video_files(&entries).is_empty());
    }

    #[test]
    fn subtitles_match_the_same_episode_and_prefer_language() {
        let entries = vec![
            entry(0, "Show/Show - 03.mkv", 700),
            entry(1, "Show/Show - 02.chs.ass", 100),
            entry(2, "Show/Show - 03.cht.ass", 100),
            entry(3, "Show/Show - 03.chs.ass", 100),
            entry(4, "Show/Show - 03.forced.chs.ass", 100),
        ];
        let selection = selection(&entries, &tags(), 0).unwrap();
        let names: Vec<String> = selection
            .subtitles
            .iter()
            .map(|entry| {
                entry
                    .path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(
            names,
            [
                "Show - 03.chs.ass",
                "Show - 03.cht.ass",
                "Show - 03.forced.chs.ass"
            ]
        );
    }

    #[test]
    fn subtitles_from_a_subs_folder_match_by_episode() {
        let entries = vec![
            entry(0, "Show/Show - 03.mkv", 700),
            entry(1, "Show/Subs/Show - 03.chs.ass", 100),
        ];
        let selection = selection(&entries, &tags(), 0).unwrap();
        assert_eq!(selection.subtitles.len(), 1);
        assert_eq!(selection.subtitles[0].index, 1);
    }

    #[test]
    fn a_different_episode_is_not_attached() {
        let entries = vec![
            entry(0, "Show/Show - 03.mkv", 700),
            entry(1, "Show/Show - 04.chs.ass", 100),
        ];
        assert!(selection(&entries, &tags(), 0)
            .unwrap()
            .subtitles
            .is_empty());
    }

    #[test]
    fn one_unlabelled_subtitle_is_used_for_an_unlabelled_video() {
        let entries = vec![
            entry(0, "Movie/Movie.mkv", 700),
            entry(1, "Movie/sub.ass", 100),
        ];
        assert_eq!(selection(&entries, &tags(), 0).unwrap().subtitles.len(), 1);
    }

    #[test]
    fn episode_parser_handles_common_scene_names() {
        assert_eq!(episode_number(Path::new("Show.S01E03.1080p.mkv")), Some(3));
        assert_eq!(
            episode_number(Path::new("[Sub] Show - 03 [1080p].mkv")),
            Some(3)
        );
        assert_eq!(episode_number(Path::new("Show 第12话.mkv")), Some(12));
        assert_eq!(episode_number(Path::new("Show EP07.mp4")), Some(7));
        assert_eq!(
            episode_number(Path::new(
                "[GM-Team][国漫][仙剑奇侠传三][Sword and Fairy 3][2026][13][HEVC][GB][4K].mp4"
            )),
            Some(13)
        );
        assert_eq!(episode_number(Path::new("Show 2023 1080p.mkv")), None);
        assert_eq!(episode_number(Path::new("Show x265 10bit.mkv")), None);
    }

    #[test]
    fn long_unicode_subtitle_names_keep_their_extension() {
        let long = format!("{}.ass", "字幕".repeat(100));
        let safe = safe_file_name(Path::new(&long));
        assert!(safe.ends_with(".ass"));
        assert!(safe.chars().count() <= 80 + ".ass".len());
    }
}
