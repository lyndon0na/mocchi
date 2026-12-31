use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::bangumi::cache::Cache;

const CACHE_KEY: &str = "bangumi-data-schedule-v2";
const FAILURE_KEY: &str = "bangumi-data-schedule-fail";
const CATALOG_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const FAILURE_BACKOFF: u64 = 6 * 60 * 60;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(25);
const USER_AGENT: &str = "Mocchi/0.3 (https://github.com/lyndon0na/mocchi)";
const DEFAULT_URLS: [&str; 2] = [
    "https://unpkg.com/bangumi-data@0.3/dist/data.json",
    "https://cdn.jsdelivr.net/npm/bangumi-data@0.3/dist/data.json",
];

pub type BangumiScheduleMap = HashMap<i32, BangumiSchedule>;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BangumiSchedule {
    pub begin: Option<i64>,
    pub end: Option<i64>,
    pub start: i64,
    pub period_secs: i64,
    #[serde(default)]
    pub anilist_id: Option<i64>,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub title_zh: String,
}

pub trait ScheduleSource: Send + Sync {
    fn fetch(&self) -> Result<BangumiScheduleMap, String>;
}

struct HttpScheduleSource {
    agent: ureq::Agent,
}

impl HttpScheduleSource {
    fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(REQUEST_TIMEOUT))
            .build()
            .into();
        Self { agent }
    }
}

impl ScheduleSource for HttpScheduleSource {
    fn fetch(&self) -> Result<BangumiScheduleMap, String> {
        let mut last_error = "bangumi-data 没有可用数据源".to_owned();
        for url in DEFAULT_URLS {
            let mut response = match self.agent.get(url).header("User-Agent", USER_AGENT).call() {
                Ok(response) => response,
                Err(error) => {
                    last_error = format!("bangumi-data 网络失败：{error}");
                    continue;
                }
            };
            if !(200..300).contains(&response.status().as_u16()) {
                last_error = format!("bangumi-data 返回 HTTP {}", response.status().as_u16());
                continue;
            }
            let body = match response
                .body_mut()
                .with_config()
                .limit(20 * 1024 * 1024)
                .read_to_string()
            {
                Ok(body) => body,
                Err(error) => {
                    last_error = format!("bangumi-data 响应读取失败：{error}");
                    continue;
                }
            };
            match parse_data(&body) {
                Ok(entries) if !entries.is_empty() => return Ok(entries),
                Ok(_) => last_error = "bangumi-data 没有放送时刻".to_owned(),
                Err(error) => last_error = format!("bangumi-data 解析失败：{error}"),
            }
        }
        Err(last_error)
    }
}

pub struct ScheduleCatalog {
    cache: Cache,
    source: Option<Arc<dyn ScheduleSource>>,
}

impl ScheduleCatalog {
    pub fn new(cache: Cache) -> Self {
        Self {
            cache,
            source: Some(Arc::new(HttpScheduleSource::new())),
        }
    }

    #[cfg(test)]
    pub fn disabled(cache: Cache) -> Self {
        Self {
            cache,
            source: None,
        }
    }

    #[cfg(test)]
    pub fn with_source(cache: Cache, source: Arc<dyn ScheduleSource>) -> Self {
        Self {
            cache,
            source: Some(source),
        }
    }

    pub fn entries(&self, allow_network: bool) -> BangumiScheduleMap {
        if self.source.is_none() {
            return HashMap::new();
        }
        let cached = self
            .cache
            .load::<BangumiScheduleMap>(CACHE_KEY, CATALOG_TTL);
        match cached {
            Some(cached) if cached.fresh || !allow_network => cached.data,
            Some(cached) => self.refresh().unwrap_or(cached.data),
            None if allow_network => self.refresh().unwrap_or_default(),
            None => HashMap::new(),
        }
    }

