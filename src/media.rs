//! 播放目标与来源的共享值对象。
//!
//! `HistoryItem`、`TaskRecord`、`DownloadDraft` 和播放上下文都复用这里的
//! 剧集标识；集号兜底规则只在这里实现一次。

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Local,
    Magnet,
    #[serde(rename = "pikpak")]
    PikPak,
    Torrent,
    Stream,
}

impl SourceKind {
    pub fn from_source(source: &str) -> Self {
        if ani_source::is_stream_uri(source) {
            Self::Stream
        } else if source.starts_with("magnet:") {
            Self::Magnet
        } else if source.starts_with("http://") || source.starts_with("https://") {
            Self::Torrent
        } else {
            Self::Local
        }
    }

    /// 续播沿用上次实际播放方式：只有上次确实走 PikPak 才重新取链，
    /// 回退 BT 的记录直接复用本地缓存。
    pub fn resumes_with_pikpak(self) -> bool {
        matches!(self, Self::PikPak)
    }
}

/// 运行时选择哪条播放路线；与落盘用的 `SourceKind` 分开。
///
/// `SourceKind` 同时记录资源协议和上次实际路线，供续播判断；真正开播前
/// 再把它解析成路线，避免各入口重复传 `prefer_pikpak` 布尔值并自行兜底。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackRoute {
    Local,
    Bt,
    PikPak,
    Stream,
}

impl PlaybackRoute {
    /// 根据资源地址和用户是否偏好 PikPak 选择路线；非磁力永远不走 PikPak。
    pub fn choose(source: &str, prefer_pikpak: bool) -> Self {
        let source = source.trim();
        match SourceKind::from_source(source) {
            SourceKind::Local => Self::Local,
            SourceKind::Stream => Self::Stream,
            _ if prefer_pikpak && is_magnet(source) => Self::PikPak,
            _ => Self::Bt,
        }
    }

    /// 开播前兜底：关闭 PikPak 或资源不是合法磁力时退回 BT。
    pub fn normalized(self, source: &str, pikpak_enabled: bool) -> Self {
        if self == Self::PikPak && (!pikpak_enabled || !is_magnet(source)) {
            Self::Bt
        } else {
            self
        }
    }

    /// 这次播放实际写回历史 / 下载的来源类型。
    pub fn source_kind(self, source: &str) -> SourceKind {
        match self {
            Self::Local => SourceKind::Local,
            Self::PikPak => SourceKind::PikPak,
            Self::Stream => SourceKind::Stream,
            Self::Bt => SourceKind::from_source(source.trim()),
        }
    }
}

/// 磁力链接至少要带 `xt=urn:btih:` 才能交给 PikPak / BT 解析。
pub fn is_magnet(source: &str) -> bool {
    let lower = source.trim().to_ascii_lowercase();
    lower.starts_with("magnet:?") && lower.contains("xt=urn:btih:")
}

/// 一集在 Bangumi 与资源文件里的两套编号。
///
/// 续作可能使用跨季连续的 Bangumi 集号，而种子 / 磁力里的文件按本季
/// 重新编号；有 `source` 时必须优先它。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EpisodeRef {
    pub bangumi: f64,
    pub source: Option<u32>,
}

impl EpisodeRef {
    pub fn new(bangumi: f64, source: Option<u32>) -> Self {
        Self {
            bangumi: normalize_episode(bangumi),
            source,
        }
    }

    pub fn from_optional(episode: Option<u32>, source: Option<u32>) -> Self {
        Self::new(episode.map(f64::from).unwrap_or(0.0), source)
    }

    /// 在种子 / 磁力里选文件时使用的集号。
    pub fn source_number(self) -> Option<u32> {
        self.source.or_else(|| episode_number(self.bangumi))
    }
}

pub fn episode_number(episode: f64) -> Option<u32> {
    if episode.is_finite() && episode >= 1.0 {
        let value = episode.round();
        if value <= f64::from(u32::MAX) {
            return Some(value as u32);
        }
    }
    None
}

pub fn source_episode_hint(episode: i32) -> Option<u32> {
    (episode > 0).then_some(episode as u32)
}

/// 播放、历史、下载共用的剧集元数据。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaRef {
    pub subject_id: i32,
    pub episode: f64,
    pub source_episode: Option<u32>,
    pub episode_type: i32,
    pub episode_id: i32,
    pub title: String,
    pub subject_title: String,
    pub episode_label: String,
    pub cover: String,
    pub source: String,
    /// 资源候选的种子 / 发布标题，用于加载与历史续播时展示当前资源。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub resource_title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_kind: Option<SourceKind>,
    pub subtitle: String,
}

/// 兼容现有调用点的旧名字。
pub type PlaybackMeta = MediaRef;

