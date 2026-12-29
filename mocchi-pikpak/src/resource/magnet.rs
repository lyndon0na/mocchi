//! `resource/list` 响应 → 磁链文件清单的纯解析。

use serde_json::Value;

use crate::{Error, Result};

use super::{MAX_MAGNET_DEPTH, MAX_MAGNET_FILES};

/// 磁链里解析出的单个文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MagnetFile {
    pub name: String,
    /// 相对保存容器根目录的文件夹链；空 = 直接放在目标目录。
    pub folders: Vec<String>,
    pub size: u64,
    /// 内容哈希；官方只在已缓存该内容时给出，缺失则无法秒传。
    pub gcid: Option<String>,
}

impl MagnetFile {
    pub fn available(&self) -> bool {
        self.gcid
            .as_deref()
            .is_some_and(|hash| !hash.trim().is_empty())
    }
}

/// 一次磁链解析的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MagnetListing {
    /// 单根目录时取目录名，否则取磁链 `dn=`，都没有时用「磁力任务」。
    pub root_name: String,
    pub files: Vec<MagnetFile>,
    pub total_size: u64,
}

impl MagnetListing {
    /// 已缓存内容、可以秒传的文件数。
    pub fn available_count(&self) -> usize {
        self.files.iter().filter(|file| file.available()).count()
    }
}

pub(crate) fn parse_magnet_listing(payload: &Value, link: &str) -> Result<MagnetListing> {
    let list = payload
        .get("list")
        .filter(|value| value.is_object())
        .unwrap_or(payload);
    let resources = list
        .get("resources")
        .and_then(Value::as_array)
        .or_else(|| payload.get("resources").and_then(Value::as_array))
        .ok_or_else(|| Error::ApiChanged("磁链解析响应缺少 resources".to_owned()))?;

    let mut root_name = magnet_display_name(link).unwrap_or_else(|| "磁力任务".to_owned());
    let mut files = Vec::new();

    if resources.len() == 1 && is_directory(&resources[0]) {
        let root = &resources[0];
        if let Some(name) = resource_name(root) {
            root_name = name;
        }
        for child in children_of(root) {
            walk_resource(child, &[], 1, &mut files)?;
        }
    } else {
        if resources.len() == 1 {
            if let Some(name) = resource_name(&resources[0]) {
                root_name = name;
            }
        }
        for resource in resources {
            if is_directory(resource) {
                let name = resource_name(resource).unwrap_or_else(|| "未命名文件夹".to_owned());
                for child in children_of(resource) {
                    walk_resource(child, std::slice::from_ref(&name), 1, &mut files)?;
                }
            } else {
                walk_resource(resource, &[], 1, &mut files)?;
            }
        }
    }

    if files.is_empty() {
        return Err(Error::Other(
            "磁链里没有可保存的文件（官方可能还在解析，稍后再试）".to_owned(),
        ));
    }
    let total_size = files.iter().map(|file| file.size).sum();
    Ok(MagnetListing {
        root_name,
        files,
        total_size,
    })
}

fn walk_resource(
    resource: &Value,
    folders: &[String],
    depth: usize,
    out: &mut Vec<MagnetFile>,
) -> Result<()> {
    if depth > MAX_MAGNET_DEPTH {
        return Err(Error::ApiChanged("磁链目录嵌套过深".to_owned()));
    }
    if out.len() >= MAX_MAGNET_FILES {
        return Err(Error::Other(format!(
            "磁链里的文件超过 {MAX_MAGNET_FILES} 个，无法逐个选择"
        )));
    }
    if is_directory(resource) {
        let name = resource_name(resource).unwrap_or_else(|| "未命名文件夹".to_owned());
        let mut chain = folders.to_vec();
        chain.push(name);
        for child in children_of(resource) {
            walk_resource(child, &chain, depth + 1, out)?;
        }
    } else {
        out.push(MagnetFile {
            name: resource_name(resource).unwrap_or_else(|| "未命名文件".to_owned()),
            folders: folders.to_vec(),
            size: resource_size(resource),
            gcid: resource_gcid(resource),
        });
    }
    Ok(())
}

fn is_directory(resource: &Value) -> bool {
    let is_dir = match resource.get("is_dir") {
        Some(Value::Bool(value)) => *value,
        Some(Value::String(value)) => value.eq_ignore_ascii_case("true"),
        _ => false,
    };
    is_dir
        || resource
            .get("kind")
            .and_then(Value::as_str)
            .is_some_and(|kind| kind == "drive#folder")
        || resource
            .get("dir")
            .and_then(|dir| dir.get("resources"))
            .is_some_and(Value::is_array)
        || resource.get("resources").is_some_and(Value::is_array)
        || resource.get("children").is_some_and(Value::is_array)
}

