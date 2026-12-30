//! Bilibili Web 端 WBI 签名。
//!
//! 搜索接口需要 `wts` 与 `w_rid`；密钥来自 `/x/web-interface/nav` 的
//! `wbi_img.img_url` / `sub_url`，按固定表重排后取前 32 位。

use md5::{Digest, Md5};

use crate::text::percent_encode;

const MIXIN_KEY_TABLE: [usize; 64] = [
    46, 47, 18, 2, 53, 8, 23, 32, 15, 50, 10, 31, 58, 3, 45, 35, 27, 43, 5, 49, 33, 9, 42, 19, 29,
    28, 14, 39, 12, 38, 41, 13, 37, 48, 7, 16, 24, 55, 40, 61, 26, 17, 0, 1, 60, 51, 30, 4, 22, 25,
    54, 21, 56, 59, 6, 63, 57, 62, 11, 36, 20, 34, 44, 52,
];

pub fn md5_hex(input: &[u8]) -> String {
    let digest = Md5::digest(input);
    let mut out = String::with_capacity(32);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn file_stem(url: &str) -> Option<&str> {
    url.rsplit('/').next()?.split('.').next()
}

pub fn mixin_key(img_url: &str, sub_url: &str) -> Option<String> {
    let img = file_stem(img_url)?;
    let sub = file_stem(sub_url)?;
    let raw = format!("{img}{sub}");
    let bytes = raw.as_bytes();
    if bytes.len() < 64 {
        return None;
    }
    let mut key = String::with_capacity(64);
    for index in MIXIN_KEY_TABLE {
        key.push(bytes[index] as char);
    }
    Some(key.chars().take(32).collect())
}

/// 对查询参数签名并按 `key=value&...&w_rid=...` 返回完整 query。
pub fn sign_query(params: &[(&str, &str)], mixin: &str, wts: u64) -> String {
    let mut items: Vec<(String, String)> = params
        .iter()
        .map(|(key, value)| {
            let sanitized: String = value
                .chars()
                .filter(|ch| !matches!(ch, '!' | '\'' | '(' | ')' | '*'))
                .collect();
            ((*key).to_owned(), sanitized)
        })
        .collect();
    items.push(("wts".to_owned(), wts.to_string()));
    items.sort_by(|left, right| left.0.cmp(&right.0));
    let query = items
        .iter()
        .map(|(key, value)| format!("{}={}", percent_encode(key), percent_encode(value)))
        .collect::<Vec<_>>()
        .join("&");
    let rid = md5_hex(format!("{query}{mixin}").as_bytes());
    format!("{query}&w_rid={rid}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_matches_known_vectors() {
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
    }

    #[test]
    fn derives_mixin_key_from_nav_urls() {
        let key = mixin_key(
            "https://i0.hdslb.com/bfs/wbi/7cd084941338484aae1ad9425b84077c.png",
            "https://i0.hdslb.com/bfs/wbi/4932caff0ff746eab6f01bf08b70ac45.png",
        );
        assert_eq!(key.as_deref(), Some("ea1db124af3c7062474693fa704f4ff8"));
    }

    #[test]
    fn signs_query_deterministically() {
        let query = sign_query(
            &[
                ("keyword", "葬送的芙莉莲"),
                ("search_type", "media_bangumi"),
            ],
            "ea1db124af3c7062474693fa704f4ff8",
            1_700_000_000,
        );
        assert!(query.starts_with("keyword=%E8%91%AC%E9%80%81"));
        assert!(query.contains("&search_type=media_bangumi&wts=1700000000&w_rid="));
        let rid = query.rsplit("w_rid=").next().unwrap();
        assert_eq!(rid.len(), 32);
        assert_eq!(
            query,
            sign_query(
                &[
                    ("keyword", "葬送的芙莉莲"),
                    ("search_type", "media_bangumi")
                ],
                "ea1db124af3c7062474693fa704f4ff8",
                1_700_000_000
            )
        );
    }
}
