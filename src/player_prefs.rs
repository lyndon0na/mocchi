//! 播放器偏好（音量 / 静音 / 倍速 / 字幕样式 / 语言），跨视频和启动记忆。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::player::embed::Anime4kMode;
use crate::player::language::PreferredLanguage;
use crate::settings;
use crate::store;

const STORE_VERSION: u32 = 1;
pub const DEFAULT_VOLUME: i32 = 80;
pub const DEFAULT_SPEED: f64 = 1.0;
pub const MAX_BANDWIDTH_LIMIT_KBPS: i32 = 1_048_576;

/// 把界面里的 KB/s 档位换算成 BT / PikPak 使用的字节每秒；0 表示不限速。
pub fn kbps_to_bps(kbps: i32) -> Option<u32> {
    let kbps = kbps.clamp(0, MAX_BANDWIDTH_LIMIT_KBPS);
    (kbps > 0).then(|| (kbps as u32).saturating_mul(1024))
}

fn default_true() -> bool {
    true
}

fn default_bt_peer_blacklist() -> String {
    mocchi_bt::DEFAULT_PEER_BLACKLIST.to_owned()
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
    /// 旧配置里的 off/a/b/c 含义不变，新增的 `auto` 按输出与后端自动选档。
    #[serde(default)]
    pub anime4k: Anime4kMode,
    #[serde(default = "default_true")]
    pub auto_mark_watched: bool,
    /// 未收藏的条目播完时先记在本机，等用户收藏后再上传。
    #[serde(default = "default_true")]
    pub local_watch_uncollected: bool,
    #[serde(default = "default_true")]
    pub auto_play_next: bool,
    /// 播放器右侧选集面板是否使用网格布局。
    #[serde(default)]
    pub episode_grid: bool,
    /// 是否优先使用 PikPak 秒传取链；关闭后磁力一律走 BT。
    #[serde(default = "default_true")]
    pub pikpak_enabled: bool,
    /// 是否在 Bangumi 搜索、探索与筛选浏览中显示 NSFW 条目。
    #[serde(default = "default_true")]
    pub show_nsfw: bool,
    /// 是否对 NSFW 条目的封面做模糊处理。
    #[serde(default = "default_true")]
    pub nsfw_blur: bool,
    /// BT 下载限速；0 表示不限速。
    #[serde(default)]
    pub download_limit_kbps: i32,
    /// BT 上传限速；0 表示不限速。
    #[serde(default)]
    pub upload_limit_kbps: i32,
    /// BT Peer 指纹黑名单；每行 / 逗号分隔，空字符串表示不启用。
    #[serde(default = "default_bt_peer_blacklist")]
    pub bt_peer_blacklist: String,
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
            episode_grid: false,
            pikpak_enabled: true,
            show_nsfw: true,
            nsfw_blur: true,
            download_limit_kbps: 0,
            upload_limit_kbps: 0,
            bt_peer_blacklist: default_bt_peer_blacklist(),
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
        self.download_limit_kbps = self.download_limit_kbps.clamp(0, MAX_BANDWIDTH_LIMIT_KBPS);
        self.upload_limit_kbps = self.upload_limit_kbps.clamp(0, MAX_BANDWIDTH_LIMIT_KBPS);
        self.bt_peer_blacklist = settings::sanitize_bt_peer_blacklist(&self.bt_peer_blacklist);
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
        let file = StoreFile {
            version: STORE_VERSION,
            prefs: self.prefs.clone(),
        };
        store::write_json_atomic(&self.path, &file)
    }
}

impl Default for PlayerPrefsStore {
    fn default() -> Self {
        Self::new()
    }
}

fn default_path() -> PathBuf {
    store::config_path("MOCHI_PLAYER_PREFS_FILE", "player.json")
}

