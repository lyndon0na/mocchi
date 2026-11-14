//! PikPak 播放取链：磁力 → 临时目录 → 秒传 → 文件详情 → 播放直链。
//!
//! 这里不碰界面，也不打印直链。调用方拿到 [`Resolved`] 后应立即交给播放器；
//! 任何一步失败都返回可展示的原因，由播放器决定回退 BT。

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use ani_pikpak::{
    sanitize_drive_name, Error, FileInfo, InstantSave, MagnetFile, MagnetListing, PikPakClient,
};
use regex::Regex;

/// 秒传文件统一放在 PikPak 根目录下的这个文件夹里。
pub const TEMP_FOLDER: &str = "tmp";

const LISTING_TTL: Duration = Duration::from_secs(10 * 60);
const LISTING_CACHE_LIMIT: usize = 32;

const VIDEO_EXTS: &[&str] = &[
    "mkv", "mp4", "webm", "avi", "mov", "ts", "m2ts", "m4v", "flv", "wmv",
];

#[derive(Debug, Clone)]
pub struct ResolveRequest {
    pub magnet: String,
    pub episode: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct Resolved {
    pub url: String,
    pub label: String,
    pub file_name: String,
}

/// 磁力解析结果缓存：自动选源先探测前两条，真正播放时复用同一份文件清单。
#[derive(Default)]
pub struct MagnetCache {
    entries: HashMap<String, (Instant, MagnetListing)>,
}

impl MagnetCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// 切换账号后旧缓存里的「已缓存」判断不再可信。
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    fn listing(&mut self, client: &PikPakClient, magnet: &str) -> Result<MagnetListing, Error> {
        if let Some((at, listing)) = self.entries.get(magnet) {
            if at.elapsed() < LISTING_TTL {
                return Ok(listing.clone());
            }
        }
        let listing = client.list_magnet_resources(magnet)?;
        if self.entries.len() >= LISTING_CACHE_LIMIT {
            self.entries.clear();
        }
        self.entries
            .insert(magnet.to_owned(), (Instant::now(), listing.clone()));
        Ok(listing)
    }
}

#[derive(Debug)]
pub enum ResolveFailure {
    /// 官方没有缓存、没有可用档位等「重试也大概率无效」的情况。
    Unavailable(String),
    /// 网络、接口、认证等失败；`auth` 用于让会话层清除失效登录。
    Failed { message: String, auth: bool },
    /// 用户已经切到别的播放源。
    Cancelled,
}

impl ResolveFailure {
    fn from_error(error: Error) -> Self {
        match error {
            Error::Captcha { .. } => Self::Failed {
                message: "PikPak 需要人机验证".to_owned(),
                auth: false,
            },
            Error::Auth { reason } => Self::Failed {
                message: format!("PikPak 登录已过期：{reason}"),
                auth: true,
            },
            other => Self::Failed {
                message: truncate(&other.to_string(), 160),
                auth: false,
            },
        }
    }
}

