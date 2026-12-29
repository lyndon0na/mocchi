//! 播放取链：文件详情与画质档位选择。
//!
//! 规则：
//! - `medias[]` 是转码档列表，`is_origin` 为原画；隐藏（`is_visible: false`）
//!   与需要额外配额（`need_more_quota: true`）的档位一律不可用；
//! - **不得绕过限制**：medias 存在但全部不可用时，不能回退到下载直链，
//!   否则等于用下载链接绕过官方的播放权限；
//! - 只有 medias 缺失或为空（非视频文件、老响应）时，才用
//!   `web_content_link` / `links["application/octet-stream"]` 兜底为「原画」。
//!
//! 直链是带签名的临时 URL：不缓存、不打印；`Debug` 会隐去 URL。

use std::cmp::Reverse;
use std::collections::HashSet;
use std::fmt;

use serde::Deserialize;
use serde_json::Value;

use crate::http::HttpMethod;
use crate::{Error, PikPakClient, Result};

/// 档位不可用原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayReason {
    Hidden,
    Quota,
    NotReady,
}

impl PlayReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hidden => "hidden",
            Self::Quota => "quota",
            Self::NotReady => "not_ready",
        }
    }
}

/// 链接全空时的确定原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoLinkReason {
    ZeroByte,
    Restricted,
}

/// 文件详情里与播放相关的部分。
#[derive(Clone, Default)]
pub struct FileInfo {
    pub id: String,
    pub name: String,
    /// 官方声明的字节数；`None` = 详情没下发或值不可解析。
    /// **只有 `Some(0)` 才代表官方明确说这是空文件。**
    pub size: Option<u64>,
    /// 详情里的 `audit.status`；`None` = 详情没下发 audit。
    pub audit_status: Option<String>,
    /// 原始下载直链（可能为空：非视频或官方未下发）。
    pub web_content_link: String,
    /// `links["application/octet-stream"].url`。
    pub octet_stream: String,
    pub medias: Vec<MediaStream>,
}

/// `medias[]` 的一项。
#[derive(Clone, Default)]
pub struct MediaStream {
    pub name: String,
    pub url: String,
    pub expires_at: Option<String>,
    pub original: bool,
    pub visible: bool,
    pub need_more_quota: bool,
    pub height: Option<u32>,
    /// 官方给的档位类别：`category_origin` / `category_transcode`。
    pub category: String,
}

/// 一个可直接展示的画质档位。
#[derive(Clone)]
pub struct PlayOption {
    pub label: String,
    pub url: String,
    pub height: Option<u32>,
    pub original: bool,
    pub available: bool,
    pub reason: Option<PlayReason>,
}

impl PlayOption {
    pub fn playable(&self) -> bool {
        self.available && !self.url.trim().is_empty()
    }
}

impl FileInfo {
    pub fn is_zero_byte(&self) -> bool {
        self.size == Some(0)
    }

    /// 详情里的审核状态是否异常。空状态按未下发处理。
    pub fn audit_flagged(&self) -> Option<bool> {
        self.audit_status.as_deref().map(|status| {
            !matches!(
                status.trim().to_ascii_uppercase().as_str(),
                "" | "STATUS_OK"
            )
        })
    }

    pub fn all_links_empty(&self) -> bool {
        self.web_content_link.trim().is_empty()
            && self.octet_stream.trim().is_empty()
            && self.medias.iter().all(|media| media.url.trim().is_empty())
    }

    /// 链接全空时，官方是否已经给了「重试也没用」的确定原因。
    pub fn no_link_reason(&self) -> Option<NoLinkReason> {
        if !self.all_links_empty() {
            return None;
        }
        if self.is_zero_byte() {
            return Some(NoLinkReason::ZeroByte);
        }
        if self.audit_flagged() == Some(true) {
            return Some(NoLinkReason::Restricted);
        }
        None
    }