fn children_of(resource: &Value) -> &[Value] {
    resource
        .get("dir")
        .and_then(|dir| dir.get("resources"))
        .and_then(Value::as_array)
        .or_else(|| resource.get("resources").and_then(Value::as_array))
        .or_else(|| resource.get("children").and_then(Value::as_array))
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn resource_name(resource: &Value) -> Option<String> {
    ["name", "file_name", "title"]
        .iter()
        .find_map(|key| resource.get(key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

fn resource_size(resource: &Value) -> u64 {
    let size = |value: Option<&Value>| match value {
        Some(Value::Number(number)) => number.as_u64().unwrap_or(0),
        Some(Value::String(text)) => text.trim().parse::<u64>().unwrap_or(0),
        _ => 0,
    };
    size(resource.get("file_size")).max(size(resource.get("size")))
}

fn resource_gcid(resource: &Value) -> Option<String> {
    resource
        .get("meta")
        .and_then(|meta| meta.get("hash"))
        .and_then(Value::as_str)
        .or_else(|| resource.get("gcid").and_then(Value::as_str))
        .or_else(|| resource.get("hash").and_then(Value::as_str))
        .map(str::trim)
        .filter(|hash| !hash.is_empty())
        .map(str::to_owned)
}

/// 从磁链的 `dn=` 参数取显示名。
fn magnet_display_name(link: &str) -> Option<String> {
    let query = link.split_once('?')?.1;
    let query = query.split('#').next().unwrap_or(query);
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        if key == "dn" {
            let name = percent_decode(value).trim().to_owned();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

/// 最小百分号解码（`%XX` 与 `+`；非法序列原样保留）。
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        out.push(byte);
                        index += 3;
                    }
                    Err(_) => {
                        out.push(b'%');
                        index += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const MAGNET: &str = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=%E7%A4%BA%E4%BE%8B%E7%94%B5%E5%BD%B1";

    fn listing(payload: Value) -> MagnetListing {
        parse_magnet_listing(&payload, MAGNET).expect("响应应可解析")
    }

    #[test]
    fn parses_single_root_folder_and_unwraps_it() {
        let payload = json!({
            "list": {
                "resources": [{
                    "name": "剧集",
                    "is_dir": true,
                    "dir": { "resources": [
                        { "name": "第 1 集.mkv", "file_size": "1024", "meta": { "hash": "abc" } },
                        { "name": "字幕", "is_dir": true, "dir": { "resources": [
                            { "name": "第 1 集.ass", "size": 12 }
                        ]}}
                    ]}
                }]
            }
        });
        let parsed = listing(payload);
        assert_eq!(parsed.root_name, "剧集");
        assert_eq!(parsed.files.len(), 2);
        assert_eq!(parsed.files[0].folders, Vec::<String>::new());
        assert_eq!(parsed.files[0].size, 1024);
        assert_eq!(parsed.files[0].gcid.as_deref(), Some("abc"));
        assert_eq!(parsed.files[1].folders, vec!["字幕".to_owned()]);
        assert!(parsed.files[1].gcid.is_none());
        assert_eq!(parsed.total_size, 1036);
        assert_eq!(parsed.available_count(), 1);
    }

    #[test]
    fn parses_multiple_roots_and_nested_folders() {
        let payload = json!({
            "resources": [
                { "name": "电影.mkv", "size": 10, "gcid": "HASH" },
                { "name": "花絮", "kind": "drive#folder", "resources": [
                    { "name": "片段.mp4", "size": 5 }
                ]}
            ]
        });
        let parsed = listing(payload);
        assert_eq!(parsed.root_name, "示例电影", "取磁链 dn=");
        assert_eq!(parsed.files.len(), 2);
        assert_eq!(parsed.files[0].folders, Vec::<String>::new());
        assert_eq!(parsed.files[1].folders, vec!["花絮".to_owned()]);
    }

    #[test]
    fn treats_children_array_and_string_flags_as_folders() {
        let payload = json!({
            "list": {
                "resources": [{
                    "name": "根",
                    "is_dir": "true",
                    "children": [
                        { "name": "子目录", "children": [
                            { "name": "文件.bin", "file_size": 3 }
                        ]}
                    ]
                }]
            }
        });
        let parsed = listing(payload);
        assert_eq!(parsed.files[0].folders, vec!["子目录".to_owned()]);
        assert_eq!(parsed.files[0].size, 3);
    }

    #[test]
    fn empty_listing_is_a_clear_error() {
        let error = parse_magnet_listing(&json!({ "list": { "resources": [] } }), MAGNET)
            .expect_err("空清单要报错");
        assert!(error.to_string().contains("没有可保存的文件"));
    }

    #[test]
    fn missing_resources_is_an_api_change() {
        assert!(matches!(
            parse_magnet_listing(&json!({ "list": {} }), MAGNET),
            Err(Error::ApiChanged(_))
        ));
    }

    #[test]
    fn nesting_limit_is_enforced() {
        let mut node = json!({ "name": "叶子", "size": 1 });
        for index in 0..(MAX_MAGNET_DEPTH + 2) {
            node = json!({
                "name": format!("目录{index}"),
                "is_dir": true,
                "resources": [node],
            });
        }
        let payload = json!({ "resources": [node] });
        assert!(parse_magnet_listing(&payload, MAGNET).is_err());
    }

    #[test]
    fn percent_decoding_handles_spaces_and_invalid_sequences() {
        assert_eq!(percent_decode("a+b%20c"), "a b c");
        assert_eq!(percent_decode("%E7%A4%BA"), "示");
        assert_eq!(percent_decode("%zz"), "%zz");
    }
}
