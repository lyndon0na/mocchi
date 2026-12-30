//! 弹幕偏好：开关、来源开关、样式、偏移、手动匹配与手动标题，独立于播放器偏好持久化。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::store;

const STORE_VERSION: u32 = 2;
const MAX_MANUAL_MATCHES: usize = 200;
const MAX_TITLE_MATCHES: usize = 500;
const MAX_TITLE_CHARS: usize = 200;
const MAX_BLOCKED_WORDS_CHARS: usize = 2000;
pub(crate) const MIN_SCROLL_SECONDS: i32 = 6;
pub(crate) const MAX_SCROLL_SECONDS: i32 = 30;

fn default_true() -> bool {
    true
}

fn default_font_size() -> i32 {
    34
}

fn default_opacity() -> i32 {
    90
}

fn default_area_percent() -> i32 {
    40
}

fn default_scroll_seconds() -> i32 {
    12
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DanmakuPrefs {
    pub enabled: bool,
    /// 是否启用 Bilibili 来源；与巴哈可同时开启。
    #[serde(default = "default_true")]
    pub bilibili_enabled: bool,
    /// 是否启用巴哈姆特来源；与 B 站可同时开启。
    #[serde(default = "default_true")]
    pub bahamut_enabled: bool,
    pub offset_ms: i32,
    pub font_size: i32,
    pub opacity: i32,
    pub area_percent: i32,
    pub scroll_seconds: i32,
    pub blocked_words: String,
    /// 键：`subject:episode`；值：手动匹配串。
    pub manual_matches: BTreeMap<String, String>,
    /// 键：`subject:source`；值：用户从候选标题中选中的作品。
    pub title_matches: BTreeMap<String, TitleMatch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TitleMatch {
    /// Bilibili `season_id` 或巴哈作品首集 `video_sn`。
    pub id: u64,
    pub title: String,
}

impl Default for DanmakuPrefs {
    fn default() -> Self {
        Self {
            enabled: true,
            bilibili_enabled: true,
            bahamut_enabled: true,
            offset_ms: 0,
            font_size: default_font_size(),
            opacity: default_opacity(),
            area_percent: default_area_percent(),
            scroll_seconds: default_scroll_seconds(),
            blocked_words: String::new(),
            manual_matches: BTreeMap::new(),
            title_matches: BTreeMap::new(),
        }
    }
}

impl DanmakuPrefs {
    pub fn sanitized(mut self) -> Self {
        self.offset_ms = self.offset_ms.clamp(-60_000, 60_000);
        self.font_size = self.font_size.clamp(16, 64);
        self.opacity = self.opacity.clamp(10, 100);
        self.area_percent = self.area_percent.clamp(10, 100);
        self.scroll_seconds = self
            .scroll_seconds
            .clamp(MIN_SCROLL_SECONDS, MAX_SCROLL_SECONDS);
        self.blocked_words = truncate_chars(self.blocked_words.trim(), MAX_BLOCKED_WORDS_CHARS);
        let mut matches = BTreeMap::new();
        for (key, value) in self.manual_matches {
            let key = key.trim().to_owned();
            let value = value.trim().to_owned();
            if key.is_empty() || value.is_empty() {
                continue;
            }
            if matches.len() >= MAX_MANUAL_MATCHES {
                break;
            }
            matches.insert(key, truncate_chars(&value, 500));
        }
        self.manual_matches = matches;
        let mut title_matches = BTreeMap::new();
        for (key, value) in self.title_matches {
            let key = key.trim().to_owned();
            if key.is_empty() || value.id == 0 {
                continue;
            }
            if title_matches.len() >= MAX_TITLE_MATCHES {
                break;
            }
            title_matches.insert(
                key,
                TitleMatch {
                    id: value.id,
                    title: truncate_chars(value.title.trim(), MAX_TITLE_CHARS),
                },
            );
        }
        self.title_matches = title_matches;
        self
    }
}

fn apply_legacy_source(prefs: &mut DanmakuPrefs, source: &str) {
    match source.trim().to_ascii_lowercase().as_str() {
        "bilibili" | "bili" => {
            prefs.bilibili_enabled = true;
            prefs.bahamut_enabled = false;
        }
        "bahamut" | "baha" => {
            prefs.bilibili_enabled = false;
            prefs.bahamut_enabled = true;
        }
        _ => {
            prefs.bilibili_enabled = true;
            prefs.bahamut_enabled = true;
        }
    }
}

fn truncate_chars(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

#[derive(Serialize)]
struct StoreFile<'a> {
    version: u32,
    prefs: &'a DanmakuPrefs,
}

#[derive(Deserialize)]
struct StoredFile {
    version: u32,
    #[serde(default)]
    prefs: serde_json::Value,
}

pub struct DanmakuPrefsStore {
    path: PathBuf,
    prefs: DanmakuPrefs,
}

impl DanmakuPrefsStore {
    pub fn new() -> Self {
        Self::at(default_path())
    }

    pub fn at(path: PathBuf) -> Self {
        let prefs = load(&path);
        Self { path, prefs }
    }

    pub fn prefs(&self) -> &DanmakuPrefs {
        &self.prefs
    }

    pub fn save(&mut self, prefs: DanmakuPrefs) -> Result<(), String> {
        self.prefs = prefs.sanitized();
        let file = StoreFile {
            version: STORE_VERSION,
            prefs: &self.prefs,
        };
        store::write_json_atomic(&self.path, &file)
    }
}

impl Default for DanmakuPrefsStore {
    fn default() -> Self {
        Self::new()
    }
}

fn default_path() -> PathBuf {
    store::config_path("MOCHI_DANMAKU_PREFS_FILE", "danmaku.json")
}

fn load(path: &Path) -> DanmakuPrefs {
    let Some(file) = store::read_json::<StoredFile>(path) else {
        return DanmakuPrefs::default();
    };
    if file.version == 0 || file.version > STORE_VERSION {
        return DanmakuPrefs::default();
    }
    let mut value = file.prefs;
    if file.version < 2
        && value
            .get("scroll_seconds")
            .and_then(serde_json::Value::as_i64)
            == Some(8)
    {
        if let Some(object) = value.as_object_mut() {
            object.insert(
                "scroll_seconds".to_owned(),
                serde_json::Value::from(default_scroll_seconds()),
            );
        }
    }
    let legacy_source = value
        .as_object_mut()
        .and_then(|object| object.remove("source"))
        .and_then(|source| source.as_str().map(str::to_owned));
    let mut prefs: DanmakuPrefs = serde_json::from_value(value).unwrap_or_default();
    if let Some(source) = legacy_source {
        apply_legacy_source(&mut prefs, &source);
    }
    prefs.sanitized()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_ranges_and_manual_matches() {
        let prefs = DanmakuPrefs {
            bilibili_enabled: true,
            bahamut_enabled: false,
            offset_ms: 999_999,
            font_size: 1,
            opacity: 200,
            area_percent: 0,
            scroll_seconds: 99,
            blocked_words: "  spoiler, 剧透  ".to_owned(),
            manual_matches: BTreeMap::from([
                (" 1:2 ".to_owned(), " ss46089 ".to_owned()),
                ("3:4".to_owned(), "  ".to_owned()),
            ]),
            ..Default::default()
        }
        .sanitized();
        assert!(prefs.bilibili_enabled);
        assert!(!prefs.bahamut_enabled);
        assert_eq!(prefs.offset_ms, 60_000);
        assert_eq!(prefs.font_size, 16);
        assert_eq!(prefs.opacity, 100);
        assert_eq!(prefs.area_percent, 10);
        assert_eq!(prefs.scroll_seconds, 30);
        assert_eq!(prefs.blocked_words, "spoiler, 剧透");
        assert_eq!(
            prefs.manual_matches.get("1:2").map(String::as_str),
            Some("ss46089")
        );
        assert!(!prefs.manual_matches.contains_key("3:4"));

        let low = DanmakuPrefs {
            scroll_seconds: 3,
            ..Default::default()
        }
        .sanitized();
        assert_eq!(low.scroll_seconds, 6);
    }

    #[test]
    fn migrates_previous_default_scroll_duration() {
        let dir = std::env::temp_dir().join(format!(
            "mocchi-danmaku-prefs-scroll-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("danmaku.json");
        store::write_json_atomic(
            &path,
            &serde_json::json!({
                "version": 1,
                "prefs": {
                    "enabled": true,
                    "scroll_seconds": 8,
                    "font_size": 42
                }
            }),
        )
        .expect("write v1 prefs");
        let loaded = DanmakuPrefsStore::at(path);
        assert_eq!(loaded.prefs().scroll_seconds, 12);
        assert_eq!(loaded.prefs().font_size, 42);
        assert!(loaded.prefs().enabled);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitizes_title_matches() {
        let prefs = DanmakuPrefs {
            title_matches: BTreeMap::from([
                (
                    " 400602:bilibili ".to_owned(),
                    TitleMatch {
                        id: 46089,
                        title: " 葬送的芙莉莲 ".to_owned(),
                    },
                ),
                (
                    "400602:bahamut".to_owned(),
                    TitleMatch {
                        id: 0,
                        title: "无效".to_owned(),
                    },
                ),
            ]),
            ..Default::default()
        }
        .sanitized();
        assert_eq!(
            prefs.title_matches.get("400602:bilibili"),
            Some(&TitleMatch {
                id: 46089,
                title: "葬送的芙莉莲".to_owned(),
            })
        );
        assert!(!prefs.title_matches.contains_key("400602:bahamut"));
    }

    #[test]
    fn round_trips_preferences() {
        let dir = std::env::temp_dir().join(format!("mocchi-danmaku-prefs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("danmaku.json");
        let mut store = DanmakuPrefsStore::at(path.clone());
        assert_eq!(store.prefs(), &DanmakuPrefs::default());
        store
            .save(DanmakuPrefs {
                enabled: false,
                bilibili_enabled: true,
                bahamut_enabled: false,
                font_size: 40,
                manual_matches: BTreeMap::from([(
                    "400602:1227087".to_owned(),
                    "ss46089".to_owned(),
                )]),
                title_matches: BTreeMap::from([(
                    "400602:bahamut".to_owned(),
                    TitleMatch {
                        id: 35241,
                        title: "葬送的芙莉蓮".to_owned(),
                    },
                )]),
                ..Default::default()
            })
            .expect("save");
        let raw = std::fs::read_to_string(&path).expect("read raw");
        assert!(!raw.contains("\"source\""));
        assert!(raw.contains("\"bilibili_enabled\":true"));
        assert!(raw.contains("\"bahamut_enabled\":false"));
        let loaded = DanmakuPrefsStore::at(path);
        assert!(!loaded.prefs().enabled);
        assert!(loaded.prefs().bilibili_enabled);
        assert!(!loaded.prefs().bahamut_enabled);
        assert_eq!(loaded.prefs().font_size, 40);
        assert_eq!(
            loaded
                .prefs()
                .manual_matches
                .get("400602:1227087")
                .map(String::as_str),
            Some("ss46089")
        );
        assert_eq!(
            loaded.prefs().title_matches.get("400602:bahamut"),
            Some(&TitleMatch {
                id: 35241,
                title: "葬送的芙莉蓮".to_owned(),
            })
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_legacy_single_source_preference() {
        let dir = std::env::temp_dir().join(format!(
            "mocchi-danmaku-prefs-legacy-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("danmaku.json");
        store::write_json_atomic(
            &path,
            &serde_json::json!({
                "version": STORE_VERSION,
                "prefs": {
                    "enabled": true,
                    "source": "bahamut",
                    "font_size": 42,
                    "blocked_words": "剧透"
                }
            }),
        )
        .expect("write legacy");
        let loaded = DanmakuPrefsStore::at(path);
        assert!(!loaded.prefs().bilibili_enabled);
        assert!(loaded.prefs().bahamut_enabled);
        assert_eq!(loaded.prefs().font_size, 42);
        assert_eq!(loaded.prefs().blocked_words, "剧透");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_auto_keeps_both_sources_enabled() {
        let dir = std::env::temp_dir().join(format!(
            "mocchi-danmaku-prefs-legacy-auto-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("danmaku.json");
        store::write_json_atomic(
            &path,
            &serde_json::json!({
                "version": STORE_VERSION,
                "prefs": {
                    "source": "auto"
                }
            }),
        )
        .expect("write legacy");
        let loaded = DanmakuPrefsStore::at(path);
        assert!(loaded.prefs().bilibili_enabled);
        assert!(loaded.prefs().bahamut_enabled);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_source_values_map_to_source_switches() {
        let mut prefs = DanmakuPrefs {
            bilibili_enabled: false,
            bahamut_enabled: false,
            ..Default::default()
        };
        apply_legacy_source(&mut prefs, "auto");
        assert!(prefs.bilibili_enabled && prefs.bahamut_enabled);

        apply_legacy_source(&mut prefs, "bilibili");
        assert!(prefs.bilibili_enabled && !prefs.bahamut_enabled);

        apply_legacy_source(&mut prefs, "baha");
        assert!(!prefs.bilibili_enabled && prefs.bahamut_enabled);

        apply_legacy_source(&mut prefs, "unexpected");
        assert!(prefs.bilibili_enabled && prefs.bahamut_enabled);
    }
}
