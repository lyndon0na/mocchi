pub mod embed;
pub mod ipc;
pub mod language;
pub mod progress;
pub mod screensaver;
pub mod subtitles;

use std::time::Duration;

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

/// 内嵌播放失败时的建议：只报错，不自动开外部窗口。
pub fn unavailable_hint() -> String {
    format!(
        "内嵌播放不可用（需要 Wayland 会话）。当前 WAYLAND_DISPLAY={}",
        std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "未设置".to_owned())
    )
}

pub fn sleep_cancellable(
    cancel: &std::sync::Arc<crate::session::download::Cancel>,
    delay: Duration,
) -> bool {
    crate::session::download::sleep_cancellable(cancel, delay)
}