    /// 选出可播放的档位（原画在前，转码按清晰度降序）。
    pub fn play_options(&self) -> Vec<PlayOption> {
        let mut streams: Vec<&MediaStream> = self.medias.iter().collect();
        streams.sort_by_key(|stream| {
            let raw = self.is_raw_original(stream);
            (
                !raw,
                stream.original && !raw,
                Reverse(stream.height.unwrap_or(0)),
            )
        });
        let mut options: Vec<PlayOption> = streams
            .into_iter()
            .map(|stream| stream.to_option(self.is_raw_original(stream)))
            .collect();

        if self.medias.is_empty() {
            if let Some(url) = self.fallback_url() {
                options.push(PlayOption {
                    label: "原画".to_owned(),
                    url,
                    height: None,
                    original: true,
                    available: true,
                    reason: None,
                });
            }
        }
        options
    }

    /// 真正的原画档，而不是官方把转码流塞进 `is_origin` 的情况。
    fn is_raw_original(&self, stream: &MediaStream) -> bool {
        if !stream.original
            || !stream.visible
            || stream.need_more_quota
            || stream.url.trim().is_empty()
        {
            return false;
        }
        if stream.category.to_ascii_lowercase().contains("transcod") {
            return false;
        }
        if stream.url.to_ascii_lowercase().contains("transcod") {
            return false;
        }
        let Some(origin_path) = url_object_path(&stream.url) else {
            return true;
        };
        let octet_path = url_object_path(&self.octet_stream);
        if octet_path.as_deref() == Some(origin_path.as_str()) {
            return true;
        }
        // 同一对象路径如果也出现在非原画档里，这个“原画”其实是转码。
        !self
            .medias
            .iter()
            .filter(|other| !other.original)
            .any(|other| url_object_path(&other.url).as_deref() == Some(origin_path.as_str()))
    }

    pub fn has_playable(&self) -> bool {
        self.play_options().iter().any(PlayOption::playable)
    }

    /// 第一个可播放的直链；调用方应立即交给播放器，不要缓存或打印。
    pub fn playable_url(&self) -> Option<String> {
        self.play_options()
            .into_iter()
            .find(PlayOption::playable)
            .map(|option| option.url)
    }

    /// 选中地址加上同族 CDN 节点的候选地址。
    ///
    /// PikPak 的签名挂在对象路径上，同一份 `getFile` 返回的不同
    /// `dl-z01a-*` 节点之间可以互换 Host。候选 Host 从 `octetStream`、
    /// `webContentLink` 和所有 `medias[]` 里收集，再把选中 URL 的 Host
    /// 换掉；只接受 `dl-*.<同一根域>`，避免改到下载站或别的域。返回的
    /// 第一个始终是 `selected`。
    pub fn stream_candidates(&self, selected: &str) -> Vec<String> {
        let selected = selected.trim();
        if selected.is_empty() {
            return Vec::new();
        }
        let Some(selected_host) = url_host(selected) else {
            return vec![selected.to_owned()];
        };
        let Some((family, root)) = cdn_sibling(selected_host) else {
            return vec![selected.to_owned()];
        };
        let mut hosts = Vec::new();
        let mut seen = HashSet::new();
        let mut add = |url: &str| {
            let url = url.trim();
            let Some(host) = url_host(url) else {
                return;
            };
            if cdn_sibling(host) != Some((family, root)) {
                return;
            }
            if seen.insert(host.to_ascii_lowercase()) {
                hosts.push(host.to_owned());
            }
        };
        add(selected);
        add(&self.web_content_link);
        add(&self.octet_stream);
        for media in &self.medias {
            add(&media.url);
        }
        let mut candidates = Vec::with_capacity(hosts.len());
        for host in hosts {
            if host.eq_ignore_ascii_case(selected_host) {
                candidates.push(selected.to_owned());
            } else if let Some(url) = replace_host(selected, &host) {
                candidates.push(url);
            }
        }
        if candidates.is_empty() {
            candidates.push(selected.to_owned());
        }
        candidates
    }

    fn fallback_url(&self) -> Option<String> {
        [&self.web_content_link, &self.octet_stream]
            .into_iter()
            .map(|url| url.trim())
            .find(|url| !url.is_empty())
            .map(str::to_owned)
    }
}

