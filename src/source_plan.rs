//! 自动选源：把已排序的 RSS 候选转成播放器可直接尝试的清单。
//!
//! 这里只做「过滤、去重、标注 PikPak 是否可用」，不探测网络。BT 候选不是
//! 在线镜像，播放阶段最多只回退一条，避免把用户晾在多个死种上。

use std::collections::HashSet;

use ani_source::Release;

use crate::media::EpisodeRef;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedSource {
    pub source: String,
    /// 稳定标识：优先 infohash，其次规范化标题，用于界面增量更新去重。
    pub key: String,
    pub label: String,
    pub title: String,
    pub prefer_pikpak: bool,
    /// 这条候选在种子 / 磁力里对应的集号。
    pub episode: Option<u32>,
}

pub fn plan(releases_json: &str, limit: usize) -> Vec<PlannedSource> {
    let releases = serde_json::from_str::<Vec<Release>>(releases_json).unwrap_or_default();
    from_releases(&releases, limit)
}

pub fn from_releases(releases: &[Release], limit: usize) -> Vec<PlannedSource> {
    let mut seen_sources = HashSet::new();
    let mut seen_keys = HashSet::new();
    releases
        .iter()
        .filter_map(|release| {
            let magnet = release.magnet_url.trim();
            let stream_url = release.torrent_url.trim();
            let source = if let Some(stream) = &release.stream {
                if ani_source::is_stream_uri(stream_url) {
                    Some(stream_url.to_owned())
                } else {
                    Some(ani_source::encode_stream_uri(stream))
                }
            } else if magnet.starts_with("magnet:") {
                Some(magnet.to_owned())
            } else {
                magnet_for_infohash(&release.infohash).or_else(|| {
                    let url = stream_url;
                    (!url.is_empty()).then(|| url.to_owned())
                })
            }?;
            let key = candidate_key(release, &source);
            if !seen_sources.insert(source.clone()) || !seen_keys.insert(key.clone()) {
                return None;
            }
            let external = release.subtitle.eq_ignore_ascii_case("EXTERNAL");
            Some(PlannedSource {
                prefer_pikpak: release.stream.is_none()
                    && source.starts_with("magnet:")
                    && !external,
                source,
                key,
                label: label(release),
                title: release.title.trim().to_owned(),
                episode: EpisodeRef::from_optional(release.episode, release.source_episode)
                    .source_number(),
            })
        })
        .take(limit)
        .collect()
}

pub fn magnet_for_infohash(infohash: &str) -> Option<String> {
    let hash = infohash.trim();
    (hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| format!("magnet:?xt=urn:btih:{}", hash.to_ascii_lowercase()))
}

fn label(release: &Release) -> String {
    let group = {
        let group = release.group.trim();
        if group.is_empty() {
            "未知字幕组"
        } else {
            group
        }
    };
    let mut parts = vec![group.to_owned()];
    if !release.resolution.trim().is_empty() {
        parts.push(release.resolution.trim().to_owned());
    }
    if let Some(subtitle) = subtitle_label(&release.subtitle) {
        parts.push(subtitle.to_owned());
    }
    if !release.source.trim().is_empty() {
        parts.push(release.source.trim().to_owned());
    }
    if release.stream.is_some() {
        parts.push("流媒体".to_owned());
    }
    if release.is_batch() && !release.episode_key.trim().is_empty() {
        parts.push(format!("合集 {}", release.episode_key.trim()));
    }
    parts.join(" · ")
}

fn candidate_key(release: &Release, source: &str) -> String {
    if release.stream.is_some() {
        return format!("stream:{source}");
    }
    let hash = release.infohash.trim();
    if hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return format!("hash:{}", hash.to_ascii_lowercase());
    }
    let title: String = release
        .title
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    if !title.is_empty() {
        return format!("title:{}", title.to_lowercase());
    }
    format!("source:{source}")
}

