//! 从候选种子拼一个可直接交给 BT / PikPak 的磁力链接。

use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};

use crate::{Release, SourceError};

pub(crate) fn for_release(release: &Release) -> Result<String, SourceError> {
    let magnet = release.magnet_url.trim();
    if magnet.starts_with("magnet:") {
        return Ok(magnet.to_owned());
    }

    let hash = release.infohash.trim();
    if hash.len() != 40 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(SourceError::Parse("种子缺少有效的信息哈希".to_owned()));
    }

    let name = utf8_percent_encode(&release.title, NON_ALPHANUMERIC);
    Ok(format!(
        "magnet:?xt=urn:btih:{}&dn={name}",
        hash.to_ascii_lowercase()
    ))
}
