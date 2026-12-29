//! AniList 分集缩略图。
//!
//! `Media.streamingEpisodes` 只给标题、缩略图和站点，没有集号字段；这里
//! 从标题里解析 `Episode 1 - ...` / `第1集` 这类编号。AniList 偶尔把整部
//! 系列（含前几季）挂在某一季下，集号会超过本季总集数，这种列表整份丢弃，
//! 避免把前一季的截图配到本季。结果按 AniList media id 缓存；网络失败时
//! 退避，过期缓存继续可用。

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::bangumi::airtime::{AniListClient, StreamingListing};
use crate::bangumi::cache::Cache;
use crate::store::now_secs;

const THUMB_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const FAILURE_BACKOFF: u64 = 6 * 60 * 60;

pub trait ThumbnailSource: Send + Sync {
    fn streaming_listing(&self, media_id: i64) -> Result<StreamingListing, String>;
}

impl ThumbnailSource for AniListClient {
    fn streaming_listing(&self, media_id: i64) -> Result<StreamingListing, String> {
        AniListClient::streaming_listing(self, media_id)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ThumbnailMap {
    pub media_id: i64,
    pub by_episode: BTreeMap<i32, String>,
    #[serde(default)]
    pub fetched_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FailureState {
    attempts: u32,
    retry_at: u64,
}

pub struct ThumbnailResolver {
    cache: Cache,
    source: Arc<dyn ThumbnailSource>,
    enabled: bool,
    ttl: Duration,
}

impl ThumbnailResolver {
    pub fn new() -> Self {
        Self {
            cache: Cache::new(),
            source: Arc::new(AniListClient::new()),
            enabled: true,
            ttl: THUMB_TTL,
        }
    }

    #[cfg(test)]
    pub fn disabled() -> Self {
        Self {
            cache: Cache::new(),
            source: Arc::new(DisabledSource),
            enabled: false,
            ttl: THUMB_TTL,
        }
    }

    #[cfg(test)]
    fn with_source(cache: Cache, source: Arc<dyn ThumbnailSource>) -> Self {
        Self {
            cache,
            source,
            enabled: true,
            ttl: THUMB_TTL,
        }
    }

    /// 读取某条 AniList 条目的缩略图；失败时返回 None 或过期缓存。
    pub fn resolve(&self, media_id: i64) -> Option<ThumbnailMap> {
        if !self.enabled || media_id <= 0 {
            return None;
        }
        let now = now_secs();
        let key = cache_key(media_id);
        let fail_key = failure_key(media_id);
        let cached = self.cache.load::<ThumbnailMap>(&key, self.ttl);
        if let Some(cached) = cached {
            if cached.fresh {
                return Some(cached.data);
            }
            let stale = cached.data;
            if self.backing_off(&fail_key, now) {
                return Some(stale);
            }
            match self.source.streaming_listing(media_id) {
                Ok(listing) => {
                    let map = build_map(media_id, listing, now);
                    let _ = self.cache.store(&key, &map);
                    let _ = self.cache.remove(&fail_key);
                    return Some(map);
                }
                Err(_) => {
                    self.record_failure(&fail_key, now);
                    return Some(stale);
                }
            }
        }

        if self.backing_off(&fail_key, now) {
            return None;
        }
        match self.source.streaming_listing(media_id) {
            Ok(listing) => {
                let map = build_map(media_id, listing, now);
                let _ = self.cache.store(&key, &map);
                let _ = self.cache.remove(&fail_key);
                Some(map)
            }
            Err(_) => {
                self.record_failure(&fail_key, now);
                None
            }
        }
    }

    fn backing_off(&self, key: &str, now: u64) -> bool {
        self.cache
            .load::<FailureState>(key, Duration::ZERO)
            .is_some_and(|cached| cached.data.retry_at > now)
    }

    fn record_failure(&self, key: &str, now: u64) {
        let attempts = self
            .cache
            .load::<FailureState>(key, Duration::ZERO)
            .map_or(0, |cached| cached.data.attempts)
            .saturating_add(1);
        let _ = self.cache.store(
            key,
            &FailureState {
                attempts,
                retry_at: now.saturating_add(FAILURE_BACKOFF),
            },
        );
    }
}

impl Default for ThumbnailResolver {
    fn default() -> Self {
        Self::new()
    }
}

fn build_map(media_id: i64, listing: StreamingListing, fetched_at: u64) -> ThumbnailMap {
    let limit = listing.episodes.unwrap_or_default();
    let mut parsed = Vec::new();
    for episode in &listing.items {
        let thumbnail = episode.thumbnail.trim();
        if thumbnail.is_empty() {
            continue;
        }
        let Some(number) = parse_episode_number(&episode.title) else {
            continue;
        };
        if number <= 0 {
            continue;
        }
        // 集号超出本季总集数说明列表混入了其它季，整份不可信。
        if limit > 0 && number > limit {
            parsed.clear();
            break;
        }
        parsed.push((number, thumbnail.to_owned()));
    }

    let mut by_episode = BTreeMap::new();
    for (number, thumbnail) in parsed {
        // 同一集可能来自多个站点，保留先出现的那个。
        by_episode.entry(number).or_insert(thumbnail);
    }
    ThumbnailMap {
        media_id,
        by_episode,
        fetched_at,
    }
}

/// 从 `Episode 1 - ...`、`EP1`、`第3集`、`#4` 之类标题里取集号。
/// 解析不到就跳过，不用列表顺序兜底（AniList 的列表顺序并不总是升序）。
fn parse_episode_number(title: &str) -> Option<i32> {
    let text = title.trim();
    let lower = text.to_ascii_lowercase();
    let rest = if let Some(rest) = lower.strip_prefix("episode") {
        rest
    } else if let Some(rest) = lower.strip_prefix("ep.") {
        rest
    } else if let Some(rest) = lower.strip_prefix("ep") {
        rest
    } else if let Some(rest) = text.strip_prefix('第') {
        rest
    } else {
        lower.as_str()
    };
    let rest = rest.trim_start_matches(|ch: char| {
        ch.is_whitespace() || matches!(ch, ':' | '-' | '#' | '第' | '话' | '話' | '集')
    });
    let digits = rest
        .chars()
        .take_while(|ch| ch.is_ascii_digit())
        .collect::<String>();
    if digits.is_empty() {
        return None;
    }
    digits.parse::<i32>().ok()
}

fn cache_key(media_id: i64) -> String {
    format!("anilist-thumbs-v1-{media_id}")
}

fn failure_key(media_id: i64) -> String {
    format!("anilist-thumbs-fail-v1-{media_id}")
}

#[cfg(test)]
struct DisabledSource;

#[cfg(test)]
impl ThumbnailSource for DisabledSource {
    fn streaming_listing(&self, _media_id: i64) -> Result<StreamingListing, String> {
        Err("AniList 缩略图未启用".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    use super::*;
    use crate::bangumi::airtime::StreamingEpisode;

    fn episode(title: &str, thumbnail: &str) -> StreamingEpisode {
        StreamingEpisode {
            title: title.to_owned(),
            thumbnail: thumbnail.to_owned(),
        }
    }

    fn listing(episodes: Option<i32>, items: Vec<StreamingEpisode>) -> StreamingListing {
        StreamingListing { episodes, items }
    }

    #[test]
    fn parses_common_episode_title_forms() {
        assert_eq!(parse_episode_number("Episode 1 - Rebirth"), Some(1));
        assert_eq!(
            parse_episode_number("Episode 25 - On to the Next Target"),
            Some(25)
        );
        assert_eq!(parse_episode_number("EP12"), Some(12));
        assert_eq!(parse_episode_number("#4"), Some(4));
        assert_eq!(parse_episode_number("第3集 某个标题"), Some(3));
        assert_eq!(parse_episode_number("第 7 话"), Some(7));
        assert_eq!(parse_episode_number("Prologue"), None);
        assert_eq!(parse_episode_number("Episode -"), None);
    }

    #[test]
    fn build_map_keeps_first_site_and_skips_unparsed_entries() {
        let map = build_map(
            1,
            listing(
                Some(2),
                vec![
                    episode("Episode 1 - A", "https://a/1.jpg"),
                    episode("Episode 1 - A", "https://b/1.jpg"),
                    episode("Episode 2 - B", "https://a/2.jpg"),
                    episode("Special", "https://a/sp.jpg"),
                    episode("Episode 3 - C", ""),
                ],
            ),
            0,
        );
        assert_eq!(
            map.by_episode.get(&1).map(String::as_str),
            Some("https://a/1.jpg")
        );
        assert_eq!(
            map.by_episode.get(&2).map(String::as_str),
            Some("https://a/2.jpg")
        );
        assert!(!map.by_episode.contains_key(&3));
        assert_eq!(map.by_episode.len(), 2);
    }

    #[test]
    fn rejects_lists_that_mix_in_other_seasons() {
        // 本季 11 集，但列表里出现了第 26 集：整份丢弃。
        let map = build_map(
            1,
            listing(
                Some(11),
                vec![
                    episode("Episode 1 - A", "https://a/1.jpg"),
                    episode("Episode 26 - Z", "https://a/26.jpg"),
                ],
            ),
            0,
        );
        assert!(map.by_episode.is_empty());
    }

    struct MockSource {
        calls: AtomicUsize,
        listing: Mutex<Result<StreamingListing, String>>,
    }

    impl MockSource {
        fn new(items: Vec<StreamingEpisode>) -> Self {
            Self {
                calls: AtomicUsize::new(0),
                listing: Mutex::new(Ok(listing(Some(2), items))),
            }
        }
    }

    impl ThumbnailSource for MockSource {
        fn streaming_listing(&self, _media_id: i64) -> Result<StreamingListing, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.listing.lock().unwrap().clone()
        }
    }

    #[test]
    fn caches_listing_and_reuses_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = Cache::at(dir.path());
        let source = Arc::new(MockSource::new(vec![episode(
            "Episode 1 - A",
            "https://a/1.jpg",
        )]));
        let resolver = ThumbnailResolver::with_source(cache, source.clone());

        let first = resolver.resolve(1).expect("first");
        assert_eq!(first.by_episode.len(), 1);
        let second = resolver.resolve(1).expect("cached");
        assert_eq!(second.by_episode.len(), 1);
        assert_eq!(source.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn failed_refresh_keeps_stale_cache() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = Cache::at(dir.path());
        let stale = ThumbnailMap {
            media_id: 1,
            by_episode: BTreeMap::from([(1, "https://old/1.jpg".to_owned())]),
            fetched_at: 0,
        };
        cache.store(&cache_key(1), &stale).expect("store");
        let source = Arc::new(MockSource {
            calls: AtomicUsize::new(0),
            listing: Mutex::new(Err("offline".to_owned())),
        });
        let mut resolver = ThumbnailResolver::with_source(cache, source);
        resolver.ttl = Duration::ZERO;

        let map = resolver.resolve(1).expect("stale");
        assert_eq!(
            map.by_episode.get(&1).map(String::as_str),
            Some("https://old/1.jpg")
        );
    }

    #[test]
    fn disabled_resolver_returns_none() {
        assert!(ThumbnailResolver::disabled().resolve(1).is_none());
    }
}
