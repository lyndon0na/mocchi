//! 磁力资源列表与秒传。
//!
//! `POST /drive/v1/resource/list` 让服务端解析磁力链接并返回文件清单；
//! 带 GCID 的文件可以用 `POST /drive/v1/files` 直接秒传，不必先跑完整的
//! 云下载任务。端点与请求形状照官方 Web 客户端的实际请求。

use serde_json::{json, Value};

use crate::http::HttpMethod;
use crate::{Error, PikPakClient, Result};

mod magnet;

pub use magnet::{MagnetFile, MagnetListing};

pub(crate) use magnet::parse_magnet_listing;

/// 单个磁链最多接受的文件数。
pub const MAX_MAGNET_FILES: usize = 10_000;
/// 目录嵌套上限，防止异常响应把递归打穿。
pub(crate) const MAX_MAGNET_DEPTH: usize = 64;
/// 官方按 UTF-8 字节计算的文件名上限。
pub const MAX_NAME_BYTES: usize = 255;

/// 秒传结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstantSave {
    /// 云端已有同样内容，条目已经直接建好。
    Saved {
        /// 官方响应里的文件 id；极少数响应只给成功状态，此时为 `None`。
        file_id: Option<String>,
    },
    /// 内容不在云端缓存里，秒传不可用；只能改走普通云下载。
    Unavailable,
}

impl InstantSave {
    pub fn file_id(&self) -> Option<&str> {
        match self {
            Self::Saved { file_id } => file_id.as_deref(),
            Self::Unavailable => None,
        }
    }

    pub fn is_saved(&self) -> bool {
        matches!(self, Self::Saved { .. })
    }
}

impl PikPakClient {
    /// 解析磁力链接里的文件清单。
    ///
    /// 接受标准磁力链接或 40 位十六进制 BTIH；HTTP / ed2k 不在这里解析。
    pub fn list_magnet_resources(&self, link: &str) -> Result<MagnetListing> {
        let link = normalize_magnet(link)?;
        let body = json!({ "page_size": 2000, "urls": link });
        let payload: Value = self.request_json(
            HttpMethod::Post,
            &self.config().resource_list_url(),
            Some(&body),
        )?;
        parse_magnet_listing(&payload, &link)
    }

