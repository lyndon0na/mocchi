//! Kazumi 规则插件的持久化记录与运行期源注册表。
//!
//! 搜源桥接负责网络抓取与 provider 生命周期；播放器只通过这里的全局注册表
//! 按 `source_ref` 找回插件配置，在后台 resolution 线程里取播放直链。

use std::collections::{HashMap, HashSet};
use std::sync::{OnceLock, RwLock};

use ani_source::{resolve_stream, SourceError, StreamRelease, StreamTarget};
use serde::{Deserialize, Serialize};

use crate::store;

const KAZUMI_LEGACY_STORE_VERSION: u32 = 1;
const KAZUMI_STORE_VERSION: u32 = 2;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct KazumiPluginRecord {
    pub id: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub subscription_id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub api: String,
    #[serde(default)]
    pub search_mode: String,
    #[serde(default)]
    pub chapter_mode: String,
    #[serde(default)]
    pub rule_json: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct KazumiSubscriptionRecord {
    pub id: String,
    pub url: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, Default)]
pub struct KazumiState {
    pub plugins: Vec<KazumiPluginRecord>,
    pub subscriptions: Vec<KazumiSubscriptionRecord>,
}

#[derive(Debug, Serialize, Deserialize)]
struct KazumiStoreFile {
    version: u32,
    #[serde(default)]
    plugins: Vec<KazumiPluginRecord>,
    #[serde(default)]
    subscriptions: Vec<KazumiSubscriptionRecord>,
}

#[derive(Debug, Clone)]
pub struct RegisteredSource {
    pub source_ref: String,
    pub factory_id: String,
    pub arguments: serde_json::Value,
}

fn default_enabled() -> bool {
    true
}

fn kazumi_store_path() -> std::path::PathBuf {
    store::config_path(
        "ANI_SOURCE_KAZUMI_PLUGINS_FILE",
        "source-kazumi-plugins.json",
    )
}

pub fn load_kazumi_state() -> KazumiState {
    store::read_json::<KazumiStoreFile>(&kazumi_store_path())
        .filter(|file| {
            file.version == KAZUMI_STORE_VERSION || file.version == KAZUMI_LEGACY_STORE_VERSION
        })
        .map(|file| {
            let subscription_ids = file
                .subscriptions
                .iter()
                .map(|subscription| subscription.id.clone())
                .collect::<HashSet<_>>();
            let mut plugins = file.plugins;
            for plugin in &mut plugins {
                if !plugin.subscription_id.trim().is_empty()
                    && !subscription_ids.contains(&plugin.subscription_id)
                {
                    plugin.subscription_id.clear();
                }
            }
            KazumiState {
                plugins,
                subscriptions: file.subscriptions,
            }
        })
        .unwrap_or_default()
}

pub fn save_kazumi_state(state: &KazumiState) -> Result<(), String> {
    store::write_json_atomic(
        &kazumi_store_path(),
        &KazumiStoreFile {
            version: KAZUMI_STORE_VERSION,
            plugins: state.plugins.clone(),
            subscriptions: state.subscriptions.clone(),
        },
    )
}

fn fnv1a_hex(value: &str) -> String {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in value.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

pub fn kazumi_plugin_id(name: &str) -> String {
    fnv1a_hex(&name.trim().to_ascii_lowercase())
}

pub fn kazumi_subscription_id(url: &str) -> String {
    fnv1a_hex(&format!("subscription:{}", url.trim()))
}

#[derive(Default)]
struct RegistryState {
    sources: HashMap<String, RegisteredSource>,
    loaded: bool,
}

fn registry() -> &'static RwLock<RegistryState> {
    static REGISTRY: OnceLock<RwLock<RegistryState>> = OnceLock::new();
    REGISTRY.get_or_init(|| RwLock::new(RegistryState::default()))
}

pub fn publish_registry<I>(sources: I)
where
    I: IntoIterator<Item = RegisteredSource>,
{
    let mut next = HashMap::new();
    for source in sources {
        next.insert(source.source_ref.clone(), source);
    }
    let mut state = registry()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    state.sources = next;
    state.loaded = true;
}

fn disk_registered_sources() -> Vec<RegisteredSource> {
    let mut sources = Vec::new();
    for record in load_kazumi_state().plugins {
        let Ok(arguments) = serde_json::from_str::<serde_json::Value>(&record.rule_json) else {
            continue;
        };
        if !arguments.is_object() {
            continue;
        }
        sources.push(RegisteredSource {
            source_ref: format!("kz:{}", record.id),
            factory_id: "kazumi".to_owned(),
            arguments,
        });
    }
    sources
}

pub fn lookup_registered(source_ref: &str) -> Option<RegisteredSource> {
    if let Some(registered) = registry()
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .sources
        .get(source_ref)
        .cloned()
    {
        return Some(registered);
    }

    let mut state = registry()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !state.loaded {
        state.sources = disk_registered_sources()
            .into_iter()
            .map(|source| (source.source_ref.clone(), source))
            .collect();
        state.loaded = true;
    }
    state.sources.get(source_ref).cloned()
}