impl MediaRef {
    pub fn key(&self) -> String {
        if self.subject_id > 0 {
            episode_key(self.subject_id, self.episode_type, self.episode)
        } else {
            match self.source_kind() {
                SourceKind::Local => local_key(&self.source),
                kind => source_key(kind, &self.source),
            }
        }
    }

    pub fn source_kind(&self) -> SourceKind {
        self.source_kind
            .unwrap_or_else(|| SourceKind::from_source(&self.source))
    }

    pub fn episode_ref(&self) -> EpisodeRef {
        EpisodeRef::new(self.episode, self.source_episode)
    }

    pub fn source_number(&self) -> Option<u32> {
        self.episode_ref().source_number()
    }

    pub fn resource_display_name(&self) -> String {
        let title = self.resource_title.trim();
        if title.is_empty() {
            resource_display_name(&self.source)
        } else {
            title.to_owned()
        }
    }
}

/// 播放时用来在种子 / 磁力里选文件的集号。
pub fn playback_episode(meta: &PlaybackMeta) -> Option<u32> {
    meta.source_number()
}

/// 从资源地址提取可展示的名称：磁力优先取 `dn`，否则显示信息哈希或 URL 文件名。
pub fn resource_display_name(source: &str) -> String {
    let source = source.trim();
    if source.is_empty() {
        return String::new();
    }
    if ani_source::is_stream_uri(source) {
        return "流媒体".to_owned();
    }
    let lower = source.to_ascii_lowercase();
    if lower.starts_with("magnet:") {
        if let Some((_, query)) = source.split_once('?') {
            let mut infohash = None;
            for pair in query.split('&') {
                let Some((key, value)) = pair.split_once('=') else {
                    continue;
                };
                if key.eq_ignore_ascii_case("dn") {
                    let name = percent_decode(value);
                    let name = name.trim();
                    if !name.is_empty() {
                        return name.to_owned();
                    }
                } else if infohash.is_none() && key.eq_ignore_ascii_case("xt") {
                    if let Some(hash) = value.to_ascii_lowercase().strip_prefix("urn:btih:") {
                        infohash = Some(hash.to_owned());
                    }
                }
            }
            if let Some(hash) = infohash {
                return format!("磁力 {hash}");
            }
        }
        return source.to_owned();
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let path = source
            .split(|ch| ch == '?' || ch == '#')
            .next()
            .unwrap_or(source);
        if let Some(name) = path.rsplit('/').find(|segment| !segment.is_empty()) {
            return percent_decode(name);
        }
        return source.to_owned();
    }
    std::path::Path::new(source)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| source.to_owned())
}

/// 将桌面文件传入的 `file:` URI 转成本地路径；其它参数保持原样。
pub fn local_uri_to_path(raw: &str) -> String {
    let Ok(url) = url::Url::parse(raw) else {
        return raw.to_owned();
    };
    if url.scheme() != "file" {
        return raw.to_owned();
    }
    url.to_file_path()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_else(|_| raw.to_owned())
}

fn percent_decode(value: &str) -> String {
    fn hex(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }

    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2])) {
                decoded.push(high * 16 + low);
                index += 3;
                continue;
            }
        }
        if bytes[index] == b'+' {
            decoded.push(b' ');
        } else {
            decoded.push(bytes[index]);
        }
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

pub fn episode_key(subject_id: i32, episode_type: i32, episode: f64) -> String {
    format!(
        "episode:{subject_id}:{episode_type}:{:.3}",
        normalize_episode(episode)
    )
}

fn local_key(path: &str) -> String {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path));
    format!("local:{}", canonical.to_string_lossy())
}

fn source_key(kind: SourceKind, source: &str) -> String {
    let prefix = match kind {
        // 磁力的本地 BT 与 PikPak 秒传共用一条记录，换播放方式仍能续播。
        SourceKind::Magnet | SourceKind::PikPak => "magnet",
        SourceKind::Torrent => "torrent",
        SourceKind::Stream => "stream",
        SourceKind::Local => "local",
    };
    format!("{prefix}:{:016x}", fnv1a(source.as_bytes()))
}