    fn refresh(&self) -> Option<BangumiScheduleMap> {
        let source = self.source.as_ref()?;
        let now = now_secs();
        if self
            .cache
            .load::<u64>(FAILURE_KEY, Duration::ZERO)
            .is_some_and(|cached| cached.data.saturating_add(FAILURE_BACKOFF) > now)
        {
            return None;
        }
        match source.fetch() {
            Ok(entries) if !entries.is_empty() => {
                let _ = self.cache.store(CACHE_KEY, &entries);
                let _ = self.cache.remove(FAILURE_KEY);
                Some(entries)
            }
            _ => {
                let _ = self.cache.store(FAILURE_KEY, &now);
                None
            }
        }
    }
}

#[derive(Default, Deserialize)]
struct RawData {
    #[serde(default)]
    items: Vec<RawItem>,
}

#[derive(Default, Deserialize)]
struct RawItem {
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    title: String,
    #[serde(default, rename = "titleTranslate")]
    title_translate: RawTitleTranslate,
    #[serde(default)]
    begin: Option<String>,
    #[serde(default)]
    end: Option<String>,
    #[serde(default)]
    broadcast: Option<String>,
    #[serde(default)]
    sites: Vec<RawSite>,
}

#[derive(Default, Deserialize)]
struct RawTitleTranslate {
    #[serde(default, rename = "zh-Hans")]
    zh_hans: Vec<String>,
}

#[derive(Default, Deserialize)]
struct RawSite {
    site: String,
    #[serde(default)]
    id: Option<Value>,
}

fn value_i32(value: &Value) -> Option<i32> {
    match value {
        Value::Number(number) => number.as_i64().and_then(|id| i32::try_from(id).ok()),
        Value::String(text) => text.trim().parse::<i32>().ok(),
        _ => None,
    }
}