/// 完整执行一次 PikPak 取链。
///
/// `stage` 用于把当前步骤回投到界面；`cancelled` 在每个网络请求之间检查，
/// 用户换片后不再继续下载 / 秒传。
pub fn resolve(
    client: &PikPakClient,
    cache: &mut MagnetCache,
    request: &ResolveRequest,
    mut stage: impl FnMut(&str),
    mut cancelled: impl FnMut() -> bool,
) -> Result<Resolved, ResolveFailure> {
    stage("正在准备 PikPak 临时目录…");
    check_cancelled(&mut cancelled)?;
    let folder_id = client
        .ensure_folder("", TEMP_FOLDER)
        .map_err(ResolveFailure::from_error)?;

    stage("正在解析磁力文件…");
    check_cancelled(&mut cancelled)?;
    let listing = cache
        .listing(client, &request.magnet)
        .map_err(ResolveFailure::from_error)?;
    let file = select_video(&listing, request.episode).map_err(ResolveFailure::Unavailable)?;

    let file_name = sanitize_drive_name(&file.name, "未命名文件");
    stage("正在检查临时目录…");
    check_cancelled(&mut cancelled)?;
    let existing = client
        .find_file_id(&folder_id, &file_name)
        .map_err(ResolveFailure::from_error)?;
    let file_id = match existing {
        Some(id) => {
            stage("云端已有这个文件，直接取链…");
            id
        }
        None => {
            if !file.available() {
                return Err(ResolveFailure::Unavailable(
                    "PikPak 还没有缓存这个文件".to_owned(),
                ));
            }
            stage("正在秒传…");
            check_cancelled(&mut cancelled)?;
            match client.instant_save_file(&folder_id, file) {
                Ok(InstantSave::Saved { file_id: Some(id) }) => id,
                Ok(InstantSave::Saved { file_id: None }) => {
                    return Err(ResolveFailure::Unavailable(
                        "PikPak 秒传成功，但没有返回文件 id".to_owned(),
                    ));
                }
                Ok(InstantSave::Unavailable) => {
                    return Err(ResolveFailure::Unavailable(
                        "PikPak 没有缓存这个文件".to_owned(),
                    ));
                }
                // 检查和秒传之间可能刚被同一账号的另一端存过；再查一次即可。
                Err(Error::DuplicateName) => client
                    .find_file_id(&folder_id, &file_name)
                    .map_err(ResolveFailure::from_error)?
                    .ok_or_else(|| {
                        ResolveFailure::Unavailable(
                            "PikPak 临时目录里已有同名文件，但拿不到它的 id".to_owned(),
                        )
                    })?,
                Err(error) => return Err(ResolveFailure::from_error(error)),
            }
        }
    };

    stage("正在获取播放直链…");
    check_cancelled(&mut cancelled)?;
    let detail = client
        .file_detail(&file_id)
        .map_err(ResolveFailure::from_error)?;
    let option = detail
        .play_options()
        .into_iter()
        .find(|option| option.playable())
        .ok_or_else(|| ResolveFailure::Unavailable(no_link_reason(&detail)))?;

    Ok(Resolved {
        url: option.url,
        label: option.label,
        file_name,
    })
}

/// 探测某个磁力是否已有「当前集」的缓存文件，供自动选源在开播前比较。
pub fn cached_for_episode(
    client: &PikPakClient,
    cache: &mut MagnetCache,
    magnet: &str,
    episode: Option<u32>,
) -> Result<bool, Error> {
    let listing = cache.listing(client, magnet)?;
    Ok(listing_has_cached_episode(&listing, episode))
}

fn listing_has_cached_episode(listing: &MagnetListing, episode: Option<u32>) -> bool {
    if let Some(episode) = episode {
        let matching = listing
            .files
            .iter()
            .filter(|file| is_video(&file.name) && file.size > 0 && !ignored_video(file))
            .filter(|file| episode_number(file) == Some(episode))
            .collect::<Vec<_>>();
        // 合集里其它集有缓存不算命中；否则自动选源会误以为当前集能秒开。
        return matching.iter().any(|file| file.available());
    }
    select_video(listing, episode).is_ok_and(|file| file.available())
}

fn check_cancelled(cancelled: &mut impl FnMut() -> bool) -> Result<(), ResolveFailure> {
    if cancelled() {
        Err(ResolveFailure::Cancelled)
    } else {
        Ok(())
    }
}

fn no_link_reason(detail: &FileInfo) -> String {
    use ani_pikpak::NoLinkReason;
    match detail.no_link_reason() {
        Some(NoLinkReason::ZeroByte) => "PikPak 里的文件是 0 字节".to_owned(),
        Some(NoLinkReason::Restricted) => "PikPak 标记这个文件不可播放".to_owned(),
        None => "PikPak 没有给出可用的播放直链".to_owned(),
    }
}

/// 从磁力清单里选视频：优先当前集，其次最大文件；同级优先已缓存文件。
fn select_video(listing: &MagnetListing, episode: Option<u32>) -> Result<&MagnetFile, String> {
    let mut videos: Vec<&MagnetFile> = listing
        .files
        .iter()
        .filter(|file| is_video(&file.name) && file.size > 0 && !ignored_video(file))
        .collect();
    if videos.is_empty() {
        videos = listing
            .files
            .iter()
            .filter(|file| is_video(&file.name) && file.size > 0)
            .collect();
    }

    if let Some(episode) = episode {
        let matching: Vec<&MagnetFile> = videos
            .iter()
            .copied()
            .filter(|file| episode_number(file) == Some(episode))
            .collect();
        if !matching.is_empty() {
            videos = matching;
        }
    }

    videos
        .into_iter()
        .max_by_key(|file| (file.available(), file.size))
        .ok_or_else(|| "磁力里没有可播放的视频文件".to_owned())
}

