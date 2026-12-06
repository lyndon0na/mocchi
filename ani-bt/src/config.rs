use std::path::PathBuf;

/// BT 缓存、字幕输出与字幕语言偏好。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// 种子文件的落盘目录；只写入选中的文件。
    pub download_dir: PathBuf,
    /// 解析成功后的 `.torrent` 元数据；续播时直接加载，避免重新等 peer。
    pub meta_dir: PathBuf,
    /// 下载完成的外挂字幕临时目录。
    pub subtitle_dir: PathBuf,
    /// 字幕语言偏好，顺序即优先级。
    pub subtitle_tags: Vec<String>,
    /// BT 下载限速（字节/秒）；`None` 表示不限速。
    pub download_limit_bps: Option<u32>,
    /// BT 上传限速（字节/秒）；`None` 表示不限速。
    pub upload_limit_bps: Option<u32>,
}

impl Config {
    pub fn from_env() -> Self {
        let cache_root = std::env::var_os("ANI_BT_CACHE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(default_cache_root);
        let download_dir = std::env::var_os("ANI_BT_DOWNLOAD_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| cache_root.join("bt"));
        let meta_dir = cache_root.join("meta");
        let subtitle_dir = cache_root.join("subs");
        let subtitle_tags = std::env::var("ANI_SUB_LANG")
            .ok()
            .map(|value| parse_tags(&value))
            .filter(|tags| !tags.is_empty())
            .unwrap_or_else(default_subtitle_tags);
        Self {
            download_dir,
            meta_dir,
            subtitle_dir,
            subtitle_tags,
            download_limit_bps: None,
            upload_limit_bps: None,
        }
    }

    pub(crate) fn prepare(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.download_dir).map_err(|err| {
            format!(
                "无法创建 BT 缓存目录 {}：{err}",
                self.download_dir.display()
            )
        })?;
        std::fs::create_dir_all(&self.subtitle_dir).map_err(|err| {
            format!(
                "无法创建字幕缓存目录 {}：{err}",
                self.subtitle_dir.display()
            )
        })?;
        std::fs::create_dir_all(&self.meta_dir)
            .map_err(|err| format!("无法创建种子缓存目录 {}：{err}", self.meta_dir.display()))
    }
}

fn default_cache_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_CACHE_HOME") {
        return PathBuf::from(dir).join("ani-qt");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".cache/ani-qt");
    }
    std::env::temp_dir().join("ani-qt")
}

fn parse_tags(value: &str) -> Vec<String> {
    value
        .split([',', ';'])
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

pub fn default_subtitle_tags() -> Vec<String> {
    [
        "zh", "chs", "cht", "chi", "sc", "tc", "简体", "繁体", "简", "繁",
    ]
    .into_iter()
    .map(ToOwned::to_owned)
    .collect()
}

#[cfg(test)]
mod tests {
    use super::parse_tags;

    #[test]
    fn tags_are_trimmed_and_deduplicated_by_empties() {
        assert_eq!(parse_tags(" zh, chs ;; cht ,"), ["zh", "chs", "cht"]);
    }
}
