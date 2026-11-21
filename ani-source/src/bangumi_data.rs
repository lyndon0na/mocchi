//! bangumi-data 的 `bgm_id -> mikan_id` 映射。
//!
//! 数据源是 `data.json` 的 `sites` 数组，只在启动时后台加载一次，缓存到
//! `ANI_CACHE_DIR`。未加载完成或加载失败时返回 miss，调用方回退按标题搜索。

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;

const DEFAULT_DATA_URL: &str = "https://unpkg.com/bangumi-data@0.3/dist/data.json";
const MAP_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(25);

#[derive(Default)]
struct MikanMap {
    ids: HashMap<i32, String>,
    loaded: bool,
}

static MAP: OnceLock<RwLock<MikanMap>> = OnceLock::new();

fn map() -> &'static RwLock<MikanMap> {
    MAP.get_or_init(|| {
        let mut state = MikanMap::default();
        if let Some((ids, age)) = load_cache() {
            if age <= MAP_TTL {
                state.ids = ids;
                state.loaded = true;
            }
        }
        if !state.loaded {
            std::thread::spawn(refresh);
        }
        RwLock::new(state)
    })
}

/// 按 bgm id 查 Mikan id；映射表尚未就绪时返回 `None`。
pub(crate) fn mikan_id(bgm_id: i32) -> Option<String> {
    map()
        .read()
        .ok()
        .and_then(|state| state.ids.get(&bgm_id).cloned())
}

#[cfg(test)]
pub(crate) fn inject_mikan_id(bgm_id: i32, id: &str) {
    if let Ok(mut state) = map().write() {
        state.ids.insert(bgm_id, id.to_owned());
        state.loaded = true;
    }
}

fn refresh() {
    let Some(body) = fetch() else {
        return;
    };
    let ids = match parse(&body) {
        Ok(ids) => ids,
        Err(_) => return,
    };
    if let Ok(mut state) = map().write() {
        state.ids = ids.clone();
        state.loaded = true;
    }
    save_cache(&ids);
}

fn fetch() -> Option<String> {
    let url = std::env::var("ANI_SOURCE_BANGUMI_DATA_URL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_DATA_URL.to_owned());
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(REQUEST_TIMEOUT))
        .build()
        .into();
    let mut response = agent.get(&url).call().ok()?;
    if !(200..300).contains(&response.status().as_u16()) {
        return None;
    }
    response.body_mut().read_to_string().ok()
}

#[derive(Deserialize)]
struct Entry {
    #[serde(default)]
    sites: Vec<SiteId>,
}

#[derive(Deserialize)]
struct SiteId {
    site: String,
    id: Option<String>,
}

fn parse(body: &str) -> Result<HashMap<i32, String>, serde_json::Error> {
    let entries: Vec<Entry> = serde_json::from_str(body)?;
    let mut ids = HashMap::new();
    for entry in entries {
        let bgm = entry
            .sites
            .iter()
            .find(|site| site.site == "bangumi")
            .and_then(|site| site.id.as_deref())
            .and_then(|id| id.parse::<i32>().ok());
        let Some(bgm_id) = bgm else {
            continue;
        };
        if let Some(mikan_id) = entry
            .sites
            .iter()
            .find(|site| site.site == "mikan")
            .and_then(|site| site.id.as_deref())
            .filter(|id| !id.is_empty())
        {
            ids.insert(bgm_id, mikan_id.to_owned());
        }
    }
    Ok(ids)
}

fn cache_path() -> Option<PathBuf> {
    let path = if let Some(root) = std::env::var_os("ANI_CACHE_DIR") {
        PathBuf::from(root)
    } else if let Some(root) = std::env::var_os("XDG_CACHE_HOME") {
        PathBuf::from(root).join("ani-qt")
    } else {
        PathBuf::from(std::env::var_os("HOME")?).join(".cache/ani-qt")
    };
    Some(path.join("source").join("bangumi-data-mikan.json"))
}

fn load_cache() -> Option<(HashMap<i32, String>, std::time::Duration)> {
    let path = cache_path()?;
    let body = fs::read_to_string(&path).ok()?;
    let ids: HashMap<i32, String> = serde_json::from_str(&body).ok()?;
    let saved = fs::metadata(&path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?;
    let age = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH + saved)
        .unwrap_or_default();
    Some((ids, age))
}

fn save_cache(ids: &HashMap<i32, String>) {
    let Some(path) = cache_path() else {
        return;
    };
    let Some(parent) = path.parent() else {
        return;
    };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    if let Ok(body) = serde_json::to_string(ids) {
        let _ = fs::write(path, body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mikan_ids_from_bangumi_data() {
        let body = r#"[
            {"sites":[{"site":"bangumi","id":"543360"},{"site":"mikan","id":"3905"}]},
            {"sites":[{"site":"bangumi","id":"42"},{"site":"aniList","id":"99"}]},
            {"sites":[{"site":"bangumi","id":null},{"site":"mikan","id":"7"}]}
        ]"#;
        let ids = parse(body).expect("parse");
        assert_eq!(ids.get(&543360).map(String::as_str), Some("3905"));
        assert!(!ids.contains_key(&42));
    }
}
