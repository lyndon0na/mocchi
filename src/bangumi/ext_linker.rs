//! BangumiExtLinker 映射。
//!
//! `anime_map.json` 同时带 `bgm_id` 和 `anilist_id`，这里直接建立
//! `bgm_id -> anilist_id` 的映射，优先于 AniList 标题搜索。整表缓存到
//! `MOCHI_CACHE_DIR`，默认 24 小时刷新一次；失败时保留旧表并退避 6 小时。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::bangumi::cache::Cache;

const DEFAULT_LINK_MAP_URL: &str = "https://rhilip.github.io/BangumiExtLinker/data/anime_map.json";
const MAP_CACHE_KEY: &str = "anilist-link-map";
const MAP_FAILURE_KEY: &str = "anilist-link-map-fail";
const MAP_TTL: Duration = Duration::from_secs(24 * 60 * 60);
const FAILURE_BACKOFF: u64 = 6 * 60 * 60;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Default)]
pub struct LinkMap {
    entries: HashMap<i32, i64>,
    reverse: HashMap<i64, Option<i32>>,
}

impl LinkMap {
    pub fn get(&self, bgm_id: i32) -> Option<i64> {
        self.entries.get(&bgm_id).copied()
    }

    /// 只返回唯一的反向映射；同一 AniList ID 对应多个 Bangumi 条目时
    /// 无法判断是哪一季，返回 None 交给调用方决定如何展示。
    pub fn unique_bgm_id(&self, anilist_id: i64) -> Option<i32> {
        self.reverse.get(&anilist_id).copied().flatten()
    }

    fn from_pairs<I>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (i32, i64)>,
    {
        let entries: HashMap<i32, i64> = pairs.into_iter().collect();
        let mut reverse = HashMap::<i64, Option<i32>>::new();
        for (&bgm_id, &anilist_id) in &entries {
            reverse
                .entry(anilist_id)
                .and_modify(|value| *value = None)
                .or_insert(Some(bgm_id));
        }
        Self { entries, reverse }
    }
}

#[derive(Debug, Clone, Default)]
pub struct LinkEntry {
    pub bgm_id: Option<i64>,
    pub anilist_id: Option<i64>,
}

impl<'de> Deserialize<'de> for LinkEntry {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct Raw {
            #[serde(default)]
            bgm_id: Option<Value>,
            #[serde(default)]
            anilist_id: Option<Value>,
        }

        let raw = Raw::deserialize(deserializer)?;
        Ok(Self {
            bgm_id: parse_id(raw.bgm_id),
            anilist_id: parse_id(raw.anilist_id),
        })
    }
}

fn parse_id(value: Option<Value>) -> Option<i64> {
    match value? {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

pub trait LinkSource: Send + Sync {
    fn fetch(&self) -> Result<Vec<LinkEntry>, String>;
}

struct HttpLinkSource {
    agent: ureq::Agent,
    url: String,
    user_agent: String,
}

impl HttpLinkSource {
    fn new() -> Self {
        let url = std::env::var("MOCHI_BANGUMI_EXTLINKER_URL")
            .unwrap_or_else(|_| DEFAULT_LINK_MAP_URL.to_owned());
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(REQUEST_TIMEOUT))
            .timeout_connect(Some(Duration::from_secs(5)))
            .http_status_as_error(false)
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
            url,
            user_agent: format!(
                "lyndon0na/mocchi/{} (https://github.com/lyndon0na/mocchi)",
                env!("CARGO_PKG_VERSION")
            ),
        }
    }
}

impl LinkSource for HttpLinkSource {
    fn fetch(&self) -> Result<Vec<LinkEntry>, String> {
        let mut response = self
            .agent
            .get(&self.url)
            .header("User-Agent", &self.user_agent)
            .header("Accept", "application/json")
            .call()
            .map_err(|error| format!("BangumiExtLinker 网络失败：{error}"))?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|error| format!("BangumiExtLinker 响应读取失败：{error}"))?;
        if !(200..300).contains(&status) {
            return Err(format!("BangumiExtLinker 返回 HTTP {status}"));
        }
        serde_json::from_str(&body)
            .map_err(|error| format!("BangumiExtLinker 响应解析失败：{error}"))
    }
}

#[cfg(test)]
struct DisabledLinkSource;

