//! Animeko 订阅数据的本地持久化记录。
//!
//! 订阅拉取和 provider 生命周期由 `source_bridge` 管理，运行期源注册与播放前
//! 解析统一在 `stream_registry` 处理；这里只负责把订阅地址、快照和源开关写入
//! 磁盘。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::store;

const STORE_VERSION: u32 = 1;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SubscriptionRecord {
    pub id: String,
    pub url: String,
    #[serde(default)]
    pub snapshot_json: Option<String>,
    #[serde(default)]
    pub enabled: BTreeMap<String, bool>,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoreFile {
    version: u32,
    #[serde(default)]
    subscriptions: Vec<SubscriptionRecord>,
}

fn store_path() -> std::path::PathBuf {
    store::config_path(
        "MOCHI_SOURCE_SUBSCRIPTIONS_FILE",
        "source-subscriptions.json",
    )
}

pub fn load_records() -> Vec<SubscriptionRecord> {
    store::read_json::<StoreFile>(&store_path())
        .filter(|file| file.version == STORE_VERSION)
        .map(|file| file.subscriptions)
        .unwrap_or_default()
}

pub fn save_records(records: &[SubscriptionRecord]) -> Result<(), String> {
    store::write_json_atomic(
        &store_path(),
        &StoreFile {
            version: STORE_VERSION,
            subscriptions: records.to_vec(),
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

pub fn subscription_id(url: &str) -> String {
    fnv1a_hex(url.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscription_id_is_stable_and_trims_whitespace() {
        assert_eq!(
            subscription_id("https://example.com/sub.json"),
            subscription_id("  https://example.com/sub.json  ")
        );
        assert_ne!(
            subscription_id("https://example.com/a.json"),
            subscription_id("https://example.com/b.json")
        );
    }

    #[test]
    fn store_roundtrips_records() {
        let dir =
            std::env::temp_dir().join(format!("mocchi-subscriptions-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("source-subscriptions.json");
        let store_file = StoreFile {
            version: STORE_VERSION,
            subscriptions: vec![SubscriptionRecord {
                id: "id".to_owned(),
                url: "https://example.com/sub.json".to_owned(),
                snapshot_json: Some("{}".to_owned()),
                enabled: BTreeMap::from([("src".to_owned(), false)]),
                updated_at: 7,
                error: String::new(),
            }],
        };
        store::write_json_atomic(&path, &store_file).expect("write");
        let read: StoreFile = store::read_json(&path).expect("read");
        assert_eq!(read.version, STORE_VERSION);
        assert_eq!(read.subscriptions[0].enabled.get("src"), Some(&false));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