impl MediaStream {
    fn to_option(&self, raw_original: bool) -> PlayOption {
        let reason = if self.need_more_quota {
            Some(PlayReason::Quota)
        } else if !self.visible {
            Some(PlayReason::Hidden)
        } else if self.url.trim().is_empty() {
            Some(PlayReason::NotReady)
        } else {
            None
        };
        let label = if raw_original {
            "原画".to_owned()
        } else if self.name.trim().is_empty() {
            "转码".to_owned()
        } else {
            self.name.trim().to_owned()
        };
        PlayOption {
            label,
            url: self.url.clone(),
            height: self.height,
            original: raw_original,
            available: reason.is_none(),
            reason,
        }
    }
}

impl PikPakClient {
    /// 取一个文件的详情（直链 + medias 列表）。
    pub fn file_detail(&self, id: &str) -> Result<FileInfo> {
        let id = id.trim();
        if id.is_empty() {
            return Err(Error::InvalidInput("文件 id 为空".to_owned()));
        }
        let payload: Value =
            self.request_json(HttpMethod::Get, &self.config().file_url(id), None)?;
        let dto: FileDto = serde_json::from_value(payload)
            .map_err(|error| Error::ApiChanged(format!("文件详情无法解析：{error}")))?;
        let mut info = dto.into_info();
        if info.id.trim().is_empty() {
            info.id = id.to_owned();
        }
        Ok(info)
    }
}

#[derive(Deserialize)]
struct FileDto {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default, deserialize_with = "optional_u64")]
    size: Option<u64>,
    #[serde(default)]
    audit: Option<AuditDto>,
    #[serde(default)]
    web_content_link: String,
    #[serde(default)]
    links: Option<LinksDto>,
    #[serde(default)]
    medias: Vec<MediaDto>,
}

#[derive(Deserialize)]
struct AuditDto {
    #[serde(default)]
    status: String,
}

#[derive(Deserialize)]
struct LinksDto {
    #[serde(default, rename = "application/octet-stream")]
    octet_stream: Option<LinkDto>,
}

#[derive(Deserialize)]
struct LinkDto {
    #[serde(default)]
    url: String,
    #[serde(default)]
    expire: Option<String>,
}

#[derive(Deserialize)]
struct MediaDto {
    #[serde(default)]
    media_name: String,
    #[serde(default)]
    is_origin: bool,
    #[serde(default = "default_visible")]
    is_visible: bool,
    #[serde(default)]
    need_more_quota: bool,
    #[serde(default)]
    link: Option<LinkDto>,
    #[serde(default)]
    category: String,
    #[serde(default)]
    video: Option<VideoDto>,
}

fn default_visible() -> bool {
    true
}

#[derive(Deserialize)]
struct VideoDto {
    #[serde(default, deserialize_with = "optional_u32")]
    height: Option<u32>,
}

impl FileDto {
    fn into_info(self) -> FileInfo {
        let octet_stream = self
            .links
            .and_then(|links| links.octet_stream)
            .map(|link| link.url.trim().to_owned())
            .unwrap_or_default();
        let audit_status = self.audit.and_then(|audit| {
            let status = audit.status.trim();
            (!status.is_empty()).then(|| status.to_owned())
        });
        let medias = self
            .medias
            .into_iter()
            .map(|media| {
                let url = media
                    .link
                    .as_ref()
                    .map(|link| link.url.trim().to_owned())
                    .unwrap_or_default();
                let expires_at = media
                    .link
                    .as_ref()
                    .and_then(|link| link.expire.as_deref())
                    .map(str::trim)
                    .filter(|expire| !expire.is_empty())
                    .map(str::to_owned);
                MediaStream {
                    name: media.media_name.clone(),
                    url,
                    expires_at,
                    original: media.is_origin,
                    visible: media.is_visible,
                    need_more_quota: media.need_more_quota,
                    height: media
                        .video
                        .and_then(|video| video.height)
                        .filter(|height| *height > 0)
                        .or_else(|| height_from_label(&media.media_name)),
                    category: media.category,
                }
            })
            .collect();
        FileInfo {
            id: self.id,
            name: self.name,
            size: self.size,
            audit_status,
            web_content_link: self.web_content_link,
            octet_stream,
            medias,
        }
    }
}