#[cfg(test)]
impl LinkSource for DisabledLinkSource {
    fn fetch(&self) -> Result<Vec<LinkEntry>, String> {
        Err("BangumiExtLinker 未启用".to_owned())
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredMap {
    entries: Vec<(i32, i64)>,
}

#[derive(Debug, Serialize, Deserialize)]
struct LinkFailure {
    retry_at: u64,
}

struct CachedMap {
    map: Arc<LinkMap>,
    checked_at: u64,
}

pub struct BangumiExtLinker {
    cache: Cache,
    source: Arc<dyn LinkSource>,
    cached: Mutex<Option<CachedMap>>,
    enabled: bool,
}

impl BangumiExtLinker {
    pub fn new() -> Self {
        Self {
            cache: Cache::new(),
            source: Arc::new(HttpLinkSource::new()),
            cached: Mutex::new(None),
            enabled: true,
        }
    }

    #[cfg(test)]
    pub fn disabled() -> Self {
        Self {
            cache: Cache::new(),
            source: Arc::new(DisabledLinkSource),
            cached: Mutex::new(None),
            enabled: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_source(cache: Cache, source: Arc<dyn LinkSource>) -> Self {
        Self {
            cache,
            source,
            cached: Mutex::new(None),
            enabled: true,
        }
    }

    /// 取一份当前映射快照。成功加载后会在内存里复用 24 小时；失败时保留
    /// 旧表并在 6 小时内不再请求，避免每次首页刷新都下载整份 JSON。
    pub fn snapshot(&self) -> Arc<LinkMap> {
        if !self.enabled {
            return Arc::new(LinkMap::default());
        }
        let now = now_secs();
        if let Some(cached) = self
            .cached
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
        {
            if now.saturating_sub(cached.checked_at) < MAP_TTL.as_secs() {
                return Arc::clone(&cached.map);
            }
        }

        let disk = self.cache.load::<StoredMap>(MAP_CACHE_KEY, MAP_TTL);
        if let Some(cached) = &disk {
            if cached.fresh {
                let map = Arc::new(LinkMap::from_pairs(cached.data.entries.iter().copied()));
                self.remember(Arc::clone(&map), now.saturating_sub(cached.age_secs));
                return map;
            }
        }
        let stale =
            disk.map(|cached| Arc::new(LinkMap::from_pairs(cached.data.entries.iter().copied())));

        if self.backing_off(now) {
            return stale.unwrap_or_default();
        }
        match self.source.fetch() {
            Ok(entries) => {
                let pairs = entries
                    .into_iter()
                    .filter_map(|entry| {
                        let bgm_id = i32::try_from(entry.bgm_id?).ok()?;
                        let anilist_id = entry.anilist_id?;
                        (bgm_id > 0 && anilist_id > 0).then_some((bgm_id, anilist_id))
                    })
                    .collect::<HashMap<_, _>>();
                if pairs.is_empty() {
                    self.record_failure(now);
                    return stale.unwrap_or_default();
                }
                let stored = StoredMap {
                    entries: pairs.iter().map(|(key, value)| (*key, *value)).collect(),
                };
                let _ = self.cache.store(MAP_CACHE_KEY, &stored);
                let _ = self.cache.remove(MAP_FAILURE_KEY);
                let map = Arc::new(LinkMap::from_pairs(pairs));
                self.remember(Arc::clone(&map), now);
                map
            }
            Err(_) => {
                self.record_failure(now);
                stale.unwrap_or_default()
            }
        }
    }

    /// 只读已有的内存 / 磁盘映射，不发起网络请求。供新番更新表这类
    /// 非关键路径做标题消歧，避免为了补一个筛选条件额外下载整份映射。
    pub fn cached_snapshot(&self) -> Option<Arc<LinkMap>> {
        if !self.enabled {
            return None;
        }
        if let Some(cached) = self
            .cached
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
        {
            return Some(Arc::clone(&cached.map));
        }
        let disk = self
            .cache
            .load::<StoredMap>(MAP_CACHE_KEY, Duration::ZERO)?;
        let age_secs = disk.age_secs;
        let map = Arc::new(LinkMap::from_pairs(disk.data.entries.into_iter()));
        self.remember(Arc::clone(&map), now_secs().saturating_sub(age_secs));
        Some(map)
    }

    fn remember(&self, map: Arc<LinkMap>, now: u64) {
        *self
            .cached
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(CachedMap {
            map,
            checked_at: now,
        });
    }

    fn backing_off(&self, now: u64) -> bool {
        self.cache
            .load::<LinkFailure>(MAP_FAILURE_KEY, Duration::ZERO)
            .is_some_and(|cached| cached.data.retry_at > now)
    }

    fn record_failure(&self, now: u64) {
        let _ = self.cache.store(
            MAP_FAILURE_KEY,
            &LinkFailure {
                retry_at: now.saturating_add(FAILURE_BACKOFF),
            },
        );
    }
}

impl Default for BangumiExtLinker {
    fn default() -> Self {
        Self::new()
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_string_and_null_ids() {
        let entries: Vec<LinkEntry> = serde_json::from_str(
            r#"[
                {"bgm_id":"1","anilist_id":"42"},
                {"bgm_id":2,"anilist_id":null},
                {"bgm_id":"bad","anilist_id":"43"}
            ]"#,
        )
        .expect("parse");
        assert_eq!(entries[0].bgm_id, Some(1));
        assert_eq!(entries[0].anilist_id, Some(42));
        assert_eq!(entries[1].anilist_id, None);
        assert_eq!(entries[2].bgm_id, None);
    }

    #[test]
    fn unique_reverse_lookup_rejects_ambiguous_anilist_ids() {
        let map = LinkMap::from_pairs([(1, 42), (2, 43), (3, 43)]);

        assert_eq!(map.get(1), Some(42));
        assert_eq!(map.unique_bgm_id(42), Some(1));
        assert_eq!(map.unique_bgm_id(43), None);
    }
}