fn subtitle_label(kind: &str) -> Option<&'static str> {
    match kind.to_ascii_uppercase().as_str() {
        "INTERNAL" => Some("内封"),
        "EMBEDDED" | "HARDSUB" | "BURNED" => Some("内嵌"),
        "EXTERNAL" => Some("外挂"),
        "NONE" => Some("无字幕"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(infohash: &str, subtitle: &str, torrent_url: &str) -> Release {
        Release {
            infohash: infohash.to_owned(),
            torrent_url: torrent_url.to_owned(),
            title: "Show".to_owned(),
            group: "Group".to_owned(),
            resolution: "1080p".to_owned(),
            subtitle: subtitle.to_owned(),
            episode_key: "1".to_owned(),
            ..Release::default()
        }
    }

    #[test]
    fn magnet_sources_prefer_pikpak_but_external_subtitles_do_not() {
        let sources = from_releases(
            &[
                release("0123456789abcdef0123456789abcdef01234567", "INTERNAL", ""),
                release("89abcdef0123456789abcdef0123456789abcdef", "EXTERNAL", ""),
            ],
            10,
        );
        assert!(sources[0].prefer_pikpak);
        assert!(!sources[1].prefer_pikpak);
        assert_eq!(sources[0].label, "Group · 1080p · 内封");
        assert_eq!(sources[0].title, "Show");
    }

    #[test]
    fn torrent_url_is_used_when_the_infohash_is_missing() {
        let sources = from_releases(
            &[release("", "INTERNAL", "https://example.com/a.torrent")],
            10,
        );
        assert_eq!(sources[0].source, "https://example.com/a.torrent");
        assert!(!sources[0].prefer_pikpak);
    }

    #[test]
    fn complete_magnet_from_the_feed_is_used_before_the_bare_infohash() {
        let mut release = release("0123456789abcdef0123456789abcdef01234567", "INTERNAL", "");
        release.magnet_url =
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&tr=udp://tracker"
                .to_owned();

        let sources = from_releases(&[release], 10);
        assert!(sources[0].source.contains("tr=udp"));
        assert!(sources[0].prefer_pikpak);
    }

    #[test]
    fn source_site_is_part_of_the_candidate_label() {
        let mut release = release("0123456789abcdef0123456789abcdef01234567", "INTERNAL", "");
        release.source = "Mikan".to_owned();

        let sources = from_releases(&[release], 10);
        assert_eq!(sources[0].label, "Group · 1080p · 内封 · Mikan");
    }

    #[test]
    fn planned_source_keeps_the_matched_source_episode() {
        let mut release = release("0123456789abcdef0123456789abcdef01234567", "INTERNAL", "");
        release.source_episode = Some(3);

        let sources = from_releases(&[release], 10);
        assert_eq!(sources[0].episode, Some(3));
    }

    #[test]
    fn duplicates_and_empty_sources_are_dropped() {
        let sources = from_releases(
            &[
                release("0123456789abcdef0123456789abcdef01234567", "INTERNAL", ""),
                release("0123456789ABCDEF0123456789ABCDEF01234567", "INTERNAL", ""),
                release("", "INTERNAL", ""),
            ],
            10,
        );
        assert_eq!(sources.len(), 1);
    }

    #[test]
    fn same_title_without_a_hash_is_only_listed_once() {
        let mut first = release("", "INTERNAL", "https://example.com/a.torrent");
        first.title = "Show".to_owned();
        let mut second = release("", "INTERNAL", "https://example.com/b.torrent");
        second.title = " Show ".to_owned();

        let sources = from_releases(&[first, second], 10);

        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].key, "title:show");
    }

    #[test]
    fn limit_is_applied_after_deduplication() {
        let sources = from_releases(
            &[
                release("0123456789abcdef0123456789abcdef01234567", "INTERNAL", ""),
                release("89abcdef0123456789abcdef0123456789abcdef", "INTERNAL", ""),
            ],
            1,
        );
        assert_eq!(sources.len(), 1);
    }

    #[test]
    fn parses_the_same_json_the_source_page_uses() {
        let payload = serde_json::to_string(&vec![json!({
            "infohash": "0123456789abcdef0123456789abcdef01234567",
            "torrent_url": "",
            "title": "Show",
            "group": "Group",
            "resolution": "1080p",
            "languages": ["CHS"],
            "subtitle": "INTERNAL",
            "episode_key": "1",
            "source_episode": 3,
            "file_size": 600
        })])
        .expect("json");
        let sources = plan(&payload, 6);
        assert_eq!(sources.len(), 1);
        assert!(sources[0].source.contains("0123456789abcdef"));
        assert_eq!(sources[0].episode, Some(3));
    }

    #[test]
    fn stream_releases_become_non_pikpak_candidates_with_stable_keys() {
        let mut release = ani_source::stream_release(
            "测试插件",
            "Show",
            Some(2),
            "线路 A",
            ani_source::StreamRelease {
                source_ref: "kz:abc".to_owned(),
                factory_id: "kazumi".to_owned(),
                channel: "线路 A".to_owned(),
                resolution: "1080P".to_owned(),
                languages: vec!["CHS".to_owned()],
                ..ani_source::StreamRelease::default()
            },
        );
        release.source_episode = Some(2);

        let sources = from_releases(&[release.clone()], 10);

        assert_eq!(sources.len(), 1);
        assert!(ani_source::is_stream_uri(&sources[0].source));
        assert!(!sources[0].prefer_pikpak);
        assert!(sources[0].label.contains("流媒体"), "{}", sources[0].label);
        assert!(sources[0].key.starts_with("stream:"));
        assert_eq!(sources[0].episode, Some(2));

        let duplicate = from_releases(&[release.clone(), release], 10);
        assert_eq!(duplicate.len(), 1);
    }
}
