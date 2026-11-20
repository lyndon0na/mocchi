//! 播放器偏好（音量 / 静音 / 倍速 / 字幕样式 / 语言），跨视频和启动记忆。

use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::player::embed::Anime4kMode;
use crate::player::language::PreferredLanguage;
use crate::settings;

const STORE_VERSION: u32 = 1;
pub const DEFAULT_VOLUME: i32 = 80;
pub const DEFAULT_SPEED: f64 = 1.0;

fn default_true() -> bool {
    true
}

fn default_sub_font_size() -> i32 {
    i32::from(settings::DEFAULT_SUB_FONT_SIZE)
}

fn default_sub_pos() -> i32 {
    i32::from(settings::DEFAULT_SUB_POS)
}

fn default_sub_color() -> String {
    settings::DEFAULT_SUB_COLOR.to_owned()
}

fn default_sub_outline_size() -> i32 {
    i32::from(settings::DEFAULT_SUB_OUTLINE_SIZE)
}

fn default_sub_outline_color() -> String {
    settings::DEFAULT_SUB_OUTLINE_COLOR.to_owned()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerPrefs {
    pub volume: i32,
    pub muted: bool,
    pub speed: f64,
    /// 内置 Anime4K 档位；旧版 `player.json` 没有这一项时按关闭处理。
    #[serde(default)]
    pub anime4k: Anime4kMode,
    #[serde(default = "default_true")]
    pub auto_mark_watched: bool,
    /// 未收藏的条目播完时先记在本机，等用户收藏后再上传。
    #[serde(default = "default_true")]
    pub local_watch_uncollected: bool,
    #[serde(default = "default_true")]
    pub auto_play_next: bool,
    /// 是否优先使用 PikPak 秒传取链；关闭后磁力一律走 BT。
    #[serde(default = "default_true")]
    pub pikpak_enabled: bool,
    #[serde(default = "default_sub_font_size")]
    pub sub_font_size: i32,
    #[serde(default = "default_sub_pos")]
    pub sub_pos: i32,
    #[serde(default = "default_sub_color")]
    pub sub_color: String,
    #[serde(default = "default_sub_outline_size")]
    pub sub_outline_size: i32,
    #[serde(default = "default_sub_outline_color")]
    pub sub_outline_color: String,
    /// 首选音轨语言；`auto` 使用视频自身的默认音轨。
    #[serde(default)]
    pub audio_lang: PreferredLanguage,
    /// 首选字幕语言；`auto` 每次开播时跟随系统语言。
    #[serde(default)]
    pub sub_lang: PreferredLanguage,
}

impl Default for PlayerPrefs {
    fn default() -> Self {
        Self {
            volume: DEFAULT_VOLUME,
            muted: false,
            speed: DEFAULT_SPEED,
            anime4k: Anime4kMode::Off,
            auto_mark_watched: true,
            local_watch_uncollected: true,
            auto_play_next: true,
            pikpak_enabled: true,
            sub_font_size: default_sub_font_size(),
            sub_pos: default_sub_pos(),
            sub_color: default_sub_color(),
            sub_outline_size: default_sub_outline_size(),
            sub_outline_color: default_sub_outline_color(),
            audio_lang: PreferredLanguage::Auto,
            sub_lang: PreferredLanguage::Auto,
        }
    }
}

impl PlayerPrefs {
    pub fn sanitized(mut self) -> Self {
        self.volume = self.volume.clamp(0, 100);
        self.speed = if self.speed.is_finite() {
            self.speed.clamp(0.5, 3.0)
        } else {
            DEFAULT_SPEED
        };
        self.sub_font_size = self.sub_font_size.clamp(
            i32::from(settings::SUB_FONT_SIZE_MIN),
            i32::from(settings::SUB_FONT_SIZE_MAX),
        );
        self.sub_pos = self.sub_pos.clamp(0, i32::from(settings::SUB_POS_MAX));
        self.sub_outline_size = self
            .sub_outline_size
            .clamp(0, i32::from(settings::SUB_OUTLINE_SIZE_MAX));
        if !settings::valid_color(&self.sub_color) {
            self.sub_color = default_sub_color();
        }
        if !settings::valid_color(&self.sub_outline_color) {
            self.sub_outline_color = default_sub_outline_color();
        }
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoreFile {
    version: u32,
    #[serde(default)]
    prefs: PlayerPrefs,
}

pub struct PlayerPrefsStore {
    path: PathBuf,
    prefs: PlayerPrefs,
}

impl PlayerPrefsStore {
    pub fn new() -> Self {
        Self::at(default_path())
    }

    pub fn at(path: PathBuf) -> Self {
        let prefs = load(&path);
        Self { path, prefs }
    }

    pub fn prefs(&self) -> &PlayerPrefs {
        &self.prefs
    }

    pub fn save(&mut self, prefs: PlayerPrefs) -> Result<(), String> {
        self.prefs = prefs.sanitized();
        let parent = self
            .path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(|error| format!("创建目录失败：{error}"))?;
        let file = StoreFile {
            version: STORE_VERSION,
            prefs: self.prefs.clone(),
        };
        let bytes = serde_json::to_vec(&file).map_err(|error| format!("序列化失败：{error}"))?;
        let temp = self
            .path
            .with_extension(format!("tmp-{}", std::process::id()));
        let mut handle = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temp)
            .map_err(|error| format!("写入临时文件失败：{error}"))?;
        handle
            .write_all(&bytes)
            .map_err(|error| format!("写入临时文件失败：{error}"))?;
        drop(handle);
        fs::rename(&temp, &self.path).map_err(|error| {
            let _ = fs::remove_file(&temp);
            format!("提交失败：{error}")
        })
    }
}

impl Default for PlayerPrefsStore {
    fn default() -> Self {
        Self::new()
    }
}

fn default_path() -> PathBuf {
    if let Some(path) = std::env::var_os("ANI_PLAYER_PREFS_FILE") {
        if !path.is_empty() {
            return PathBuf::from(path);
        }
    }
    let root = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|home| home.join(".local").join("state"))
        })
        .unwrap_or_else(|| PathBuf::from(".ani-qt-state"));
    root.join("ani-qt").join("player.json")
}

