//! 基于 QtWebEngine 的通用无头 WebView 嗅探。
//!
//! Kazumi 插件和 Animeko `web-selector` 等流媒体源在静态 HTTP 解析不到播放
//! 地址时，由后台解析线程调用这里；C++ 嗅探器在 GUI 线程加载播放页、执行
//! 通用脚本 hook 并拦截媒体请求，阻塞等待最终直链。

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};

use serde::Deserialize;
use url::Url;

const SNIFF_TIMEOUT_MS: c_int = 15_000;

extern "C" {
    fn ani_stream_webview_initialize();
    fn ani_stream_webview_sniff(
        page_url: *const c_char,
        headers_json: *const c_char,
        timeout_ms: c_int,
    ) -> *mut c_char;
    fn ani_stream_webview_free(text: *mut c_char);
}

/// 在创建 `QGuiApplication` 之前调用一次，初始化 WebEngine 运行环境。
pub fn initialize() {
    unsafe { ani_stream_webview_initialize() };
}

#[derive(Debug)]
pub enum SniffError {
    /// 嗅探环境不可用（未初始化、无事件循环等），调用方应回退到静态解析错误。
    Unavailable,
    /// 嗅探已执行但没有找到可播放的视频地址。
    Failed(String),
}

#[derive(Deserialize)]
struct SniffResponse {
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    url: String,
    #[serde(default)]
    headers: Vec<(String, String)>,
    #[serde(default)]
    error: String,
    #[serde(default)]
    unavailable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SniffTarget {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

pub fn sniff(page_url: &str, headers: &[(String, String)]) -> Result<SniffTarget, SniffError> {
    let url = CString::new(page_url)
        .map_err(|_| SniffError::Unavailable)?;
    let headers_json = serde_json::to_string(headers)
        .map_err(|_| SniffError::Unavailable)?;
    let headers_json = CString::new(headers_json)
        .map_err(|_| SniffError::Unavailable)?;
    let raw = unsafe {
        ani_stream_webview_sniff(url.as_ptr(), headers_json.as_ptr(), SNIFF_TIMEOUT_MS)
    };
    if raw.is_null() {
        return Err(SniffError::Unavailable);
    }
    let text = unsafe { CStr::from_ptr(raw) }.to_string_lossy().into_owned();
    unsafe { ani_stream_webview_free(raw) };
    let response: SniffResponse = serde_json::from_str(&text)
        .map_err(|error| SniffError::Failed(format!("WebView 嗅探结果无效：{error}")))?;
    if response.ok {
        let url = response.url.trim().to_owned();
        let parsed = Url::parse(&url)
            .map_err(|_| SniffError::Failed("WebView 嗅探返回了无效的视频地址".to_owned()))?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return Err(SniffError::Failed(
                "WebView 嗅探返回了无效的视频地址".to_owned(),
            ));
        }
        return Ok(SniffTarget {
            url,
            headers: response.headers,
        });
    }
    let message = response.error.trim();
    let message = if message.is_empty() {
        "WebView 嗅探没有找到视频地址"
    } else {
        message
    };
    if response.unavailable {
        Err(SniffError::Unavailable)
    } else {
        Err(SniffError::Failed(message.to_owned()))
    }
}
