use std::time::Duration;

const LOAD_RETRY_DELAYS: [Duration; 2] = [Duration::from_millis(300), Duration::from_millis(900)];
pub const LOAD_RETRIES: usize = LOAD_RETRY_DELAYS.len();

pub fn retry_delay(attempt: usize) -> Duration {
    LOAD_RETRY_DELAYS.get(attempt).copied().unwrap_or(
        *LOAD_RETRY_DELAYS
            .last()
            .unwrap_or(&Duration::from_millis(900)),
    )
}

/// 从 mpv 错误日志里只取 HTTP 状态码，避免把带签名的 URL 带进提示。
pub(crate) fn http_failure_from_text(text: &str) -> Option<String> {
    let rest = text.trim().split_once("HTTP error ")?.1;
    let mut parts = Vec::new();
    for word in rest.split_whitespace().take(5) {
        let clean = word.trim_end_matches([',', '.', ';', ':']);
        let plain = clean
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_');
        if clean.is_empty() || !plain {
            break;
        }
        parts.push(clean);
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}