    /// 把一个已解析的文件秒传到 `parent_id` 下（空串 = 根目录）。
    ///
    /// 响应里若没有直接建好文件，官方可能已经插入了一个等待上传的空壳；
    /// 这里尽力把它移入回收站，避免文件列表里留下永远不动的条目。
    pub fn instant_save_file(&self, parent_id: &str, file: &MagnetFile) -> Result<InstantSave> {
        let Some(gcid) = file
            .gcid
            .as_deref()
            .map(str::trim)
            .filter(|hash| !hash.is_empty())
        else {
            return Ok(InstantSave::Unavailable);
        };
        let name = sanitize_drive_name(&file.name, "未命名文件");
        let body = instant_save_body(parent_id, &name, file.size, gcid);
        let payload: Value =
            self.request_json(HttpMethod::Post, &self.config().files_url(), Some(&body))?;
        match check_instant_save(&payload) {
            InstantSaveCheck::Saved(file_id) => Ok(InstantSave::Saved { file_id }),
            InstantSaveCheck::Unavailable => {
                if let Some(id) = payload
                    .get("file")
                    .and_then(|file| file.get("id"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                {
                    // 清理失败不影响「不可秒传」这个结论。
                    let trash = json!({ "ids": [id] });
                    let _ = self.request_no_response(
                        HttpMethod::Post,
                        &self.config().file_action_url("batchTrash"),
                        Some(&trash),
                    );
                }
                Ok(InstantSave::Unavailable)
            }
        }
    }
}

/// 单行输入转成可提交的磁力链接：纯 BTIH 补全，其余仅去首尾空白。
pub fn normalize_magnet(link: &str) -> Result<String> {
    let link = link.trim();
    if link.is_empty() {
        return Err(Error::InvalidInput("磁力链接为空".to_owned()));
    }
    if link.len() == 40 && link.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Ok(format!("magnet:?xt=urn:btih:{}", link.to_ascii_lowercase()));
    }
    let lower = link.to_ascii_lowercase();
    let Some(query) = lower.strip_prefix("magnet:?") else {
        return Err(Error::InvalidInput("不是可解析的磁力链接".to_owned()));
    };
    if !query.split('&').any(|part| part.starts_with("xt=urn:bt")) {
        return Err(Error::InvalidInput("不是可解析的磁力链接".to_owned()));
    }
    Ok(link.to_owned())
}

/// 秒传请求体。hash 必须大写，size 是字符串。
fn instant_save_body(parent_id: &str, name: &str, size: u64, gcid: &str) -> Value {
    json!({
        "hash": gcid.trim().to_ascii_uppercase(),
        "name": name,
        "size": size.to_string(),
        "kind": "drive#file",
        "parent_id": parent_id.trim(),
        "upload_type": "UPLOAD_TYPE_RESUMABLE",
        "folder_type": "NORMAL",
        "objProvider": { "provider": "UPLOAD_TYPE_UNKNOWN" }
    })
}

enum InstantSaveCheck {
    Saved(Option<String>),
    Unavailable,
}

/// 响应是否表示「内容已在云端，文件直接建好」。
///
/// 官方若给回 `resumable` 票据，说明它准备让你上传，内容其实没缓存；
/// 票据阶段是 PENDING / RUNNING 之类时同样不能当作成功。
fn check_instant_save(payload: &Value) -> InstantSaveCheck {
    let file = payload.get("file").filter(|value| value.is_object());
    let upload_type = payload
        .get("upload_type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_uppercase();
    let phase = file
        .and_then(|file| file.get("phase"))
        .or_else(|| payload.get("phase"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_uppercase();
    let has_resumable = payload
        .get("resumable")
        .is_some_and(|value| value.is_object());
    let pending = ["PENDING", "RUNNING", "PAUSED", "QUEUED", "PROCESSING"]
        .iter()
        .any(|word| phase.contains(word));
    let failed = ["FAILED", "ERROR", "CANCELLED", "CANCELED", "ABORTED"]
        .iter()
        .any(|word| phase.contains(word));
    let file_id = file
        .and_then(|file| file.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    let has_file_id = file_id.is_some();

    let saved = !has_resumable
        && !pending
        && !failed
        && (upload_type == "UPLOAD_TYPE_UNKNOWN"
            || phase == "PHASE_TYPE_COMPLETE"
            || (file.is_some() && has_file_id));
    if saved {
        InstantSaveCheck::Saved(file_id)
    } else {
        InstantSaveCheck::Unavailable
    }
}

/// 清掉云盘不允许出现在名字里的字符，并按 UTF-8 字节截断。
pub fn sanitize_drive_name(raw: &str, fallback: &str) -> String {
    fn clean(value: &str) -> String {
        value
            .chars()
            .filter(|ch| {
                !ch.is_control()
                    && !matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            })
            .collect::<String>()
            .trim()
            .trim_end_matches('.')
            .trim()
            .to_owned()
    }
    let mut name = clean(raw);
    if name.is_empty() {
        name = clean(fallback);
    }
    if name.is_empty() {
        name = "未命名".to_owned();
    }
    if name.len() > MAX_NAME_BYTES {
        let mut boundary = MAX_NAME_BYTES;
        while boundary > 0 && !name.is_char_boundary(boundary) {
            boundary -= 1;
        }
        name = name[..boundary].trim_end().to_owned();
        if name.is_empty() {
            name = "未命名".to_owned();
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, TokenPair};
    use httpmock::prelude::*;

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
    fn normalize_accepts_magnet_and_hex_btih() {
        let hash = "0123456789ABCDEF0123456789ABCDEF01234567";
        assert_eq!(
            normalize_magnet(hash).expect("infohash"),
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"
        );
        let magnet = "magnet:?xt=urn:btih:abc&dn=test";
        assert_eq!(normalize_magnet(magnet).expect("magnet"), magnet);
        assert!(normalize_magnet("https://example.invalid/a.torrent").is_err());
        assert!(normalize_magnet(" ").is_err());
    }

    #[test]
    fn instant_save_body_matches_the_official_shape() {
        let body = instant_save_body(" parent ", "电影.mkv", 1024, "abc");
        assert_eq!(body["hash"], "ABC");
        assert_eq!(body["name"], "电影.mkv");
        assert_eq!(body["size"], "1024");
        assert_eq!(body["kind"], "drive#file");
        assert_eq!(body["parent_id"], "parent");
        assert_eq!(body["upload_type"], "UPLOAD_TYPE_RESUMABLE");
        assert_eq!(body["folder_type"], "NORMAL");
        assert_eq!(body["objProvider"]["provider"], "UPLOAD_TYPE_UNKNOWN");
    }

    #[test]
    fn instant_success_detection_matches_observed_responses() {
        assert!(matches!(
            check_instant_save(&json!({
                "upload_type": "UPLOAD_TYPE_UNKNOWN",
                "file": { "id": "f1", "phase": "PHASE_TYPE_COMPLETE" }
            })),
            InstantSaveCheck::Saved(Some(id)) if id == "f1"
        ));
        assert!(matches!(
            check_instant_save(&json!({
                "file": { "id": "f1", "phase": "PHASE_TYPE_COMPLETE" }
            })),
            InstantSaveCheck::Saved(Some(id)) if id == "f1"
        ));
        assert!(matches!(
            check_instant_save(&json!({
                "upload_type": "UPLOAD_TYPE_RESUMABLE",
                "resumable": { "provider": "PROVIDER_ALIYUN" },
                "file": { "id": "ghost", "phase": "PHASE_TYPE_PENDING" }
            })),
            InstantSaveCheck::Unavailable
        ));
        assert!(matches!(
            check_instant_save(&json!({
                "file": { "id": "ghost", "phase": "PHASE_TYPE_ERROR" }
            })),
            InstantSaveCheck::Unavailable
        ));
    }

    #[test]
    fn missing_gcid_does_not_send_a_request() {
        let server = MockServer::start();
        let client = client(&server);
        let file = MagnetFile {
            name: "a.mkv".to_owned(),
            folders: Vec::new(),
            size: 1,
            gcid: None,
        };
        assert!(matches!(
            client.instant_save_file("", &file).expect("无需网络"),
            InstantSave::Unavailable
        ));
    }

    #[test]
    fn name_sanitizing_keeps_cloud_names_legal() {
        assert_eq!(sanitize_drive_name(" a/b:c*? ", "fallback"), "abc");
        assert_eq!(sanitize_drive_name("   ", "备用"), "备用");
        assert_eq!(sanitize_drive_name("", ""), "未命名");
        assert_eq!(sanitize_drive_name("名字...", "x"), "名字");
        let long = "字".repeat(100);
        let trimmed = sanitize_drive_name(&long, "x");
        assert!(trimmed.len() <= MAX_NAME_BYTES);
        assert!(trimmed.chars().all(|ch| ch == '字'));
    }

    #[test]
    fn list_magnet_uses_captcha_and_posts_the_link() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(POST)
                .path("/v1/shield/captcha/init")
                .json_body_includes(
                    json!({
                        "action": "POST:/drive/v1/resource/list",
                        "client_id": "client",
                        "device_id": "device",
                        "meta": {"user_id": "user-1"}
                    })
                    .to_string(),
                );
            then.status(200).json_body(json!({
                "captcha_token": "cap-list",
                "expires_in": 3600
            }));
        });
        let list = server.mock(|when, then| {
            when.method(POST)
                .path("/drive/v1/resource/list")
                .header("authorization", "Bearer access")
                .header("x-captcha-token", "cap-list")
                .json_body(json!({
                    "page_size": 2000,
                    "urls": "magnet:?xt=urn:btih:abc&dn=test"
                }));
            then.status(200).json_body(json!({
                "list": {
                    "resources": [
                        {"name": "a.mkv", "size": 10, "meta": {"hash": "HASH"}}
                    ]
                }
            }));
        });

        let listing = client(&server)
            .list_magnet_resources("magnet:?xt=urn:btih:abc&dn=test")
            .expect("解析磁链");
        list.assert();
        assert_eq!(listing.files.len(), 1);
        assert_eq!(listing.files[0].gcid.as_deref(), Some("HASH"));
    }

    #[test]
    fn instant_save_posts_hash_and_returns_the_new_file_id() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(POST).path("/v1/shield/captcha/init");
            then.status(200).json_body(json!({
                "captcha_token": "cap-save",
                "expires_in": 3600
            }));
        });
        let save = server.mock(|when, then| {
            when.method(POST)
                .path("/drive/v1/files")
                .header("authorization", "Bearer access")
                .header("x-captcha-token", "cap-save")
                .json_body(json!({
                    "hash": "ABC",
                    "name": "电影.mkv",
                    "size": "1024",
                    "kind": "drive#file",
                    "parent_id": "parent",
                    "upload_type": "UPLOAD_TYPE_RESUMABLE",
                    "folder_type": "NORMAL",
                    "objProvider": {"provider": "UPLOAD_TYPE_UNKNOWN"}
                }));
            then.status(200).json_body(json!({
                "upload_type": "UPLOAD_TYPE_UNKNOWN",
                "file": {"id": "f1", "phase": "PHASE_TYPE_COMPLETE"}
            }));
        });

        let file = MagnetFile {
            name: "电影.mkv".to_owned(),
            folders: Vec::new(),
            size: 1024,
            gcid: Some("abc".to_owned()),
        };
        let result = client(&server)
            .instant_save_file("parent", &file)
            .expect("秒传");
        save.assert();
        assert_eq!(result.file_id(), Some("f1"));
        assert!(result.is_saved());
    }
}
