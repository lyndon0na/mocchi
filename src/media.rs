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
}

impl SourceKind {
    pub fn from_source(source: &str) -> Self {
        if source.starts_with("magnet:") {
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
}

/// 播放时用来在种子 / 磁力里选文件的集号。
pub fn playback_episode(meta: &PlaybackMeta) -> Option<u32> {
    meta.source_number()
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
