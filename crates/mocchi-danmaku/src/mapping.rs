//! bangumi-data 站点映射：Bangumi 条目 → 巴哈 `video_sn` / Bilibili `season_id`。
//!
//! 数据来自社区增强的 `@wan0ge/bangumi-data`（在官方数据基础上补充 `video_sn` /
//! `season_id`）。首次使用时后台下载并缓存到 `MOCHI_DANMAKU_CACHE_DIR`，有效期 7 天；
//! 未命中或下载失败时调用方回退到标题搜索。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cache;

const DEFAULT_URLS: [&str; 2] = [
    "https://cdn.jsdelivr.net/npm/@wan0ge/bangumi-data@0.3/dist/data.json",
    "https://unpkg.com/@wan0ge/bangumi-data@0.3/dist/data.json",
];
const TTL_SECONDS: u64 = 7 * 24 * 60 * 60;
const MAP_FILE: &str = "bangumi-data-map.json";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const USER_AGENT: &str = "Mocchi/0.3 (https://github.com/lyndon0na/mocchi)";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteMapping {
    pub bahamut_video_sn: Option<u64>,
    pub bilibili_season_id: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MapFile {
    updated_at: u64,
    entries: BTreeMap<i32, SiteMapping>,
}

#[derive(Clone)]
pub struct MappingStore {
    cache_path: PathBuf,
    entries: Arc<RwLock<BTreeMap<i32, SiteMapping>>>,
    stale: Arc<AtomicBool>,
    refreshing: Arc<AtomicBool>,
}

impl MappingStore {
    pub fn new(cache_dir: &Path) -> Self {
        let cache_path = cache_dir.join(MAP_FILE);
        let (entries, stale) = load_file(&cache_path);
        Self {
            cache_path,
            entries: Arc::new(RwLock::new(entries)),
            stale: Arc::new(AtomicBool::new(stale)),
            refreshing: Arc::new(AtomicBool::new(false)),
        }
    }

    /// 查询映射；缓存缺失或过期时在后台刷新，当前调用先用已有数据（可能为空）。
    pub fn lookup(&self, subject_id: i32) -> SiteMapping {
        if self.stale.load(Ordering::Relaxed) {
            self.spawn_refresh();
        }
        self.entries
            .read()
            .ok()
            .and_then(|entries| entries.get(&subject_id).copied())
            .unwrap_or_default()
    }

    fn spawn_refresh(&self) {
        if self.refreshing.swap(true, Ordering::SeqCst) {
            return;
        }
        let cache_path = self.cache_path.clone();
        let entries = Arc::clone(&self.entries);
        let stale = Arc::clone(&self.stale);
        let refreshing = Arc::clone(&self.refreshing);
        let spawned = std::thread::Builder::new()
            .name("mocchi-bangumi-map".to_owned())
            .spawn(move || {
                if let Some(fresh) = fetch_map() {
                    if let Ok(mut guard) = entries.write() {
                        *guard = fresh.clone();
                    }
                    write_file(&cache_path, &fresh);
                    stale.store(false, Ordering::Relaxed);
                }
                refreshing.store(false, Ordering::SeqCst);
            });
        if spawned.is_err() {
            self.refreshing.store(false, Ordering::SeqCst);
        }
    }
}

fn load_file(path: &Path) -> (BTreeMap<i32, SiteMapping>, bool) {
    let Ok(body) = fs::read_to_string(path) else {
        return (BTreeMap::new(), true);
    };
    let Ok(file) = serde_json::from_str::<MapFile>(&body) else {
        return (BTreeMap::new(), true);
    };
    let stale = cache::now_secs().saturating_sub(file.updated_at) > TTL_SECONDS;
    (file.entries, stale)
}

fn write_file(path: &Path, entries: &BTreeMap<i32, SiteMapping>) {
    let Some(parent) = path.parent() else {
        return;
    };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let file = MapFile {
        updated_at: cache::now_secs(),
        entries: entries.clone(),
    };
    let Ok(body) = serde_json::to_vec(&file) else {
        return;
    };
    let temp = path.with_extension("json.tmp");
    if fs::write(&temp, body).is_ok() {
        let _ = fs::rename(&temp, path);
    }
}

fn fetch_map() -> Option<BTreeMap<i32, SiteMapping>> {
    let override_url = std::env::var("MOCHI_DANMAKU_BANGUMI_DATA_URL")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let urls: Vec<String> = match override_url {
        Some(url) => vec![url],
        None => DEFAULT_URLS.iter().map(|url| (*url).to_owned()).collect(),
    };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(REQUEST_TIMEOUT))
        .build()
        .into();
    for url in urls {
        let Ok(mut response) = agent.get(&url).header("User-Agent", USER_AGENT).call() else {
            continue;
        };
        if !(200..300).contains(&response.status().as_u16()) {
            continue;
        }
        let Ok(body) = response.body_mut().read_to_string() else {
            continue;
        };
        if let Some(entries) = parse_data(&body) {
            if !entries.is_empty() {
                return Some(entries);
            }
        }
    }
    None
}