/// 数字 / 字符串都收的可选无符号整数；缺失、`null`、空串、非法值 → `None`。
fn optional_u64<'de, D>(deserializer: D) -> std::result::Result<Option<u64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(match value {
        Value::Number(number) => number.as_u64(),
        Value::String(text) => text.trim().parse::<u64>().ok(),
        _ => None,
    })
}

fn optional_u32<'de, D>(deserializer: D) -> std::result::Result<Option<u32>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(match value {
        Value::Number(number) => number
            .as_u64()
            .and_then(|height| u32::try_from(height).ok()),
        Value::String(text) => text.trim().parse::<u32>().ok(),
        _ => None,
    })
}

fn height_from_label(name: &str) -> Option<u32> {
    let label = name.trim().to_ascii_lowercase();
    if label == "4k" {
        return Some(2160);
    }
    let digits: String = label.chars().take_while(|ch| ch.is_ascii_digit()).collect();
    digits.parse::<u32>().ok().filter(|height| *height > 0)
}

impl fmt::Debug for FileInfo {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FileInfo")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("size", &self.size)
            .field("audit_status", &self.audit_status)
            .field("web_content_link", &redacted(&self.web_content_link))
            .field("octet_stream", &redacted(&self.octet_stream))
            .field("medias", &self.medias)
            .finish()
    }
}

impl fmt::Debug for MediaStream {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MediaStream")
            .field("name", &self.name)
            .field("url", &redacted(&self.url))
            .field("expires_at", &self.expires_at)
            .field("original", &self.original)
            .field("visible", &self.visible)
            .field("need_more_quota", &self.need_more_quota)
            .field("height", &self.height)
            .field("category", &self.category)
            .finish()
    }
}

impl fmt::Debug for PlayOption {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PlayOption")
            .field("label", &self.label)
            .field("url", &redacted(&self.url))
            .field("height", &self.height)
            .field("original", &self.original)
            .field("available", &self.available)
            .field("reason", &self.reason)
            .finish()
    }
}

fn redacted(value: &str) -> &'static str {
    if value.trim().is_empty() {
        "<empty>"
    } else {
        "<redacted>"
    }
}

/// URL 里从路径开始的部分（不含查询串），用来识别“原画”是否只是转码的别名。
fn url_object_path(url: &str) -> Option<String> {
    let url = url.trim();
    let scheme_end = url.find("://")?;
    let rest = &url[scheme_end + 3..];
    let path_start = rest.find('/')?;
    let path = &rest[path_start..];
    Some(path.split('?').next().unwrap_or(path).to_owned())
}

/// URL 的主机名（去掉 userinfo 和端口）。
fn url_host(url: &str) -> Option<&str> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split('/').next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let host = host.split(':').next().unwrap_or(host);
    (!host.is_empty()).then_some(host)
}

/// `dl-<family>-<number>.<root>` 的家族与根域；只有同族节点能互换。
fn cdn_sibling(host: &str) -> Option<(&str, &str)> {
    let (edge, root) = host.split_once('.')?;
    let rest = edge.strip_prefix("dl-")?;
    let (family, number) = rest.rsplit_once('-')?;
    (!family.is_empty() && !number.is_empty()).then_some((family, root))
}

