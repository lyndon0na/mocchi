//! 流媒体候选在搜索结果、播放链路与持久化之间传递的共享类型。
//!
//! 流媒体候选复用 [`Release`] 的展示字段（title / group / resolution / languages），
//! 真正的解析信息放在 `Release::stream` 里，并通过 `torrent_url` 中的
//! `anistream:` URI 传给播放器——这样现有 QML 的
//! `openRelease(infohash, torrent_url, ...)` 调用不需要改签名。

use serde::{Deserialize, Serialize};

use crate::{Release, SourceError};

pub const STREAM_URI_PREFIX: &str = "anistream:v1:";

/// 一条流媒体候选。播放前由 provider 用 `token` 换取真正可播的直链。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct StreamRelease {
    /// 资源源的本地稳定 key：`kz:<plugin-id>` 或 `sub:<subscription-id>:<source-id>`。
    #[serde(default)]
    pub source_ref: String,
    /// 流媒体解析工厂：`kazumi`、`json-api` 或 `web-selector`。
    #[serde(default)]
    pub factory_id: String,
    /// provider 自己定义的不透明解析信息（条目 / 剧集 / 线路等）。
    #[serde(default)]
    pub token: serde_json::Value,
    /// 线路名称（用于展示与排序）。
    #[serde(default)]
    pub channel: String,
    /// 来源图标地址；为空时界面显示占位图。
    #[serde(default)]
    pub icon_url: String,
    /// 来源站点的本番剧详情页；用于在界面上点击来源标题打开原站页面。
    /// 拿不到番剧页时可回退到站点首页，两种都不可用则为空。
    #[serde(default)]
    pub subject_url: String,
    #[serde(default)]
    pub resolution: String,
    /// 字幕语言标签，例如 `CHS`。
    #[serde(default)]
    pub languages: Vec<String>,
    /// 候选阶段已经拿到的直链；为空表示播放前需要 resolve。
    #[serde(default)]
    pub url: String,
    /// 候选阶段已经拿到的请求头；通常为空。
    #[serde(default)]
    pub headers: Vec<(String, String)>,
}

/// 播放前解析出来的直链与请求头。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct StreamTarget {
    pub url: String,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
}

/// 静态播放页解析与无头 WebView 嗅探共用的入口页与请求头。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackPageRequest {
    pub page_url: String,
    pub headers: Vec<(String, String)>,
}

/// 按名称不区分大小写地覆盖或追加请求头，并丢弃空值、控制字符与非法名称。
pub fn upsert_header(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    let name = name.trim();
    let value = value.trim();
    let valid_name = !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte > 0x20 && byte < 0x7f && byte != b':');
    let valid_value = !value.is_empty() && !value.chars().any(char::is_control);
    if !valid_name || !valid_value {
        return;
    }
    if let Some((_, existing)) = headers
        .iter_mut()
        .find(|(existing, _)| existing.eq_ignore_ascii_case(name))
    {
        *existing = value.to_owned();
    } else {
        headers.push((name.to_owned(), value.to_owned()));
    }
}

/// 依次合并另一组请求头，后者覆盖前者。
pub fn merge_headers(headers: &mut Vec<(String, String)>, extra: &[(String, String)]) {
    for (name, value) in extra {
        upsert_header(headers, name, value);
    }
}

pub fn is_stream_uri(value: &str) -> bool {
    value.trim().starts_with(STREAM_URI_PREFIX)
}

pub fn encode_stream_uri(stream: &StreamRelease) -> String {
    let json = serde_json::to_vec(stream).unwrap_or_default();
    let mut out = String::with_capacity(STREAM_URI_PREFIX.len() + json.len() * 2);
    out.push_str(STREAM_URI_PREFIX);
    for byte in json {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub fn decode_stream_uri(uri: &str) -> Option<StreamRelease> {
    let hex = uri.trim().strip_prefix(STREAM_URI_PREFIX)?;
    if hex.len() % 2 != 0 {
        return None;
    }
    let raw = hex.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len() / 2);
    for pair in raw.as_chunks::<2>().0 {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        bytes.push((hi * 16 + lo) as u8);
    }
    serde_json::from_slice(&bytes).ok()
}

/// 把流媒体候选包成 [`Release`]。
pub fn stream_release(
    source_name: &str,
    title: &str,
    episode: Option<u32>,
    channel: &str,
    stream: StreamRelease,
) -> Release {
    let uri = encode_stream_uri(&stream);
    Release {
        title: title.to_owned(),
        source: source_name.to_owned(),
        group: channel.to_owned(),
        resolution: stream.resolution.clone(),
        languages: stream.languages.clone(),
        episode,
        episode_key: episode
            .map(|episode| episode.to_string())
            .unwrap_or_default(),
        torrent_url: uri,
        stream: Some(stream),
        ..Release::default()
    }
}

/// 播放前解析流媒体候选：有直链就直接用，否则按 factory 分发。
pub fn resolve_stream(
    factory_id: &str,
    arguments: &serde_json::Value,
    stream: &StreamRelease,
) -> Result<StreamTarget, SourceError> {
    if !stream.url.trim().is_empty() {
        return Ok(StreamTarget {
            url: stream.url.clone(),
            headers: stream.headers.clone(),
        });
    }
    match factory_id {
        "kazumi" => crate::kazumi::resolve_stream(arguments, stream),
        "json-api" => crate::jsonapi::resolve_stream(arguments, stream),
        "web-selector" => crate::webselector::resolve_stream(arguments, stream),
        other => Err(SourceError::Parse(format!("不支持的流媒体源类型：{other}"))),
    }
}

/// 提取静态播放页请求；需要 WebView 兜底的工厂共用同一入口。
pub fn playback_page_request(
    factory_id: &str,
    arguments: &serde_json::Value,
    stream: &StreamRelease,
) -> Result<PlaybackPageRequest, SourceError> {
    match factory_id {
        "kazumi" => crate::kazumi::playback_page_request(arguments, stream),
        "web-selector" => crate::webselector::playback_page_request(arguments, stream),
        other => Err(SourceError::Parse(format!("不支持的流媒体页类型：{other}"))),
    }
}