/// 解析流媒体候选：候选已带直链时直接用，否则按注册表里的插件配置分发。
pub fn resolve_registered_stream(stream: &StreamRelease) -> Result<StreamTarget, SourceError> {
    if !stream.url.trim().is_empty() {
        return Ok(StreamTarget {
            url: stream.url.trim().to_owned(),
            headers: stream.headers.clone(),
        });
    }
    let registered = lookup_registered(&stream.source_ref).ok_or_else(|| {
        SourceError::Parse("资源源不存在或已删除，请在设置中刷新后重新搜索资源".to_owned())
    })?;
    let factory_id = if registered.factory_id.trim().is_empty() {
        stream.factory_id.as_str()
    } else {
        registered.factory_id.as_str()
    };
    if factory_id == "kazumi" {
        return resolve_kazumi_stream(&registered.arguments, stream);
    }
    resolve_stream(factory_id, &registered.arguments, stream)
}

/// 先走静态解析；失败时用无头 WebView 加载播放页做通用嗅探。
fn resolve_kazumi_stream(
    arguments: &serde_json::Value,
    stream: &StreamRelease,
) -> Result<StreamTarget, SourceError> {
    match resolve_stream("kazumi", arguments, stream) {
        Ok(target) => Ok(target),
        Err(static_error) => {
            let request = match ani_source::kazumi::playback_page_request(arguments, stream) {
                Ok(request) => request,
                Err(_) => return Err(static_error),
            };
            match crate::kazumi_webview::sniff(&request.page_url, &request.headers) {
                Ok(target) => {
                    let mut headers = request.headers;
                    for (name, value) in target.headers {
                        merge_header(&mut headers, &name, &value);
                    }
                    Ok(StreamTarget {
                        url: target.url,
                        headers,
                    })
                }
                Err(crate::kazumi_webview::SniffError::Unavailable) => Err(static_error),
                Err(crate::kazumi_webview::SniffError::Failed(reason)) => {
                    Err(SourceError::Parse(reason))
                }
            }
        }
    }
}

fn merge_header(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    let name = name.trim();
    let value = value.trim();
    let valid_name = !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte > 0x20 && byte != b':' && byte < 0x7f);
    let valid_value = !value.is_empty() && !value.chars().any(char::is_control);
    if !valid_name || !valid_value {
        return;
    }
    if let Some((_, existing)) = headers
        .iter_mut()
        .find(|(existing, _)| existing.eq_ignore_ascii_case(name))
    {
        *existing = value.to_owned();
    } else {
        headers.push((name.to_owned(), value.to_owned()));
    }
}

#[cfg(test)]
pub(crate) fn registry_test_guard() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<std::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kazumi_plugin_id_is_stable_and_case_insensitive() {
        assert_eq!(
            kazumi_plugin_id("Synthetic Plugin"),
            kazumi_plugin_id("  synthetic plugin  ")
        );
        assert_ne!(kazumi_plugin_id("one"), kazumi_plugin_id("two"));
    }

    #[test]
    fn kazumi_store_roundtrips_records() {
        let path = std::env::temp_dir().join(format!(
            "ani-kazumi-plugins-store-{}.json",
            std::process::id()
        ));
        let store_file = KazumiStoreFile {
            version: KAZUMI_STORE_VERSION,
            plugins: vec![KazumiPluginRecord {
                id: "plugin".to_owned(),
                source_url: "https://example.test/rule.json".to_owned(),
                subscription_id: "subscription".to_owned(),
                name: "Synthetic Plugin".to_owned(),
                version: "1.0".to_owned(),
                api: "10".to_owned(),
                search_mode: "api".to_owned(),
                chapter_mode: "xpath".to_owned(),
                rule_json: r#"{"name":"Synthetic Plugin"}"#.to_owned(),
                enabled: true,
                updated_at: 7,
                error: String::new(),
            }],
            subscriptions: vec![KazumiSubscriptionRecord {
                id: "subscription".to_owned(),
                url: "https://example.test/repo/".to_owned(),
                name: "example.test/repo".to_owned(),
                enabled: true,
                updated_at: 8,
                error: String::new(),
            }],
        };
        store::write_json_atomic(&path, &store_file).expect("write");
        let read: KazumiStoreFile = store::read_json(&path).expect("read");
        assert_eq!(read.version, KAZUMI_STORE_VERSION);
        assert_eq!(read.plugins[0].name, "Synthetic Plugin");
        assert_eq!(read.plugins[0].subscription_id, "subscription");
        assert!(read.plugins[0].enabled);
        assert_eq!(read.subscriptions[0].url, "https://example.test/repo/");
        assert!(read.subscriptions[0].enabled);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn direct_stream_targets_bypass_registry_and_missing_sources_error() {
        let _guard = registry_test_guard();
        publish_registry([RegisteredSource {
            source_ref: "test:direct".to_owned(),
            factory_id: "kazumi".to_owned(),
            arguments: serde_json::json!({}),
        }]);
        let stream = StreamRelease {
            source_ref: "test:direct".to_owned(),
            url: "https://cdn.example.test/video.m3u8".to_owned(),
            headers: vec![("Referer".to_owned(), "https://example.test/".to_owned())],
            ..StreamRelease::default()
        };
        let target = resolve_registered_stream(&stream).expect("direct target");
        assert_eq!(target.url, "https://cdn.example.test/video.m3u8");
        assert_eq!(target.headers.len(), 1);

        let missing = StreamRelease {
            source_ref: "missing:source".to_owned(),
            ..StreamRelease::default()
        };
        assert!(resolve_registered_stream(&missing).is_err());
    }
}