fn load(path: &Path) -> PlayerPrefs {
    let Some(file) = store::read_json::<StoreFile>(path) else {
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
    use std::fs;

    #[test]
    fn loads_defaults_and_saves_rounded_values() {
        let dir = std::env::temp_dir().join(format!("mocchi-prefs-{}", std::process::id()));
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
                episode_grid: true,
                pikpak_enabled: false,
                show_nsfw: false,
                nsfw_blur: false,
                download_limit_kbps: MAX_BANDWIDTH_LIMIT_KBPS + 1,
                upload_limit_kbps: MAX_BANDWIDTH_LIMIT_KBPS + 1,
                bt_peer_blacklist: format!(
                    "  -XL0018-{}  ",
                    "x".repeat(settings::MAX_BT_PEER_BLACKLIST_CHARS)
                ),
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
        assert!(reloaded.prefs().episode_grid);
        assert!(!reloaded.prefs().pikpak_enabled);
        assert!(!reloaded.prefs().show_nsfw);
        assert!(!reloaded.prefs().nsfw_blur);
        assert_eq!(
            reloaded.prefs().download_limit_kbps,
            MAX_BANDWIDTH_LIMIT_KBPS
        );
        assert_eq!(reloaded.prefs().upload_limit_kbps, MAX_BANDWIDTH_LIMIT_KBPS);
        assert_eq!(
            reloaded.prefs().bt_peer_blacklist.chars().count(),
            settings::MAX_BT_PEER_BLACKLIST_CHARS
        );
        assert!(reloaded.prefs().bt_peer_blacklist.starts_with("-XL0018-"));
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
            std::env::temp_dir().join(format!("mocchi-prefs-old-anime4k-{}", std::process::id()));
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
    fn anime4k_auto_round_trips_while_legacy_values_stay_put() {
        let dir = std::env::temp_dir().join(format!("mocchi-prefs-auto-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("player.json");

        // 旧配置里的手动档位（0–3 的语义）原样解码，不会被当成自动。
        for (stored, expected) in [
            ("off", Anime4kMode::Off),
            ("a", Anime4kMode::A),
            ("b", Anime4kMode::B),
            ("c", Anime4kMode::C),
        ] {
            fs::write(
                &path,
                format!(
                    "{{\"version\":1,\"prefs\":{{\"volume\":80,\"muted\":false,\"speed\":1.0,\
                     \"anime4k\":\"{stored}\"}}}}"
                ),
            )
            .expect("write");
            assert_eq!(PlayerPrefsStore::at(path.clone()).prefs().anime4k, expected);
        }

        fs::write(
            &path,
            br#"{"version":1,"prefs":{"volume":80,"muted":false,"speed":1.0,"anime4k":"auto"}}"#,
        )
        .expect("write");
        let mut store = PlayerPrefsStore::at(path.clone());
        assert_eq!(store.prefs().anime4k, Anime4kMode::Auto);

        store
            .save(PlayerPrefs {
                anime4k: Anime4kMode::Auto,
                ..store.prefs().clone()
            })
            .expect("save");
        assert_eq!(
            PlayerPrefsStore::at(path.clone()).prefs().anime4k,
            Anime4kMode::Auto
        );
        let text = fs::read_to_string(&path).expect("read");
        assert!(text.contains("\"anime4k\":\"auto\""), "{text}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ignores_corrupt_file() {
        let dir = std::env::temp_dir().join(format!("mocchi-prefs-bad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("player.json");
        fs::write(&path, b"not json").expect("write");
        assert_eq!(PlayerPrefsStore::at(path).prefs(), &PlayerPrefs::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_prefs_enable_new_switches_by_default() {
        let dir = std::env::temp_dir().join(format!("mocchi-prefs-old-{}", std::process::id()));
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
        assert!(!prefs.episode_grid);
        assert!(prefs.pikpak_enabled);
        assert!(prefs.show_nsfw);
        assert!(prefs.nsfw_blur);
        assert_eq!(prefs.download_limit_kbps, 0);
        assert_eq!(prefs.upload_limit_kbps, 0);
        assert_eq!(prefs.bt_peer_blacklist, mocchi_bt::DEFAULT_PEER_BLACKLIST);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn explicitly_empty_blacklist_is_not_replaced_by_defaults() {
        let dir =
            std::env::temp_dir().join(format!("mocchi-prefs-empty-bt-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("player.json");
        fs::write(
            &path,
            br#"{"version":1,"prefs":{"volume":50,"muted":false,"speed":1.0,"bt_peer_blacklist":""}}"#,
        )
        .expect("write");
        let prefs = PlayerPrefsStore::at(path).prefs().clone();
        assert!(prefs.bt_peer_blacklist.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