fn load(path: &Path) -> PlayerPrefs {
    let Ok(bytes) = fs::read(path) else {
        return PlayerPrefs::default();
    };
    let Ok(file) = serde_json::from_slice::<StoreFile>(&bytes) else {
        return PlayerPrefs::default();
    };
    if file.version != STORE_VERSION {
        return PlayerPrefs::default();
    }
    file.prefs.sanitized()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_defaults_and_saves_rounded_values() {
        let dir = std::env::temp_dir().join(format!("ani-prefs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("player.json");
        let mut store = PlayerPrefsStore::at(path.clone());
        assert_eq!(store.prefs(), &PlayerPrefs::default());
        store
            .save(PlayerPrefs {
                volume: 130,
                muted: true,
                speed: 9.0,
                anime4k: Anime4kMode::B,
                auto_mark_watched: false,
                local_watch_uncollected: false,
                auto_play_next: false,
                pikpak_enabled: false,
                sub_font_size: 1,
                sub_pos: 999,
                sub_color: "not-a-color".to_owned(),
                sub_outline_size: 99,
                sub_outline_color: "#FF112233".to_owned(),
                audio_lang: PreferredLanguage::Japanese,
                sub_lang: PreferredLanguage::Cantonese,
            })
            .expect("save");
        let reloaded = PlayerPrefsStore::at(path);
        assert_eq!(reloaded.prefs().volume, 100);
        assert!(reloaded.prefs().muted);
        assert_eq!(reloaded.prefs().speed, 3.0);
        assert_eq!(reloaded.prefs().anime4k, Anime4kMode::B);
        assert!(!reloaded.prefs().auto_mark_watched);
        assert!(!reloaded.prefs().local_watch_uncollected);
        assert!(!reloaded.prefs().auto_play_next);
        assert!(!reloaded.prefs().pikpak_enabled);
        assert_eq!(
            reloaded.prefs().sub_font_size,
            i32::from(settings::SUB_FONT_SIZE_MIN)
        );
        assert_eq!(reloaded.prefs().sub_pos, i32::from(settings::SUB_POS_MAX));
        assert_eq!(reloaded.prefs().sub_color, settings::DEFAULT_SUB_COLOR);
        assert_eq!(
            reloaded.prefs().sub_outline_size,
            i32::from(settings::SUB_OUTLINE_SIZE_MAX)
        );
        assert_eq!(reloaded.prefs().sub_outline_color, "#FF112233");
        assert_eq!(reloaded.prefs().audio_lang, PreferredLanguage::Japanese);
        assert_eq!(reloaded.prefs().sub_lang, PreferredLanguage::Cantonese);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_file_without_anime4k_loads_off() {
        let dir =
            std::env::temp_dir().join(format!("ani-prefs-old-anime4k-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("player.json");
        fs::write(
            &path,
            br#"{"version":1,"prefs":{"volume":70,"muted":false,"speed":1.25}}"#,
        )
        .expect("write");
        let store = PlayerPrefsStore::at(path);
        assert_eq!(store.prefs().volume, 70);
        assert_eq!(store.prefs().anime4k, Anime4kMode::Off);
        assert_eq!(
            store.prefs().sub_font_size,
            i32::from(settings::DEFAULT_SUB_FONT_SIZE)
        );
        assert_eq!(store.prefs().sub_color, settings::DEFAULT_SUB_COLOR);
        assert_eq!(store.prefs().audio_lang, PreferredLanguage::Auto);
        assert_eq!(store.prefs().sub_lang, PreferredLanguage::Auto);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ignores_corrupt_file() {
        let dir = std::env::temp_dir().join(format!("ani-prefs-bad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("player.json");
        fs::write(&path, b"not json").expect("write");
        assert_eq!(PlayerPrefsStore::at(path).prefs(), &PlayerPrefs::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_prefs_enable_new_switches_by_default() {
        let dir = std::env::temp_dir().join(format!("ani-prefs-old-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("player.json");
        fs::write(
            &path,
            br#"{"version":1,"prefs":{"volume":50,"muted":false,"speed":1.0}}"#,
        )
        .expect("write");
        let prefs = PlayerPrefsStore::at(path).prefs().clone();
        assert_eq!(prefs.volume, 50);
        assert!(prefs.auto_mark_watched);
        assert!(prefs.local_watch_uncollected);
        assert!(prefs.auto_play_next);
        assert!(prefs.pikpak_enabled);
        let _ = fs::remove_dir_all(&dir);
    }
}
