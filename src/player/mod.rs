pub mod embed;
pub mod ipc;
pub mod language;
pub mod progress;
pub mod screensaver;
pub mod subtitles;

pub fn mask_url(url: &str) -> String {
    let host = url
        .split("://")
        .nth(1)
        .unwrap_or_default()
        .split(['/', '?'])
        .next()
        .unwrap_or_default();
    if host.is_empty() {
        // 本地文件没有主机名：日志里只留文件名，别把整条路径打出去。
        url.rsplit('/').next().unwrap_or(url).to_owned()
    } else {
        format!("{host}/…")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    Eof,
    Stopped,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaybackProgress {
    pub seconds: u64,
    pub duration: u64,
}

#[derive(Debug, Clone)]
pub enum StartEvent {
    Ready {
        subtitle_note: Option<String>,
    },
    Progress {
        progress: PlaybackProgress,
    },
    Stopped {
        progress: Option<PlaybackProgress>,
        end: EndReason,
    },
    Failed(String),
    Cancelled,
}

#[derive(Default)]
pub struct PlaybackExtras {
    pub subtitles: Option<subtitles::SubtitleAssets>,
    pub late: Option<subtitles::LateSubtitles>,
    pub resume: Option<PlaybackProgress>,
}
