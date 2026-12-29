//! Kazumi 规则插件的持久化记录。
//!
//! 搜源桥接负责网络抓取与 provider 生命周期；运行期源注册与播放前解析统一在
//! `stream_registry` 处理。

use std::collections::HashSet;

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

fn default_enabled() -> bool {
    true
}

fn kazumi_store_path() -> std::path::PathBuf {
    store::config_path(
        "MOCHI_SOURCE_KAZUMI_PLUGINS_FILE",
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
            "mocchi-kazumi-plugins-store-{}.json",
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
}