fn file_path(file: &MagnetFile) -> String {
    if file.folders.is_empty() {
        file.name.clone()
    } else {
        format!("{}/{}", file.folders.join("/"), file.name)
    }
}

fn is_video(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            VIDEO_EXTS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

fn ignored_video(file: &MagnetFile) -> bool {
    const IGNORED: &[&str] = &[
        "sample", "trailer", "preview", "promo", "menu", "ncop", "nced", "pv", "cm", "extra",
        "bonus", "特典", "映像", "预告", "花絮", "广告",
    ];
    let path = file_path(file).to_lowercase();
    path.split('/').any(|component| {
        let tokens = split_tokens(component);
        tokens
            .iter()
            .any(|token| IGNORED.iter().any(|word| token == word))
            || IGNORED
                .iter()
                .filter(|word| !word.is_ascii())
                .any(|word| component.contains(word))
    })
}

fn split_tokens(value: &str) -> Vec<String> {
    value
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn episode_number(file: &MagnetFile) -> Option<u32> {
    let path = file_path(file);
    let lower = path.to_lowercase();
    for regex in episode_patterns() {
        for capture in regex.captures_iter(&lower) {
            if let Some(value) = capture
                .get(1)
                .and_then(|value| value.as_str().parse::<u32>().ok())
                .filter(|value| valid_episode(*value))
            {
                return Some(value);
            }
        }
    }
    None
}

fn episode_patterns() -> &'static [Regex] {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        [
            r"(?i)(?:^|[^a-z0-9])s\d{1,2}e(\d{1,4})(?:[^0-9]|$)",
            r"第\s*(\d{1,4})\s*[话話集]",
            r"(?i)(?:^|[^a-z0-9])ep?(?:isode)?[\s._-]*(\d{1,4})(?:[^0-9]|$)",
            r"(?:^|[^a-z0-9])-\s*(\d{1,4})(?:v\d)?(?:[\s._\-\[]|$)",
            r"(?:^|[\s._\-\[])(\d{1,4})(?:v\d)?(?:[\s._\-\]]|$)",
        ]
        .into_iter()
        .map(|pattern| Regex::new(pattern).expect("内置集数正则有效"))
        .collect()
    })
}

fn valid_episode(value: u32) -> bool {
    if value == 0 || value >= 10_000 {
        return false;
    }
    if matches!(
        value,
        264 | 265 | 266 | 480 | 540 | 576 | 720 | 1080 | 1440 | 2160 | 4320
    ) {
        return false;
    }
    !(1900..=2100).contains(&value)
}