fn value_i64(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn parse_data(body: &str) -> Result<BangumiScheduleMap, serde_json::Error> {
    let data: RawData = serde_json::from_str(body)?;
    let mut entries = HashMap::new();
    for item in data.items {
        let Some(bgm_id) = item
            .sites
            .iter()
            .find(|site| site.site == "bangumi")
            .and_then(|site| site.id.as_ref())
            .and_then(value_i32)
        else {
            continue;
        };
        let anilist_id = item
            .sites
            .iter()
            .find(|site| site.site == "aniList")
            .and_then(|site| site.id.as_ref())
            .and_then(value_i64);
        let schedule = item.broadcast.as_deref().and_then(parse_broadcast);
        if schedule.is_none() && anilist_id.is_none() {
            continue;
        }
        let (start, period_secs) = schedule.unwrap_or_default();
        let title = item.title.trim().to_owned();
        let title_zh = item
            .title_translate
            .zh_hans
            .into_iter()
            .map(|value| value.trim().to_owned())
            .find(|value| !value.is_empty())
            .unwrap_or_default();
        entries.insert(
            bgm_id,
            BangumiSchedule {
                begin: item.begin.as_deref().and_then(parse_utc),
                end: item.end.as_deref().and_then(parse_utc),
                start,
                period_secs,
                anilist_id,
                kind: item.kind.trim().to_ascii_lowercase(),
                title,
                title_zh,
            },
        );
    }
    Ok(entries)
}

fn parse_broadcast(value: &str) -> Option<(i64, i64)> {
    let mut parts = value.split('/');
    if parts.next()? != "R" {
        return None;
    }
    let start = parse_utc(parts.next()?)?;
    let period = parts.next()?.strip_prefix('P')?.strip_suffix('D')?;
    let days = period.parse::<i64>().ok()?;
    if !(0..=366).contains(&days) || parts.next().is_some() {
        return None;
    }
    Some((start, days * 24 * 60 * 60))
}

fn parse_utc(value: &str) -> Option<i64> {
    if !value.is_ascii() || value.len() < 20 {
        return None;
    }
    if value.as_bytes().get(4) != Some(&b'-')
        || value.as_bytes().get(7) != Some(&b'-')
        || value.as_bytes().get(10) != Some(&b'T')
        || value.as_bytes().get(13) != Some(&b':')
        || value.as_bytes().get(16) != Some(&b':')
    {
        return None;
    }
    let suffix = value.get(19..)?;
    let suffix_ok = suffix == "Z"
        || (suffix.starts_with('.')
            && suffix.ends_with('Z')
            && suffix[1..suffix.len() - 1]
                .bytes()
                .all(|byte| byte.is_ascii_digit()));
    if !suffix_ok {
        return None;
    }
    let year = value.get(0..4)?.parse::<i32>().ok()?;
    let month = value.get(5..7)?.parse::<i32>().ok()?;
    let day = value.get(8..10)?.parse::<i32>().ok()?;
    let hour = value.get(11..13)?.parse::<i32>().ok()?;
    let minute = value.get(14..16)?.parse::<i32>().ok()?;
    let second = value.get(17..19)?.parse::<i32>().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=59).contains(&second)
    {
        return None;
    }
    let mut local = unsafe { std::mem::zeroed::<libc::tm>() };
    local.tm_year = year - 1900;
    local.tm_mon = month - 1;
    local.tm_mday = day;
    local.tm_hour = hour;
    local.tm_min = minute;
    local.tm_sec = second;
    local.tm_isdst = 0;
    let timestamp = unsafe { libc::timegm(&mut local) };
    (timestamp != -1).then_some(timestamp as i64)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    struct StaticSource {
        hits: AtomicUsize,
        entries: BangumiScheduleMap,
    }

    impl ScheduleSource for StaticSource {
        fn fetch(&self) -> Result<BangumiScheduleMap, String> {
            self.hits.fetch_add(1, Ordering::SeqCst);
            Ok(self.entries.clone())
        }
    }

    #[test]
    fn parses_broadcast_recurrence_and_bgm_id() {
        let body = r#"{
            "items": [{
                "type": "tv",
                "title": "テスト",
                "titleTranslate": {"zh-Hans": ["测试动画"]},
                "begin": "2026-10-07T13:30:00.000Z",
                "end": "2026-12-30T13:30:00.000Z",
                "broadcast": "R/2026-10-07T13:30:00.000Z/P7D",
                "sites": [
                    {"site": "bangumi", "id": "393010"},
                    {"site": "aniList", "id": "152677"}
                ]
            }, {
                "broadcast": null,
                "title": "Only AniList",
                "sites": [
                    {"site": "bangumi", "id": 7},
                    {"site": "aniList", "id": 77}
                ]
            }, {
                "broadcast": "R/2025-04-29T16:00:00.000Z/P1M",
                "sites": [{"site": "bangumi", "id": 8}]
            }]
        }"#;
        let entries = parse_data(body).expect("parse");
        let schedule = entries.get(&393010).expect("schedule");
        assert_eq!(schedule.start, 1_791_379_800);
        assert_eq!(schedule.period_secs, 7 * 24 * 60 * 60);
        assert_eq!(schedule.end, Some(1_798_637_400));
        assert_eq!(schedule.anilist_id, Some(152677));
        assert_eq!(schedule.kind, "tv");
        assert_eq!(schedule.title_zh, "测试动画");
        let mapped_without_broadcast = entries.get(&7).expect("mapping only entry");
        assert_eq!(mapped_without_broadcast.anilist_id, Some(77));
        assert_eq!(mapped_without_broadcast.start, 0);
        assert!(!entries.contains_key(&8));
    }

    #[test]
    fn caches_catalog_and_reuses_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = Arc::new(StaticSource {
            hits: AtomicUsize::new(0),
            entries: HashMap::from([(
                42,
                BangumiSchedule {
                    begin: Some(1_790_000_000),
                    end: None,
                    start: 1_790_000_000,
                    period_secs: 7 * 24 * 60 * 60,
                    ..BangumiSchedule::default()
                },
            )]),
        });
        let catalog = ScheduleCatalog::with_source(
            Cache::at(dir.path()),
            Arc::clone(&source) as Arc<dyn ScheduleSource>,
        );
        let first = catalog.entries(true);
        let second = catalog.entries(true);
        assert!(first.contains_key(&42));
        assert_eq!(first, second);
        assert_eq!(source.hits.load(Ordering::SeqCst), 1);
    }
}
