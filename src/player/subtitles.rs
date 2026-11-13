use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct SubtitleTrack {
    pub path: PathBuf,
    pub title: String,
}

#[derive(Debug, Default)]
pub struct SubtitleAssets {
    tracks: Vec<SubtitleTrack>,
}

impl SubtitleAssets {
    pub fn from_paths(paths: Vec<PathBuf>) -> Self {
        let tracks = paths
            .into_iter()
            .map(|path| SubtitleTrack {
                title: path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path,
            })
            .collect();
        Self { tracks }
    }

    pub fn tracks(&self) -> &[SubtitleTrack] {
        &self.tracks
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }
}

pub type SubtitleSlot = Arc<Mutex<Option<SubtitleAssets>>>;

#[derive(Clone, Default)]
pub struct LateSubtitles {
    pub slot: SubtitleSlot,
}

pub fn take_slot(slot: &SubtitleSlot) -> Option<SubtitleAssets> {
    slot.lock().ok()?.take()
}

/// mpv 的轨道语言匹配；空标记永远不命中。
pub fn matches_language(value: &str, preferred: &[String]) -> bool {
    if value.is_empty() || preferred.is_empty() {
        return false;
    }
    let lower = value.to_ascii_lowercase();
    let tokens: Vec<&str> = lower
        .split(['.', '-', '_', ' ', '&', '+'])
        .filter(|token| !token.is_empty())
        .collect();
    preferred.iter().any(|mark| {
        if mark.is_ascii() {
            tokens.iter().any(|token| token.eq_ignore_ascii_case(mark))
        } else {
            value.contains(mark.as_str())
        }
    })
}