fn truncate(text: &str, max_chars: usize) -> String {
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ani_pikpak::{Config, TokenPair};
    use httpmock::prelude::*;
    use serde_json::json;

    fn file(name: &str, size: u64, gcid: Option<&str>) -> MagnetFile {
        MagnetFile {
            name: name.to_owned(),
            folders: Vec::new(),
            size,
            gcid: gcid.map(str::to_owned),
        }
    }

    fn listing(files: Vec<MagnetFile>) -> MagnetListing {
        let total_size = files.iter().map(|file| file.size).sum();
        MagnetListing {
            root_name: "test".to_owned(),
            files,
            total_size,
        }
    }

    #[test]
    fn batch_prefers_the_requested_episode() {
        let listing = listing(vec![
            file("Show - 01.mkv", 900, Some("a")),
            file("Show - 02.mkv", 400, Some("b")),
            file("Show - 03.mkv", 700, Some("c")),
        ]);
        assert_eq!(
            select_video(&listing, Some(2)).expect("episode").name,
            "Show - 02.mkv"
        );
    }

    #[test]
    fn cached_file_wins_over_a_larger_uncached_one() {
        let listing = listing(vec![
            file("Show - 02.1080p.mkv", 900, None),
            file("Show - 02.720p.mkv", 500, Some("cached")),
        ]);
        assert_eq!(
            select_video(&listing, Some(2)).expect("episode").name,
            "Show - 02.720p.mkv"
        );
    }

    #[test]
    fn samples_are_skipped() {
        let listing = listing(vec![
            file("Show/Sample/sample.mkv", 900, Some("a")),
            file("Show/Show - 04.mkv", 600, Some("b")),
        ]);
        assert_eq!(
            select_video(&listing, None).expect("video").name,
            "Show/Show - 04.mkv"
        );
    }

    #[test]
    fn cached_probe_is_scoped_to_the_requested_episode() {
        let listing = listing(vec![
            file("Show - 01.mkv", 500, Some("cached-1")),
            file("Show - 02.mkv", 600, None),
        ]);
        assert!(listing_has_cached_episode(&listing, Some(1)));
        assert!(!listing_has_cached_episode(&listing, Some(2)));
    }

    #[test]
    fn cached_probe_ignores_other_episodes_when_the_current_one_is_missing() {
        let listing = listing(vec![file("Show - 01.mkv", 500, Some("cached-1"))]);
        assert!(!listing_has_cached_episode(&listing, Some(2)));
    }

    #[test]
    fn no_video_reports_a_readable_error() {
        let listing = listing(vec![file("readme.txt", 10, None)]);
        assert_eq!(
            select_video(&listing, None).unwrap_err(),
            "磁力里没有可播放的视频文件"
        );
    }

    #[test]
    fn no_link_reason_is_explicit() {
        let detail = FileInfo {
            size: Some(0),
            ..FileInfo::default()
        };
        assert_eq!(no_link_reason(&detail), "PikPak 里的文件是 0 字节");
        assert_eq!(
            no_link_reason(&FileInfo::default()),
            "PikPak 没有给出可用的播放直链"
        );
    }

    fn mock_client(server: &MockServer) -> PikPakClient {
        PikPakClient::from_tokens(
            Config {
                auth_base: server.base_url(),
                drive_base: server.base_url(),
                client_id: "client".to_owned(),
                client_version: "2.0.0".to_owned(),
                package_name: "mypikpak.com".to_owned(),
                user_agent: "ani-qt-test".to_owned(),
            },
            "device",
            "user-1",
            TokenPair {
                access_token: "access".to_owned(),
                refresh_token: "refresh".to_owned(),
                expires_at: 4_000_000_000,
            },
        )
        .expect("测试客户端")
    }

    fn captcha_mock(server: &MockServer) {
        server.mock(|when, then| {
            when.method(POST).path("/v1/shield/captcha/init");
            then.status(200)
                .json_body(json!({"captcha_token": "cap", "expires_in": 3600}));
        });
    }

    #[test]
    fn resolves_the_requested_episode_and_uses_the_tmp_folder() {
        let server = MockServer::start();
        captcha_mock(&server);
        let list_tmp = server.mock(|when, then| {
            when.method(GET)
                .path("/drive/v1/files")
                .query_param("limit", "500");
            then.status(200).json_body(json!({
                "kind": "drive#fileList",
                "files": [
                    { "id": "tmp-folder", "name": "tmp", "kind": "drive#folder" }
                ],
                "next_page_token": ""
            }));
        });
        let resources = server.mock(|when, then| {
            when.method(POST).path("/drive/v1/resource/list");
            then.status(200).json_body(json!({
                "list": { "resources": [
                    { "name": "Show - 01.mkv", "size": 100, "meta": { "hash": "h1" } },
                    { "name": "Show - 02.mkv", "size": 200, "meta": { "hash": "h2" } }
                ]}
            }));
        });
        let save = server.mock(|when, then| {
            when.method(POST)
                .path("/drive/v1/files")
                .body_includes("Show - 02.mkv");
            then.status(200).json_body(json!({
                "upload_type": "UPLOAD_TYPE_UNKNOWN",
                "file": { "id": "file-2", "phase": "PHASE_TYPE_COMPLETE" }
            }));
        });
        let detail = server.mock(|when, then| {
            when.method(GET).path("/drive/v1/files/file-2");
            then.status(200).json_body(json!({
                "id": "file-2",
                "name": "Show - 02.mkv",
                "medias": [{
                    "media_name": "1080P",
                    "is_visible": true,
                    "link": { "url": "https://media.invalid/original" }
                }]
            }));
        });

        let client = mock_client(&server);
        let resolved = resolve(
            &client,
            &mut MagnetCache::new(),
            &ResolveRequest {
                magnet: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_owned(),
                episode: Some(2),
            },
            |_| {},
            || false,
        )
        .expect("取链成功");
        assert_eq!(resolved.url, "https://media.invalid/original");
        assert_eq!(resolved.label, "1080P");
        assert_eq!(resolved.file_name, "Show - 02.mkv");
        // 第一次列目录找 tmp，第二次在 tmp 里确认文件是否已经存在。
        assert_eq!(list_tmp.calls(), 2);
        for mock in [resources, save, detail] {
            assert_eq!(mock.calls(), 1);
        }
    }

    #[test]
    fn an_existing_tmp_file_is_reused_without_saving_again() {
        let server = MockServer::start();
        captcha_mock(&server);
        let files = server.mock(|when, then| {
            when.method(GET)
                .path("/drive/v1/files")
                .query_param("limit", "500");
            then.status(200).json_body(json!({
                "kind": "drive#fileList",
                "files": [
                    { "id": "tmp-folder", "name": "tmp", "kind": "drive#folder" },
                    { "id": "file-2", "name": "Show - 02.mkv", "kind": "drive#file" }
                ],
                "next_page_token": ""
            }));
        });
        server.mock(|when, then| {
            when.method(POST).path("/drive/v1/resource/list");
            then.status(200).json_body(json!({
                "list": { "resources": [
                    { "name": "Show - 02.mkv", "size": 200, "meta": { "hash": "h2" } }
                ]}
            }));
        });
        let save = server.mock(|when, then| {
            when.method(POST).path("/drive/v1/files");
            then.status(200);
        });
        let detail = server.mock(|when, then| {
            when.method(GET).path("/drive/v1/files/file-2");
            then.status(200).json_body(json!({
                "id": "file-2",
                "name": "Show - 02.mkv",
                "medias": [{
                    "media_name": "original",
                    "is_visible": true,
                    "link": { "url": "https://media.invalid/original" }
                }]
            }));
        });

        let client = mock_client(&server);
        let resolved = resolve(
            &client,
            &mut MagnetCache::new(),
            &ResolveRequest {
                magnet: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_owned(),
                episode: Some(2),
            },
            |_| {},
            || false,
        )
        .expect("复用已有文件");
        assert_eq!(resolved.url, "https://media.invalid/original");
        assert_eq!(files.calls(), 2);
        assert_eq!(save.calls(), 0);
        assert_eq!(detail.calls(), 1);
    }

    #[test]
    fn uncached_magnet_does_not_send_an_instant_save() {
        let server = MockServer::start();
        captcha_mock(&server);
        server.mock(|when, then| {
            when.method(GET)
                .path("/drive/v1/files")
                .query_param("limit", "500");
            then.status(200).json_body(json!({
                "files": [
                    { "id": "tmp-folder", "name": "tmp", "kind": "drive#folder" }
                ]
            }));
        });
        server.mock(|when, then| {
            when.method(POST).path("/drive/v1/resource/list");
            then.status(200).json_body(json!({
                "list": { "resources": [
                    { "name": "Show - 02.mkv", "size": 200 }
                ]}
            }));
        });
        let save = server.mock(|when, then| {
            when.method(POST).path("/drive/v1/files");
            then.status(200);
        });

        let client = mock_client(&server);
        let failure = resolve(
            &client,
            &mut MagnetCache::new(),
            &ResolveRequest {
                magnet: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_owned(),
                episode: Some(2),
            },
            |_| {},
            || false,
        )
        .expect_err("无缓存应回退");
        assert!(matches!(
            failure,
            ResolveFailure::Unavailable(reason) if reason.contains("没有缓存")
        ));
        assert_eq!(save.calls(), 0);
    }

    #[test]
    fn cached_probe_reuses_the_magnet_listing() {
        let server = MockServer::start();
        captcha_mock(&server);
        let resources = server.mock(|when, then| {
            when.method(POST).path("/drive/v1/resource/list");
            then.status(200).json_body(json!({
                "list": { "resources": [
                    { "name": "Show - 02.mkv", "size": 200, "meta": { "hash": "h2" } }
                ]}
            }));
        });
        let client = mock_client(&server);
        let mut cache = MagnetCache::new();
        let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567";

        assert!(cached_for_episode(&client, &mut cache, magnet, Some(2)).expect("probe"));
        assert!(cached_for_episode(&client, &mut cache, magnet, Some(2)).expect("probe"));
        assert_eq!(resources.calls(), 1);
    }

    #[test]
    fn cached_probe_reports_an_uncached_episode_as_false() {
        let server = MockServer::start();
        captcha_mock(&server);
        server.mock(|when, then| {
            when.method(POST).path("/drive/v1/resource/list");
            then.status(200).json_body(json!({
                "list": { "resources": [
                    { "name": "Show - 02.mkv", "size": 200 }
                ]}
            }));
        });
        let client = mock_client(&server);
        let mut cache = MagnetCache::new();
        assert!(!cached_for_episode(
            &client,
            &mut cache,
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567",
            Some(2)
        )
        .expect("probe"));
    }
}
