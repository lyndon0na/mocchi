//! 弹幕本地缓存：按匹配标识保存，避免重复拉取。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::{DanmakuBatch, MatchContext};

/// 6 小时内复用同一集弹幕；用户仍可在面板手动刷新。
pub const TTL_SECONDS: u64 = 6 * 60 * 60;

pub fn default_cache_dir() -> PathBuf {
    mocchi_xdg::env_path("MOCHI_DANMAKU_CACHE_DIR")
        .unwrap_or_else(|| mocchi_xdg::cache_dir().join("danmaku"))
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn safe_key(key: &str) -> String {
    key.chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

pub fn path_for(cache_dir: &Path, key: &str) -> PathBuf {
    cache_dir.join(format!("{}.json", safe_key(key)))
}

fn context_cache_key(source: &str, version: Option<u32>, ctx: &MatchContext) -> Option<String> {
    if ctx.manual_ref().is_some()
        || ctx.manual_bilibili_season_id.is_some()
        || ctx.manual_bahamut_video_sn.is_some()
        || ctx.subject_id <= 0
    {
        return None;
    }
    if ctx.episode_id <= 0 && ctx.episode <= 0.0 && ctx.source_episode <= 0 {
        return None;
    }
    let prefix = match version {
        Some(version) => format!("ctx-v{version}-{source}"),
        None => format!("ctx-{source}"),
    };
    Some(format!(
        "{prefix}-{}-{}-{:.2}-{}-{}",
        ctx.subject_id, ctx.episode_id, ctx.episode, ctx.source_episode, ctx.episode_type
    ))
}

/// 按播放上下文缓存整批弹幕；手动匹配不走此缓存，避免污染自动匹配结果。
pub fn context_key(source: &str, ctx: &MatchContext) -> Option<String> {
    context_cache_key(source, None, ctx)
}

/// 仅对需要随匹配规则失效的来源使用版本化上下文缓存。
pub fn versioned_context_key(
    source: &str,
    version: u32,
    ctx: &MatchContext,
) -> Option<String> {
    context_cache_key(source, Some(version), ctx)
}

pub fn load(cache_dir: &Path, key: &str, ttl_seconds: u64) -> Option<DanmakuBatch> {
    if ttl_seconds == 0 {
        return None;
    }
    let path = path_for(cache_dir, key);
    let metadata = fs::metadata(&path).ok()?;
    let modified = metadata
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs();
    let now = now_secs();
    if now.saturating_sub(modified) > ttl_seconds {
        return None;
    }
    let body = fs::read_to_string(&path).ok()?;
    serde_json::from_str(&body).ok()
}

pub fn save(cache_dir: &Path, key: &str, batch: &DanmakuBatch) {
    if fs::create_dir_all(cache_dir).is_err() {
        return;
    }
    let path = path_for(cache_dir, key);
    let Ok(body) = serde_json::to_string(batch) else {
        return;
    };
    let temp = path.with_extension("json.tmp");
    if fs::write(&temp, body).is_ok() {
        let _ = fs::rename(&temp, &path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DanmakuComment, DanmakuMode, DanmakuSource};

    fn sample() -> DanmakuBatch {
        DanmakuBatch {
            source: DanmakuSource::Bilibili,
            source_label: "Bilibili".to_owned(),
            title: "测试".to_owned(),
            episode_label: "第 1 集".to_owned(),
            match_ref: "bilibili:1:2".to_owned(),
            comments: vec![DanmakuComment {
                time_ms: 1200,
                mode: DanmakuMode::Scroll,
                color: "#FFFFFF".to_owned(),
                text: "hi".to_owned(),
            }],
            fetched_at: 1,
        }
    }

    #[test]
    fn round_trips_and_expires_cache() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = dir.path().join("danmaku");
        let batch = sample();
        save(&cache, "bilibili:1:2", &batch);
        assert_eq!(load(&cache, "bilibili:1:2", 60), Some(batch.clone()));
        assert!(load(&cache, "bilibili:1:2", 0).is_none());
        assert!(load(&cache, "missing", 60).is_none());
        assert!(path_for(&cache, "a/b:c")
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("a_b_c"));
    }

    #[test]
    fn context_key_skips_manual_title_overrides() {
        let mut ctx = MatchContext {
            subject_id: 400602,
            episode_id: 1227087,
            episode: 1.0,
            source_episode: 1,
            episode_type: 0,
            ..Default::default()
        };
        assert_eq!(
            context_key("bilibili", &ctx).as_deref(),
            Some("ctx-bilibili-400602-1227087-1.00-1-0")
        );
        assert_eq!(
            versioned_context_key("bahamut", 3, &ctx).as_deref(),
            Some("ctx-v3-bahamut-400602-1227087-1.00-1-0")
        );

        // 站点映射仍走自动匹配缓存。
        ctx.mapped_bilibili_season_id = Some(80763);
        ctx.mapped_bahamut_video_sn = Some(35241);
        assert!(context_key("bilibili", &ctx).is_some());
        assert!(context_key("bahamut", &ctx).is_some());

        ctx.manual_bilibili_season_id = Some(46089);
        assert!(context_key("bilibili", &ctx).is_none());
        ctx.manual_bilibili_season_id = None;

        ctx.manual_bahamut_video_sn = Some(35241);
        assert!(context_key("bahamut", &ctx).is_none());
        ctx.manual_bahamut_video_sn = None;

        ctx.manual = Some("ss46089".to_owned());
        assert!(context_key("bilibili", &ctx).is_none());
    }
}