#[derive(Debug, Default, Deserialize)]
struct RawData {
    #[serde(default)]
    items: Vec<RawItem>,
}

#[derive(Debug, Default, Deserialize)]
struct RawItem {
    #[serde(default)]
    sites: Vec<RawSite>,
}

#[derive(Debug, Default, Deserialize)]
struct RawSite {
    site: String,
    #[serde(default)]
    id: Option<Value>,
    #[serde(default)]
    video_sn: Option<Value>,
    #[serde(default)]
    season_id: Option<Value>,
}

fn value_u64(value: &Value) -> Option<u64> {
    match value {
        Value::Number(number) => number.as_u64(),
        Value::String(text) => text.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn site_u64(value: Option<&Value>) -> Option<u64> {
    value.and_then(value_u64)
}

fn parse_data(body: &str) -> Option<BTreeMap<i32, SiteMapping>> {
    let data: RawData = serde_json::from_str(body).ok()?;
    let mut entries: BTreeMap<i32, SiteMapping> = BTreeMap::new();
    for item in data.items {
        let Some(bgm_id) = item
            .sites
            .iter()
            .find(|site| site.site == "bangumi")
            .and_then(|site| site.id.as_ref())
            .and_then(value_u64)
            .and_then(|id| i32::try_from(id).ok())
        else {
            continue;
        };
        let mut gamer: Option<u64> = None;
        let mut gamer_hk: Option<u64> = None;
        let mut bilibili: Option<u64> = None;
        let mut bilibili_other: Option<u64> = None;
        for site in &item.sites {
            match site.site.as_str() {
                "gamer" => {
                    if gamer.is_none() {
                        gamer = site_u64(site.video_sn.as_ref());
                    }
                }
                "gamer_hk" => {
                    if gamer_hk.is_none() {
                        gamer_hk = site_u64(site.video_sn.as_ref());
                    }
                }
                "bilibili" => {
                    if bilibili.is_none() {
                        bilibili = site_u64(site.season_id.as_ref());
                    }
                }
                other if other.starts_with("bilibili") => {
                    if bilibili_other.is_none() {
                        bilibili_other = site_u64(site.season_id.as_ref());
                    }
                }
                _ => {}
            }
        }
        let mapping = SiteMapping {
            bahamut_video_sn: gamer.or(gamer_hk),
            bilibili_season_id: bilibili.or(bilibili_other),
        };
        if mapping.bahamut_video_sn.is_some() || mapping.bilibili_season_id.is_some() {
            entries.insert(bgm_id, mapping);
        }
    }
    Some(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> &'static str {
        r#"{
            "items": [
                {"sites": [
                    {"site": "bangumi", "id": "400602"},
                    {"site": "gamer", "id": "127137", "video_sn": "35241"},
                    {"site": "bilibili", "id": "21087073", "season_id": "46089"},
                    {"site": "bilibili_hk_mo_tw", "id": "21087074", "season_id": "99999"}
                ]},
                {"sites": [
                    {"site": "bangumi", "id": "487630"},
                    {"site": "gamer", "id": "138607", "video_sn": 41645},
                    {"site": "bilibili", "id": "24474625", "season_id": 80763}
                ]},
                {"sites": [{"site": "bangumi", "id": "513878"}]},
                {"sites": [
                    {"site": "bangumi", "id": "515759"},
                    {"site": "gamer_hk", "id": "141647", "video_sn": "47221"}
                ]}
            ]
        }"#
    }

    #[test]
    fn parses_site_mappings_from_bangumi_data() {
        let entries = parse_data(fixture()).expect("parse");
        assert_eq!(entries.len(), 3);
        assert_eq!(
            entries.get(&400602).copied().unwrap_or_default(),
            SiteMapping {
                bahamut_video_sn: Some(35241),
                bilibili_season_id: Some(46089),
            }
        );
        assert_eq!(
            entries.get(&487630).copied().unwrap_or_default(),
            SiteMapping {
                bahamut_video_sn: Some(41645),
                bilibili_season_id: Some(80763),
            }
        );
        assert_eq!(
            entries.get(&515759).copied().unwrap_or_default(),
            SiteMapping {
                bahamut_video_sn: Some(47221),
                bilibili_season_id: None,
            }
        );
        assert!(!entries.contains_key(&513878));
    }

    #[test]
    fn loads_fresh_cache_and_looks_up_mapping() {
        let dir = tempfile::tempdir().expect("tempdir");
        let entries = parse_data(fixture()).expect("parse");
        write_file(&dir.path().join(MAP_FILE), &entries);
        let store = MappingStore::new(dir.path());
        assert_eq!(
            store.lookup(400602),
            SiteMapping {
                bahamut_video_sn: Some(35241),
                bilibili_season_id: Some(46089),
            }
        );
        assert_eq!(store.lookup(513878), SiteMapping::default());
        assert!(!store.stale.load(Ordering::Relaxed));
    }
}
