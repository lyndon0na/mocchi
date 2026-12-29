//! 资源搜索源开关，独立于播放器偏好持久化。

use std::path::PathBuf;

use mocchi_source::SourceProviders;
use serde::{Deserialize, Serialize};

use crate::store;

const STORE_VERSION: u32 = 1;

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackPriority {
    #[default]
    BtFirst,
    StreamFirst,
}

impl PlaybackPriority {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BtFirst => "bt_first",
            Self::StreamFirst => "stream_first",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "stream_first" | "stream" => Self::StreamFirst,
            _ => Self::BtFirst,
        }
    }
}

impl<'de> Deserialize<'de> for PlaybackPriority {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Ok(Self::parse(&value))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourcePrefs {
    /// 内置源总开关：关闭时只停用，不覆盖各站点的单独开关。
    #[serde(default = "default_true")]
    pub builtin: bool,
    /// 旧文件没有这些字段时按主源开启处理。
    #[serde(default = "default_true")]
    pub anibt: bool,
    #[serde(default = "default_true")]
    pub animegarden: bool,
    #[serde(default = "default_true")]
    pub mikan_by_id: bool,
    pub dmhy: bool,
    pub mikan: bool,
    pub nyaa: bool,
    /// 扩展源总开关：关闭时只停用，不删除已导入的规则与订阅。
    #[serde(default = "default_true")]
    pub kazumi: bool,
    #[serde(default = "default_true")]
    pub animeko: bool,
    /// 来源类型只影响候选先后，不排除另一类。
    #[serde(default)]
    pub playback_priority: PlaybackPriority,
}

impl Default for SourcePrefs {
    fn default() -> Self {
        Self {
            builtin: true,
            anibt: true,
            animegarden: true,
            mikan_by_id: true,
            dmhy: false,
            mikan: false,
            nyaa: false,
            kazumi: true,
            animeko: true,
            playback_priority: PlaybackPriority::BtFirst,
        }
    }
}

impl SourcePrefs {
    pub fn configured_providers(&self) -> SourceProviders {
        SourceProviders {
            anibt: self.anibt,
            animegarden: self.animegarden,
            mikan_by_id: self.mikan_by_id,
            dmhy: self.dmhy,
            mikan: self.mikan,
            nyaa: self.nyaa,
        }
    }

    pub fn providers(&self) -> SourceProviders {
        if self.builtin {
            return self.configured_providers();
        }
        SourceProviders {
            anibt: false,
            animegarden: false,
            mikan_by_id: false,
            dmhy: false,
            mikan: false,
            nyaa: false,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct StoreFile {
    version: u32,
    #[serde(default)]
    prefs: SourcePrefs,
}

pub struct SourcePrefsStore {
    path: PathBuf,
    prefs: SourcePrefs,
}

impl SourcePrefsStore {
    pub fn new() -> Self {
        Self::at(store::config_path(
            "MOCHI_SOURCE_PREFS_FILE",
            "source-prefs.json",
        ))
    }

    pub fn at(path: PathBuf) -> Self {
        let prefs = store::read_json::<StoreFile>(&path)
            .filter(|file| file.version == STORE_VERSION)
            .map(|file| file.prefs)
            .unwrap_or_default();
        Self { path, prefs }
    }

    pub fn prefs(&self) -> &SourcePrefs {
        &self.prefs
    }

    pub fn save(&mut self, prefs: SourcePrefs) -> Result<(), String> {
        self.prefs = prefs;
        store::write_json_atomic(
            &self.path,
            &StoreFile {
                version: STORE_VERSION,
                prefs: self.prefs.clone(),
            },
        )
    }
}

impl Default for SourcePrefsStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn defaults_to_off_and_roundtrips() {
        let dir = std::env::temp_dir().join(format!("mocchi-source-prefs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("source-prefs.json");
        let mut store = SourcePrefsStore::at(path.clone());
        assert_eq!(store.prefs(), &SourcePrefs::default());
        assert!(store.prefs().builtin);
        assert!(!store.prefs().providers().dmhy);
        assert!(store.prefs().providers().anibt);
        assert!(store.prefs().kazumi);
        assert!(store.prefs().animeko);

        store
            .save(SourcePrefs {
                builtin: false,
                anibt: false,
                animegarden: true,
                mikan_by_id: true,
                dmhy: true,
                mikan: false,
                nyaa: true,
                kazumi: false,
                animeko: false,
                playback_priority: PlaybackPriority::StreamFirst,
            })
            .expect("save");
        let reloaded = SourcePrefsStore::at(path);
        assert_eq!(
            reloaded.prefs(),
            &SourcePrefs {
                builtin: false,
                anibt: false,
                animegarden: true,
                mikan_by_id: true,
                dmhy: true,
                mikan: false,
                nyaa: true,
                kazumi: false,
                animeko: false,
                playback_priority: PlaybackPriority::StreamFirst,
            }
        );
        assert!(!reloaded.prefs().providers().animegarden);
        assert!(reloaded.prefs().configured_providers().animegarden);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ignores_corrupt_file() {
        let dir =
            std::env::temp_dir().join(format!("mocchi-source-prefs-bad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("source-prefs.json");
        fs::write(&path, b"not json").expect("write");
        assert_eq!(SourcePrefsStore::at(path).prefs(), &SourcePrefs::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_file_enables_id_providers_by_default() {
        let dir =
            std::env::temp_dir().join(format!("mocchi-source-prefs-old-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("source-prefs.json");
        fs::write(
            &path,
            br#"{"version":1,"prefs":{"dmhy":true,"mikan":false,"nyaa":false}}"#,
        )
        .expect("write");
        let prefs = SourcePrefsStore::at(path).prefs().clone();
        assert!(prefs.builtin);
        assert!(prefs.anibt);
        assert!(prefs.animegarden);
        assert!(prefs.mikan_by_id);
        assert!(prefs.dmhy);
        assert!(prefs.kazumi);
        assert!(prefs.animeko);
        assert_eq!(prefs.playback_priority, PlaybackPriority::BtFirst);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn builtin_switch_gates_providers_without_clearing_site_choices() {
        let prefs = SourcePrefs {
            builtin: false,
            anibt: true,
            animegarden: false,
            mikan_by_id: true,
            dmhy: true,
            mikan: false,
            nyaa: false,
            kazumi: true,
            animeko: true,
            playback_priority: PlaybackPriority::BtFirst,
        };
        assert!(!prefs.providers().anibt);
        assert!(!prefs.providers().mikan_by_id);
        assert!(!prefs.providers().dmhy);
        assert!(prefs.configured_providers().anibt);
        assert!(prefs.configured_providers().mikan_by_id);
        assert!(prefs.configured_providers().dmhy);
    }
}