fn replace_host(url: &str, host: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let (_, tail) = rest.split_once('/')?;
    Some(format!("{scheme}://{host}/{tail}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, TokenPair};
    use httpmock::prelude::*;
    use serde_json::json;

    fn info(json: &str) -> FileInfo {
        let dto: FileDto = serde_json::from_str(json).unwrap_or_else(|error| panic!("{error}"));
        dto.into_info()
    }

    const MIXED: &str = r#"{
        "id": "f1", "name": "movie.mkv",
        "web_content_link": "https://download.invalid/slow",
        "links": {"application/octet-stream": {"url": "https://download.invalid/octet"}},
        "medias": [
            {"media_name": "720P", "is_visible": true, "link": {"url": "https://media.invalid/720"}},
            {"media_name": "1080P", "is_origin": true, "is_visible": true,
             "link": {"url": "https://media.invalid/original?expire=1", "expire": "2030-01-01T00:00:00+08:00"}},
            {"media_name": "Hidden", "is_visible": false, "link": {"url": "https://media.invalid/hidden"}},
            {"media_name": "2160P", "is_visible": true, "need_more_quota": true, "link": {"url": "https://media.invalid/2160"}},
            {"media_name": "480P", "is_visible": true, "link": {"url": ""}}
        ]
    }"#;

    #[test]
    fn stream_candidates_pick_sibling_hosts_of_the_same_object() {
        let detail = info(
            r#"{
                "id": "f1", "name": "a.mkv",
                "web_content_link": "https://dl-z01a-0002.example/a.mkv?sign=1",
                "links": {"application/octet-stream": {"url": "https://dl-z01a-0003.example/a.mkv?sign=1"}},
                "medias": [
                    {"media_name": "1080P", "is_origin": true, "is_visible": true,
                     "link": {"url": "https://dl-z01a-0001.example/a.mkv?sign=1"}},
                    {"media_name": "720P", "is_visible": true,
                     "link": {"url": "https://dl-z01a-0004.example/b.mkv?sign=2"}},
                    {"media_name": "480P", "is_visible": true,
                     "link": {"url": "https://dl-a10b-0001.example/c.mkv?sign=3"}}
                ]
            }"#,
        );
        let selected = "https://dl-z01a-0001.example/a.mkv?sign=1";
        let candidates = detail.stream_candidates(selected);
        assert_eq!(candidates.len(), 4);
        assert_eq!(candidates[0], selected);
        assert!(candidates.contains(&"https://dl-z01a-0002.example/a.mkv?sign=1".to_owned()));
        assert!(candidates.contains(&"https://dl-z01a-0003.example/a.mkv?sign=1".to_owned()));
        // Host 可以从别的转码档里收集，路径仍用选中的对象。
        assert!(candidates.contains(&"https://dl-z01a-0004.example/a.mkv?sign=1".to_owned()));
        // 不同 family 的节点签名不通用，不能进候选池。
        assert!(!candidates.iter().any(|url| url.contains("dl-a10b-0001")));
    }

    #[test]
    fn original_comes_first_then_transcodes_by_height() {
        let options = info(MIXED).play_options();
        assert_eq!(options.len(), 5);
        assert_eq!(options[0].label, "原画");
        assert!(options[0].original);
        assert_eq!(
            options[1..]
                .iter()
                .map(|option| option.label.as_str())
                .collect::<Vec<_>>(),
            vec!["2160P", "720P", "480P", "Hidden"]
        );
        assert_eq!(options[1].reason, Some(PlayReason::Quota));
        assert!(!options[1].available);
        assert!(options[2].playable());
        assert_eq!(options[3].reason, Some(PlayReason::NotReady));
        assert_eq!(options[4].reason, Some(PlayReason::Hidden));
    }

    #[test]
    fn a_transcode_marked_as_origin_does_not_outrank_real_transcodes() {
        let info = info(
            r#"{
                "links": {"application/octet-stream": {"url": "https://download.invalid/raw"}},
                "medias": [
                    {"media_name": "Original", "is_origin": true, "category": "category_transcode",
                     "link": {"url": "https://transcoded.invalid/1080"}},
                    {"media_name": "720P", "video": {"height": 720},
                     "link": {"url": "https://media.invalid/720"}}
                ]
            }"#,
        );
        let options = info.play_options();
        assert_eq!(options[0].label, "720P");
        assert_eq!(options[1].label, "Original");
    }

    #[test]
    fn an_origin_sharing_the_octet_path_is_still_raw() {
        let info = info(
            r#"{
                "links": {"application/octet-stream": {"url": "https://download.invalid/file?sign=2"}},
                "medias": [
                    {"media_name": "1080P", "video": {"height": 1080},
                     "link": {"url": "https://media.invalid/1080"}},
                    {"media_name": "Original", "is_origin": true,
                     "link": {"url": "https://download.invalid/file?sign=1"}}
                ]
            }"#,
        );
        let options = info.play_options();
        assert_eq!(options[0].label, "原画");
        assert_eq!(options[0].url, "https://download.invalid/file?sign=1");
    }

    #[test]
    fn an_origin_reusing_a_transcode_path_is_not_raw() {
        let info = info(
            r#"{
                "medias": [
                    {"media_name": "Original", "is_origin": true,
                     "link": {"url": "https://media.invalid/v/1080?sign=1"}},
                    {"media_name": "1080P", "video": {"height": 1080},
                     "link": {"url": "https://media.invalid/v/1080?sign=2"}},
                    {"media_name": "720P", "video": {"height": 720},
                     "link": {"url": "https://media.invalid/v/720"}}
                ]
            }"#,
        );
        let options = info.play_options();
        assert_eq!(options[0].label, "1080P");
        assert_eq!(options[1].label, "720P");
        assert_eq!(options[2].label, "Original");
    }

    #[test]
    fn restricted_media_never_falls_back_to_download_link() {
        let info = info(
            r#"{"name": "x", "web_content_link": "https://download.invalid/file",
                "medias": [{"is_origin": true, "is_visible": false, "link": {"url": "https://media.invalid/original"}}]}"#,
        );
        let options = info.play_options();
        assert_eq!(options.len(), 1);
        assert!(!options[0].available);
        assert!(
            options[0].url.starts_with("https://media.invalid"),
            "不得替换成下载直链"
        );
        assert!(!info.has_playable());
        assert_eq!(info.playable_url(), None);
    }

    #[test]
    fn legacy_response_without_medias_uses_download_link() {
        let info =
            info(r#"{"name": "a.mp3", "web_content_link": "https://download.invalid/file"}"#);
        let options = info.play_options();
        assert_eq!(options.len(), 1);
        assert!(options[0].original && options[0].playable());
        assert_eq!(options[0].url, "https://download.invalid/file");
    }

    #[test]
    fn empty_web_content_link_falls_through_to_octet_stream() {
        let info = info(
            r#"{"name": "a.mp3", "web_content_link": "  ",
                "links": {"application/octet-stream": {"url": "https://download.invalid/fallback"}}}"#,
        );
        assert_eq!(
            info.play_options()[0].url,
            "https://download.invalid/fallback"
        );
    }

    #[test]
    fn height_parses_from_metadata_only_and_label_is_readable() {
        let with_meta = info(
            r#"{"medias": [{"media_name": "2160P", "video": {"height": 1440}, "link": {"url": "u1"}}]}"#,
        );
        assert_eq!(with_meta.play_options()[0].height, Some(1440));
        let from_label = info(
            r#"{"medias": [
                {"media_name": "1080P", "link": {"url": "u1"}},
                {"media_name": "4K", "link": {"url": "u2"}},
                {"media_name": "", "link": {"url": "u3"}}
            ]}"#,
        );
        let options = from_label.play_options();
        assert_eq!(
            options
                .iter()
                .map(|option| (option.label.as_str(), option.height))
                .collect::<Vec<_>>(),
            vec![("4K", Some(2160)), ("1080P", Some(1080)), ("转码", None)]
        );
        let unnamed = info(r#"{"medias": [{"link": {"url": "u"}}]}"#);
        assert_eq!(unnamed.play_options()[0].label, "转码");
        assert!(unnamed.play_options()[0].playable());
        let string_height =
            info(r#"{"medias": [{"video": {"height": "720"}, "link": {"url": "u"}}]}"#);
        assert_eq!(string_height.play_options()[0].height, Some(720));
    }

    #[test]
    fn detail_size_only_counts_when_official_says_zero() {
        let cases = [
            (r#"{"size":"0"}"#, Some(0)),
            (r#"{"size":0}"#, Some(0)),
            (r#"{"size":"123"}"#, Some(123)),
            (r#"{"size":123}"#, Some(123)),
            (r#"{"name":"x"}"#, None),
            (r#"{"size":null}"#, None),
            (r#"{"size":""}"#, None),
            (r#"{"size":"abc"}"#, None),
            (r#"{"size":-1}"#, None),
        ];
        for (json, expected) in cases {
            assert_eq!(info(json).size, expected, "输入 {json}");
        }
        assert!(info(r#"{"size":"0"}"#).is_zero_byte());
        assert!(!info(r#"{"name":"x"}"#).is_zero_byte());
    }

    #[test]
    fn no_link_reason_prefers_zero_byte_over_restricted() {
        use NoLinkReason::*;
        assert_eq!(
            info(r#"{"size":0,"web_content_link":"https://download.invalid/x"}"#).no_link_reason(),
            None,
            "有链接就不算无链接"
        );
        assert_eq!(
            info(r#"{"size":"0","web_content_link":"","medias":[{"link":{"url":" "}}]}"#)
                .no_link_reason(),
            Some(ZeroByte)
        );
        assert_eq!(
            info(r#"{"audit":{"status":"STATUS_BANNED"},"web_content_link":""}"#).no_link_reason(),
            Some(Restricted)
        );
        assert_eq!(
            info(r#"{"size":0,"audit":{"status":"STATUS_BANNED"},"web_content_link":""}"#)
                .no_link_reason(),
            Some(ZeroByte),
            "0 字节优先于审核标记"
        );
        assert_eq!(
            info(r#"{"audit":{"status":"status_ok"},"web_content_link":""}"#).no_link_reason(),
            None
        );
    }

    #[test]
    fn debug_redacts_signed_urls() {
        let text = format!("{:?}", info(MIXED));
        assert!(!text.contains("media.invalid"), "{text}");
        assert!(!text.contains("download.invalid"), "{text}");
        assert!(text.contains("<redacted>"));
    }

    fn config(server: &MockServer) -> Config {
        Config {
            auth_base: server.base_url(),
            drive_base: server.base_url(),
            client_id: "client".to_owned(),
            client_version: "2.0.0".to_owned(),
            package_name: "mypikpak.com".to_owned(),
            user_agent: "mocchi-pikpak-test".to_owned(),
        }
    }

    fn client(server: &MockServer) -> PikPakClient {
        PikPakClient::from_tokens(
            config(server),
            "device",
            "user-1",
            TokenPair {
                access_token: "access".to_owned(),
                refresh_token: "refresh".to_owned(),
                expires_at: crate::now_secs() + 3600,
            },
        )
        .expect("测试客户端")
    }

    #[test]
    fn file_detail_uses_bearer_and_captcha() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(POST)
                .path("/v1/shield/captcha/init")
                .json_body_includes(
                    json!({
                        "action": "GET:/drive/v1/files/f1",
                        "client_id": "client",
                        "device_id": "device",
                        "meta": {"user_id": "user-1"}
                    })
                    .to_string(),
                );
            then.status(200).json_body(json!({
                "captcha_token": "cap-file",
                "expires_in": 3600
            }));
        });
        let detail = server.mock(|when, then| {
            when.method(GET)
                .path("/drive/v1/files/f1")
                .header("authorization", "Bearer access")
                .header("x-captcha-token", "cap-file");
            then.status(200).json_body(json!({
                "id": "f1",
                "name": "movie.mkv",
                "size": "1024",
                "medias": [{
                    "media_name": "1080P",
                    "is_origin": true,
                    "link": {"url": "https://media.invalid/v"}
                }]
            }));
        });

        let info = client(&server).file_detail(" f1 ").expect("取详情");
        detail.assert();
        assert_eq!(info.id, "f1");
        assert_eq!(info.size, Some(1024));
        assert_eq!(
            info.playable_url().as_deref(),
            Some("https://media.invalid/v")
        );
    }

    #[test]
    fn empty_file_id_is_rejected_without_network() {
        let error = client(&MockServer::start())
            .file_detail(" ")
            .expect_err("空 id 应报错");
        assert!(matches!(error, Error::InvalidInput(_)));
    }
}