pub(crate) fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn normalize_episode(episode: f64) -> f64 {
    if episode.is_finite() && episode >= 0.0 {
        episode
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_display_name_reads_magnet_name_or_infohash() {
        assert_eq!(
            resource_display_name("magnet:?xt=urn:btih:abc&dn=%5BANi%5D+Show+-+02+%5B1080P%5D"),
            "[ANi] Show - 02 [1080P]"
        );
        assert_eq!(resource_display_name("magnet:?xt=urn:btih:abc"), "磁力 abc");
        assert_eq!(
            resource_display_name("https://example.com/files/show.torrent?token=1"),
            "show.torrent"
        );
    }

    #[test]
    fn desktop_file_uris_are_converted_to_local_paths() {
        assert_eq!(
            local_uri_to_path("file:///tmp/Show%20Episode.mkv"),
            "/tmp/Show Episode.mkv"
        );
        assert_eq!(local_uri_to_path("/tmp/Show.mkv"), "/tmp/Show.mkv");
        assert_eq!(
            local_uri_to_path("magnet:?xt=urn:btih:abc"),
            "magnet:?xt=urn:btih:abc"
        );
    }

    #[test]
    fn source_episode_wins_over_continuous_numbering() {
        assert_eq!(EpisodeRef::new(55.0, Some(3)).source_number(), Some(3));
        assert_eq!(EpisodeRef::new(55.0, None).source_number(), Some(55));
        assert_eq!(EpisodeRef::new(0.0, None).source_number(), None);
    }

    #[test]
    fn pikpak_and_magnet_share_the_history_key() {
        let mut magnet = MediaRef {
            source: "magnet:?xt=urn:btih:abc".to_owned(),
            source_kind: Some(SourceKind::Magnet),
            ..MediaRef::default()
        };
        let key = magnet.key();
        magnet.source_kind = Some(SourceKind::PikPak);
        assert_eq!(magnet.key(), key);
        assert!(key.starts_with("magnet:"));
    }

    #[test]
    fn playback_route_prefers_pikpak_only_for_magnets() {
        let magnet = "magnet:?xt=urn:btih:abc";
        assert_eq!(PlaybackRoute::choose(magnet, true), PlaybackRoute::PikPak);
        assert_eq!(PlaybackRoute::choose(magnet, false), PlaybackRoute::Bt);
        assert_eq!(
            PlaybackRoute::choose("https://example.com/a.torrent", true),
            PlaybackRoute::Bt
        );
        assert_eq!(
            PlaybackRoute::choose("/tmp/a.mkv", true),
            PlaybackRoute::Local
        );
        assert_eq!(
            PlaybackRoute::choose("magnet:?dn=no-hash", true),
            PlaybackRoute::Bt
        );
        assert_eq!(
            PlaybackRoute::choose("  magnet:?xt=urn:btih:abc", true),
            PlaybackRoute::PikPak
        );
        assert_eq!(
            PlaybackRoute::choose("  magnet:?xt=urn:btih:abc", false),
            PlaybackRoute::Bt
        );
        let stream = ani_source::encode_stream_uri(&ani_source::StreamRelease::default());
        assert_eq!(PlaybackRoute::choose(&stream, true), PlaybackRoute::Stream);
        assert_eq!(SourceKind::from_source(&stream), SourceKind::Stream);
        assert_eq!(
            PlaybackRoute::Stream.source_kind(&stream),
            SourceKind::Stream
        );
    }

    #[test]
    fn disabled_pikpak_falls_back_to_bt() {
        let magnet = "magnet:?xt=urn:btih:abc";
        assert_eq!(
            PlaybackRoute::PikPak.normalized(magnet, false),
            PlaybackRoute::Bt
        );
        assert_eq!(
            PlaybackRoute::PikPak.normalized(magnet, true),
            PlaybackRoute::PikPak
        );
        assert_eq!(
            PlaybackRoute::PikPak.normalized("https://example.com/a.torrent", true),
            PlaybackRoute::Bt
        );
    }

    #[test]
    fn playback_route_maps_to_persisted_source_kind() {
        let magnet = "magnet:?xt=urn:btih:abc";
        assert_eq!(
            PlaybackRoute::PikPak.source_kind(magnet),
            SourceKind::PikPak
        );
        assert_eq!(PlaybackRoute::Bt.source_kind(magnet), SourceKind::Magnet);
        assert_eq!(
            PlaybackRoute::Bt.source_kind("  magnet:?xt=urn:btih:abc"),
            SourceKind::Magnet
        );
        assert_eq!(
            PlaybackRoute::Bt.source_kind("https://example.com/a.torrent"),
            SourceKind::Torrent
        );
        assert_eq!(
            PlaybackRoute::Local.source_kind("/tmp/a.mkv"),
            SourceKind::Local
        );
    }

    #[test]
    fn legacy_flat_json_still_deserializes() {
        let media: MediaRef = serde_json::from_str(
            r#"{
                "subject_id": 42,
                "episode": 3.0,
                "source_episode": 2,
                "episode_type": 0,
                "episode_id": 9003,
                "title": "测试番 · 第 3 集",
                "subject_title": "测试番",
                "episode_label": "第 3 集",
                "cover": "",
                "source": "magnet:?xt=urn:btih:abc",
                "source_kind": "magnet",
                "subtitle": ""
            }"#,
        )
        .expect("legacy media");
        assert_eq!(media.episode, 3.0);
        assert_eq!(media.source_episode, Some(2));
        assert_eq!(media.source_kind(), SourceKind::Magnet);
    }
}
