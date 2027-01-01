//! 自动选源：把已排序的 RSS 候选转成播放器可直接尝试的清单。
//!
//! 这里只做「过滤、非流媒体去重、标注 PikPak 是否可用」，不探测网络。
//! 流媒体候选保留所有来源和线路，数量超过上限时按来源轮询选取；播放阶段
//! 按排序逐条尝试，直到成功或没有剩余候选。

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use mocchi_source::Release;

use crate::media::EpisodeRef;
use crate::source_prefs::{PlaybackPriority, SourcePrefsStore};
use crate::stream_scores::{StreamScoreStore, StreamScoreView};

/// 流媒体线路的最多保留数量。
///
/// Animeko 订阅可能同时提供十几个源的几十条线路，不能与种子候选共用很小的
/// 自动尝试上限；超限时按来源轮询保留，保证每个来源都有线路进入候选。
const STREAM_PLAN_LIMIT: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedSource {
    pub source: String,
    /// 稳定标识：优先 infohash，其次规范化标题，用于界面增量更新去重。
    pub key: String,
    pub label: String,
    pub title: String,
    /// 流媒体来源分组；非流媒体为空，保持原来的扁平列表。
    pub group_key: String,
    pub group_label: String,
    pub icon_url: String,
    /// 流媒体来源站的本番剧详情页（缺失时为站点首页）；用于点击来源标题打开。
    pub subject_url: String,
    /// 流媒体线路名。
    pub channel: String,
    /// 流媒体线路的补充信息（分辨率、字幕等）。
    pub detail: String,
    pub prefer_pikpak: bool,
    /// 这条候选在种子 / 磁力里对应的集号。
    pub episode: Option<u32>,
    /// 是否属于当前番剧上次成功播放的流媒体来源。
    pub preferred: bool,
    /// 连续失败后是否降到候选末尾，只在当前番剧内生效。
    pub demoted: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PlanPreferences {
    pub subject_id: i32,
    pub priority: PlaybackPriority,
    pub preferred_stream_source: Option<String>,
    pub preferred_stream_channel: Option<String>,
    pub stream_scores: Vec<StreamScoreView>,
}

impl PlanPreferences {
    pub fn configured(subject_id: i32) -> Self {
        let prefs = SourcePrefsStore::new();
        Self::for_subject(subject_id, prefs.prefs().playback_priority)
    }

    pub fn for_subject(subject_id: i32, priority: PlaybackPriority) -> Self {
        let scores = StreamScoreStore::new();
        let preferred = scores.preferred_route(subject_id);
        Self {
            subject_id,
            priority,
            preferred_stream_source: preferred.as_ref().map(|(source, _)| source.clone()),
            preferred_stream_channel: preferred.map(|(_, channel)| channel),
            stream_scores: scores.views(),
        }
    }
}

struct Candidate {
    is_stream: bool,
    plan: PlannedSource,
    score: i32,
    original_index: usize,
}

impl Candidate {
    fn adjusted_score(&self, preferences: &PlanPreferences) -> i32 {
        self.score
            + if self.is_stream {
                stream_bonus(&self.plan.group_key, &self.plan.channel, preferences)
            } else {
                0
            }
    }
}

#[cfg(test)]
pub fn plan(releases_json: &str, limit: usize) -> Vec<PlannedSource> {
    plan_with_preferences(releases_json, limit, &PlanPreferences::default())
}

pub fn plan_with_preferences(
    releases_json: &str,
    limit: usize,
    preferences: &PlanPreferences,
) -> Vec<PlannedSource> {
    let releases = serde_json::from_str::<Vec<Release>>(releases_json).unwrap_or_default();
    from_releases_with_preferences(&releases, limit, STREAM_PLAN_LIMIT, preferences)
}

/// 自动选源清单的最大长度：非流媒体上限加上流媒体上限。
pub fn max_candidates(limit: usize) -> usize {
    limit.saturating_add(STREAM_PLAN_LIMIT)
}

#[cfg(test)]
pub fn from_releases(releases: &[Release], limit: usize) -> Vec<PlannedSource> {
    from_releases_with_preferences(releases, limit, limit, &PlanPreferences::default())
}

pub fn from_releases_with_preferences(
    releases: &[Release],
    limit: usize,
    stream_limit: usize,
    preferences: &PlanPreferences,
) -> Vec<PlannedSource> {
    let mut seen_sources = HashSet::new();
    let mut seen_keys = HashSet::new();
    let mut stream_key_counts: HashMap<String, usize> = HashMap::new();
    let mut non_stream_count = 0usize;
    let mut entries: Vec<Candidate> = Vec::new();
    let preferred_stream_source = preferences
        .preferred_stream_source
        .as_deref()
        .map(str::trim)
        .unwrap_or("");
    for (original_index, release) in releases.iter().enumerate() {
        let is_stream = release.stream.is_some();
        if !is_stream && non_stream_count >= limit {
            continue;
        }
        let magnet = release.magnet_url.trim();
        let stream_url = release.torrent_url.trim();
        let Some(source) = (if is_stream {
            if mocchi_source::is_stream_uri(stream_url) {
                Some(stream_url.to_owned())
            } else {
                release
                    .stream
                    .as_ref()
                    .map(mocchi_source::encode_stream_uri)
            }
        } else if magnet.starts_with("magnet:") {
            Some(magnet.to_owned())
        } else {
            magnet_for_infohash(&release.infohash).or_else(|| {
                let url = stream_url;
                (!url.is_empty()).then(|| url.to_owned())
            })
        }) else {
            continue;
        };
        let key = if is_stream {
            let base = candidate_key(release, &source);
            let count = stream_key_counts.entry(base.clone()).or_insert(0);
            *count += 1;
            if *count == 1 {
                base
            } else {
                format!("{base}#{}", *count)
            }
        } else {
            let key = candidate_key(release, &source);
            if !seen_sources.insert(source.clone()) || !seen_keys.insert(key.clone()) {
                continue;
            }
            non_stream_count += 1;
            key
        };
        let external = release.subtitle.eq_ignore_ascii_case("EXTERNAL");
        let stream = release.stream.as_ref();
        let group_key = stream
            .map(|stream| {
                let source_ref = stream.source_ref.trim();
                if source_ref.is_empty() {
                    release.source.trim()
                } else {
                    source_ref
                }
            })
            .unwrap_or("")
            .to_owned();
        let group_label = stream
            .map(|_| {
                let source = release.source.trim();
                if source.is_empty() {
                    "流媒体源"
                } else {
                    source
                }
            })
            .unwrap_or("")
            .to_owned();
        let icon_url = stream
            .map(|stream| stream.icon_url.trim().to_owned())
            .unwrap_or_default();
        let subject_url = stream
            .map(|stream| sanitized_page_url(&stream.subject_url))
            .unwrap_or_default();
        let channel = stream
            .map(|stream| {
                let channel = stream.channel.trim();
                if channel.is_empty() {
                    release.group.trim()
                } else {
                    channel
                }
            })
            .unwrap_or("")
            .to_owned();
        let detail = stream.map(|_| stream_detail(release)).unwrap_or_default();
        let preferred = is_stream && !group_key.is_empty() && group_key == preferred_stream_source;
        let demoted = is_stream && stream_route_recently_demoted(&group_key, &channel, preferences);
        entries.push(Candidate {
            is_stream,
            score: release.score,
            original_index,
            plan: PlannedSource {
                prefer_pikpak: stream.is_none() && source.starts_with("magnet:") && !external,
                source,
                key,
                label: label(release),
                title: release.title.trim().to_owned(),
                group_key,
                group_label,
                icon_url,
                subject_url,
                channel,
                detail,
                episode: EpisodeRef::from_optional(release.episode, release.source_episode)
                    .source_number(),
                preferred,
                demoted,
            },
        });
    }

    let stream_count = entries
        .iter()
        .filter(|candidate| candidate.is_stream)
        .count();
    let mut entries = if stream_count <= stream_limit {
        entries
    } else {
        let mut group_buckets: Vec<(String, Vec<usize>)> = Vec::new();
        let mut group_index: HashMap<String, usize> = HashMap::new();
        for (index, candidate) in entries.iter().enumerate() {
            if !candidate.is_stream {
                continue;
            }
            let bucket = *group_index
                .entry(candidate.plan.group_key.clone())
                .or_insert_with(|| {
                    group_buckets.push((candidate.plan.group_key.clone(), Vec::new()));
                    group_buckets.len() - 1
                });
            group_buckets[bucket].1.push(index);
        }
        for (_, indices) in &mut group_buckets {
            indices.sort_by(|left, right| {
                compare_candidates(&entries[*left], &entries[*right], preferences)
            });
        }
        group_buckets.sort_by(|(_, left), (_, right)| {
            compare_candidates(&entries[left[0]], &entries[right[0]], preferences)
        });
        let mut selected = HashSet::new();
        let mut cursor = 0usize;
        let mut remaining = stream_limit;
        while remaining > 0 {
            let mut progressed = false;
            for (_, indices) in &group_buckets {
                let Some(index) = indices.get(cursor) else {
                    continue;
                };
                selected.insert(*index);
                remaining -= 1;
                progressed = true;
                if remaining == 0 {
                    break;
                }
            }
            if !progressed {
                break;
            }
            cursor += 1;
        }
        entries
            .into_iter()
            .enumerate()
            .filter_map(|(index, candidate)| {
                (!candidate.is_stream || selected.contains(&index)).then_some(candidate)
            })
            .collect()
    };

    entries.sort_by(|left, right| compare_candidates(left, right, preferences));
    entries
        .into_iter()
        .map(|candidate| candidate.plan)
        .collect()
}

fn compare_candidates(
    left: &Candidate,
    right: &Candidate,
    preferences: &PlanPreferences,
) -> Ordering {
    let demoted_order = left.plan.demoted.cmp(&right.plan.demoted);
    if demoted_order != Ordering::Equal {
        return demoted_order;
    }

    let type_order = match preferences.priority {
        PlaybackPriority::StreamFirst => right.is_stream.cmp(&left.is_stream),
        PlaybackPriority::BtFirst => left.is_stream.cmp(&right.is_stream),
    };
    if type_order != Ordering::Equal {
        return type_order;
    }

    let preferred_order = right.plan.preferred.cmp(&left.plan.preferred);
    if preferred_order != Ordering::Equal {
        return preferred_order;
    }
    right
        .adjusted_score(preferences)
        .cmp(&left.adjusted_score(preferences))
        .then_with(|| {
            preferred_channel(right, preferences).cmp(&preferred_channel(left, preferences))
        })
        .then_with(|| left.original_index.cmp(&right.original_index))
}

fn preferred_channel(candidate: &Candidate, preferences: &PlanPreferences) -> bool {
    candidate.is_stream
        && candidate.plan.preferred
        && preferences
            .preferred_stream_channel
            .as_deref()
            .is_some_and(|channel| !channel.is_empty() && candidate.plan.channel == channel)
}

fn stream_route_recently_demoted(
    group_key: &str,
    channel: &str,
    preferences: &PlanPreferences,
) -> bool {
    preferences
        .stream_scores
        .iter()
        .find(|score| {
            score.subject_id == preferences.subject_id
                && score.source_ref == group_key
                && score.channel == channel
        })
        .is_some_and(StreamScoreView::is_recently_demoted)
}

fn stream_bonus(group_key: &str, channel: &str, preferences: &PlanPreferences) -> i32 {
    if let Some(score) = preferences.stream_scores.iter().find(|score| {
        score.subject_id == preferences.subject_id
            && score.source_ref == group_key
            && score.channel == channel
    }) {
        return score.bonus;
    }
    let scores = preferences
        .stream_scores
        .iter()
        .filter(|score| score.subject_id == preferences.subject_id && score.source_ref == group_key)
        .collect::<Vec<_>>();
    if scores.is_empty() {
        return 0;
    }
    let average_bonus =
        scores.iter().map(|score| score.bonus).sum::<i32>() as f64 / scores.len() as f64;
    average_bonus.round() as i32
}

/// 只透传 http(s) 网页地址，其余协议或无效地址一律丢弃。
fn sanitized_page_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    url::Url::parse(trimmed)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
        .map(|_| trimmed.to_owned())
        .unwrap_or_default()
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

fn stream_detail(release: &Release) -> String {
    let mut parts = Vec::new();
    if !release.resolution.trim().is_empty() {
        parts.push(release.resolution.trim().to_owned());
    }
    if !release.languages.is_empty() {
        parts.push(release.languages.join("/"));
    }
    parts.push("流媒体".to_owned());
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

    fn stream_release(source_ref: &str, channel: &str) -> Release {
        mocchi_source::stream_release(
            "测试源",
            "Show",
            Some(1),
            channel,
            mocchi_source::StreamRelease {
                source_ref: source_ref.to_owned(),
                factory_id: "web-selector".to_owned(),
                channel: channel.to_owned(),
                resolution: "1080P".to_owned(),
                languages: vec!["CHS".to_owned()],
                token: json!({ "line": channel }),
                ..mocchi_source::StreamRelease::default()
            },
        )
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
    fn stream_candidates_carry_sanitized_subject_page_url() {
        let mut valid = stream_release("sub:test:a", "line-a");
        valid.stream.as_mut().expect("stream").subject_url =
            "https://source.example/subject/42".to_owned();
        let sources = from_releases(&[valid], 10);
        assert_eq!(sources[0].subject_url, "https://source.example/subject/42");

        let mut invalid = stream_release("sub:test:b", "line-b");
        invalid.stream.as_mut().expect("stream").subject_url = "javascript:alert(1)".to_owned();
        let sources = from_releases(&[invalid], 10);
        assert_eq!(sources[0].subject_url, "");

        let sources = from_releases(
            &[release(
                "0123456789abcdef0123456789abcdef01234567",
                "INTERNAL",
                "",
            )],
            10,
        );
        assert_eq!(sources[0].subject_url, "");
    }

    #[test]
    fn stream_releases_become_non_pikpak_candidates_with_stable_keys() {
        let mut release = mocchi_source::stream_release(
            "测试插件",
            "Show",
            Some(2),
            "线路 A",
            mocchi_source::StreamRelease {
                source_ref: "kz:abc".to_owned(),
                factory_id: "kazumi".to_owned(),
                channel: "线路 A".to_owned(),
                resolution: "1080P".to_owned(),
                languages: vec!["CHS".to_owned()],
                ..mocchi_source::StreamRelease::default()
            },
        );
        release.source_episode = Some(2);

        let sources = from_releases(&[release.clone()], 10);

        assert_eq!(sources.len(), 1);
        assert!(mocchi_source::is_stream_uri(&sources[0].source));
        assert!(!sources[0].prefer_pikpak);
        assert!(sources[0].label.contains("流媒体"), "{}", sources[0].label);
        assert!(sources[0].key.starts_with("stream:"));
        assert_eq!(sources[0].group_key, "kz:abc");
        assert_eq!(sources[0].group_label, "测试插件");
        assert_eq!(sources[0].channel, "线路 A");
        assert_eq!(sources[0].detail, "1080P · CHS · 流媒体");
        assert_eq!(sources[0].episode, Some(2));

        let duplicate = from_releases(&[release.clone(), release], 10);
        assert_eq!(duplicate.len(), 2);
        assert_ne!(duplicate[0].key, duplicate[1].key);
        assert_eq!(duplicate[0].group_key, duplicate[1].group_key);
    }

    #[test]
    fn planning_keeps_stream_routes_across_sources_up_to_the_stream_limit() {
        let mut releases = Vec::new();
        for group in 0..10 {
            for line in 0..5 {
                releases.push(stream_release(
                    &format!("sub:test:source-{group}"),
                    &format!("line-{line}"),
                ));
            }
        }
        let payload = serde_json::to_string(&releases).expect("json");

        let sources = plan(&payload, 6);

        assert_eq!(sources.len(), STREAM_PLAN_LIMIT);
        let groups = sources
            .iter()
            .map(|source| source.group_key.as_str())
            .collect::<HashSet<_>>();
        assert_eq!(groups.len(), 10);
    }

    #[test]
    fn stream_limit_does_not_change_the_non_stream_limit() {
        let mut releases = vec![
            stream_release("sub:test:a", "line-a"),
            stream_release("sub:test:b", "line-b"),
        ];
        for index in 0..3 {
            let mut magnet = release(&format!("{index:040x}"), "INTERNAL", "");
            magnet.title = format!("Magnet {index}");
            releases.push(magnet);
        }
        let payload = serde_json::to_string(&releases).expect("json");

        let sources = plan(&payload, 2);

        assert_eq!(sources.len(), 4);
        assert_eq!(
            sources
                .iter()
                .filter(|source| source.group_key.is_empty())
                .count(),
            2
        );
    }

    #[test]
    fn preview_candidates_still_share_one_total_limit() {
        let releases = (0..8)
            .map(|index| stream_release("sub:test:a", &format!("line-{index}")))
            .collect::<Vec<_>>();

        let sources = from_releases(&releases, 6);

        assert_eq!(sources.len(), 6);
    }

    #[test]
    fn type_priority_reorders_without_dropping_either_type() {
        let releases = vec![
            stream_release("sub:test:stream", "line-a"),
            release("0123456789abcdef0123456789abcdef01234567", "INTERNAL", ""),
            stream_release("sub:test:stream", "line-b"),
            release("89abcdef0123456789abcdef0123456789abcdef", "INTERNAL", ""),
        ];

        let bt_first = from_releases_with_preferences(
            &releases,
            10,
            10,
            &PlanPreferences {
                priority: PlaybackPriority::BtFirst,
                ..PlanPreferences::default()
            },
        );
        assert_eq!(bt_first.len(), 4);
        assert!(bt_first[..2]
            .iter()
            .all(|source| source.group_key.is_empty()));
        assert!(bt_first[2..]
            .iter()
            .all(|source| !source.group_key.is_empty()));

        let stream_first = from_releases_with_preferences(
            &releases,
            10,
            10,
            &PlanPreferences {
                priority: PlaybackPriority::StreamFirst,
                ..PlanPreferences::default()
            },
        );
        assert_eq!(stream_first.len(), 4);
        assert!(stream_first[..2]
            .iter()
            .all(|source| !source.group_key.is_empty()));
        assert!(stream_first[2..]
            .iter()
            .all(|source| source.group_key.is_empty()));
    }

    #[test]
    fn measured_bitrate_reorders_unranked_stream_groups() {
        let releases = vec![
            stream_release("sub:test:a", "line-a"),
            stream_release("sub:test:b", "line-b"),
        ];
        let preferences = PlanPreferences {
            subject_id: 1001,
            priority: PlaybackPriority::StreamFirst,
            stream_scores: vec![StreamScoreView {
                subject_id: 1001,
                source_ref: "sub:test:b".to_owned(),
                channel: "line-b".to_owned(),
                bitrate_kbps: 12_000.0,
                score: 85.0,
                bitrate_bonus: 18,
                failure_penalty: 0,
                bonus: 18,
                plays: 1,
                failures: 0,
                consecutive_failures: 0,
                resolution: "1080p".to_owned(),
                updated_at: 1,
            }],
            ..PlanPreferences::default()
        };

        let sources = from_releases_with_preferences(&releases, 10, 10, &preferences);
        assert_eq!(sources[0].group_key, "sub:test:b");
        assert_eq!(sources[1].group_key, "sub:test:a");
    }

    #[test]
    fn recent_failure_demotes_an_unranked_stream_group() {
        let releases = vec![
            stream_release("sub:test:a", "line-a"),
            stream_release("sub:test:b", "line-b"),
        ];
        let preferences = PlanPreferences {
            subject_id: 1001,
            priority: PlaybackPriority::StreamFirst,
            stream_scores: vec![StreamScoreView {
                subject_id: 1001,
                source_ref: "sub:test:a".to_owned(),
                channel: "line-a".to_owned(),
                bitrate_kbps: 4_000.0,
                score: 55.0,
                bitrate_bonus: 3,
                failure_penalty: -15,
                bonus: -12,
                plays: 1,
                failures: 1,
                consecutive_failures: 1,
                resolution: "1080p".to_owned(),
                updated_at: 1,
            }],
            ..PlanPreferences::default()
        };

        let sources = from_releases_with_preferences(&releases, 10, 10, &preferences);
        assert_eq!(sources[0].group_key, "sub:test:b");
        assert_eq!(sources[1].group_key, "sub:test:a");
    }

    #[test]
    fn stream_score_from_another_subject_does_not_affect_order() {
        let releases = vec![
            stream_release("sub:test:a", "line-a"),
            stream_release("sub:test:b", "line-b"),
        ];
        let preferences = PlanPreferences {
            subject_id: 2002,
            priority: PlaybackPriority::StreamFirst,
            stream_scores: vec![StreamScoreView {
                subject_id: 1001,
                source_ref: "sub:test:b".to_owned(),
                channel: "line-b".to_owned(),
                bitrate_kbps: 32_000.0,
                score: 100.0,
                bitrate_bonus: 25,
                failure_penalty: 0,
                bonus: 25,
                plays: 3,
                failures: 0,
                consecutive_failures: 0,
                resolution: "1080p".to_owned(),
                updated_at: 1,
            }],
            ..PlanPreferences::default()
        };

        let sources = from_releases_with_preferences(&releases, 10, 10, &preferences);
        assert_eq!(sources[0].group_key, "sub:test:a");
        assert_eq!(sources[1].group_key, "sub:test:b");
    }

    #[test]
    fn preferred_stream_source_outranks_a_higher_ranked_alternative() {
        let mut preferred = stream_release("sub:test:a", "line-a");
        preferred.score = 0;
        let mut alternative = stream_release("sub:test:b", "line-b");
        alternative.score = 100;
        let preferences = PlanPreferences {
            subject_id: 1001,
            priority: PlaybackPriority::StreamFirst,
            preferred_stream_source: Some("sub:test:a".to_owned()),
            preferred_stream_channel: Some("line-a".to_owned()),
            ..PlanPreferences::default()
        };

        let sources =
            from_releases_with_preferences(&[preferred, alternative], 10, 10, &preferences);

        assert_eq!(sources[0].group_key, "sub:test:a");
        assert!(sources[0].preferred);
        assert_eq!(sources[1].group_key, "sub:test:b");
    }

    #[test]
    fn twice_failed_route_is_demoted_to_the_end_even_when_preferred() {
        let mut preferred = stream_release("sub:test:a", "line-a");
        preferred.score = 100;
        let alternative = stream_release("sub:test:b", "line-b");
        let preferences = PlanPreferences {
            subject_id: 1001,
            priority: PlaybackPriority::StreamFirst,
            preferred_stream_source: Some("sub:test:a".to_owned()),
            preferred_stream_channel: Some("line-a".to_owned()),
            stream_scores: vec![StreamScoreView {
                subject_id: 1001,
                source_ref: "sub:test:a".to_owned(),
                channel: "line-a".to_owned(),
                bitrate_kbps: 8_000.0,
                score: 75.0,
                bitrate_bonus: 10,
                failure_penalty: -30,
                bonus: -20,
                plays: 2,
                failures: 2,
                consecutive_failures: 2,
                resolution: "1080p".to_owned(),
                updated_at: 2,
            }],
            ..PlanPreferences::default()
        };

        let sources =
            from_releases_with_preferences(&[preferred, alternative], 10, 10, &preferences);

        assert_eq!(sources[0].group_key, "sub:test:b");
        assert!(!sources[0].demoted);
        assert_eq!(sources[1].group_key, "sub:test:a");
        assert!(sources[1].preferred);
        assert!(sources[1].demoted);
    }
}
