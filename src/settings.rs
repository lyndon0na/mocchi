use std::sync::atomic::{AtomicBool, Ordering};

pub const SUB_FONT_SIZE_MIN: u16 = 16;
pub const SUB_FONT_SIZE_MAX: u16 = 100;
pub const SUB_POS_MAX: u16 = 150;
pub const SUB_OUTLINE_SIZE_MAX: u16 = 8;
pub const DEFAULT_SUB_FONT_SIZE: u16 = 55;
pub const DEFAULT_SUB_POS: u16 = 100;
pub const DEFAULT_SUB_OUTLINE_SIZE: u16 = 2;
pub const DEFAULT_SUB_COLOR: &str = "#FFFFFFFF";
pub const DEFAULT_SUB_OUTLINE_COLOR: &str = "#FF000000";
pub const MAX_BT_PEER_BLACKLIST_CHARS: usize = 4096;

static SHOW_NSFW: AtomicBool = AtomicBool::new(true);

/// 是否在 Bangumi 搜索、探索与筛选浏览中显示 NSFW 条目。
pub fn show_nsfw() -> bool {
    SHOW_NSFW.load(Ordering::Relaxed)
}

pub fn set_show_nsfw(value: bool) {
    SHOW_NSFW.store(value, Ordering::Relaxed);
}

pub fn valid_color(text: &str) -> bool {
    let bytes = text.as_bytes();
    matches!(bytes.len(), 7 | 9) && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit)
}

pub fn sanitize_bt_peer_blacklist(text: &str) -> String {
    text.trim()
        .chars()
        .take(MAX_BT_PEER_BLACKLIST_CHARS)
        .collect()
}
