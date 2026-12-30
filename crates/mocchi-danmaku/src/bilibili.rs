//! Bilibili PGC 番剧：WBI 搜索 → 正片分集 → 分段弹幕。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use regex::Regex;
use serde::Deserialize;
use serde_json::Value;

use crate::cache;
use crate::error::DanmakuError;
use crate::model::{
    DanmakuBatch, DanmakuComment, DanmakuMode, DanmakuSource, DanmakuTitleCandidate, MatchContext,
};
use crate::text::{
    best_title_similarity, expected_season, extract_year, normalize_title, parse_year_prefix,
    sanitize_comment, season_number, strip_tags, year_from_unix,
};
use crate::wbi;

const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const REFERER: &str = "https://www.bilibili.com/";
const SEGMENT_MS: u64 = 360_000;
const MATCH_MIN_SCORE: f32 = 20.0;
const MATCH_STRONG_SCORE: f32 = 60.0;
const MAX_QUERIES: usize = 4;

pub struct BilibiliClient {
    base: String,
    agent: ureq::Agent,
}

impl BilibiliClient {
    pub fn new(base: impl Into<String>) -> Self {
        let base = base.into().trim_end_matches('/').to_owned();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(15)))
            .build()
            .into();
        Self { base, agent }
    }

    fn request(&self, url: &str) -> Result<ureq::http::Response<ureq::Body>, DanmakuError> {
        self.agent
            .get(url)
            .header("User-Agent", USER_AGENT)
            .header("Referer", REFERER)
            .call()
            .map_err(|error| DanmakuError::Network(error.to_string()))
    }

    fn get_text(&self, url: &str) -> Result<String, DanmakuError> {
        let mut response = self.request(url)?;
        check_status(&mut response)?;
        response
            .body_mut()
            .read_to_string()
            .map_err(|error| DanmakuError::Network(error.to_string()))
    }

    fn get_bytes(&self, url: &str) -> Result<Vec<u8>, DanmakuError> {
        let mut response = self.request(url)?;
        check_status(&mut response)?;
        response
            .body_mut()
            .read_to_vec()
            .map_err(|error| DanmakuError::Network(error.to_string()))
    }

    /// 拉取当前集弹幕，返回归一化后的批次。
    pub fn fetch(
        &self,
        ctx: &MatchContext,
        cache_dir: &Path,
        force_refresh: bool,
    ) -> Result<DanmakuBatch, DanmakuError> {
        if ctx.episode_type != 0 {
            return Err(DanmakuError::Unsupported(
                "Bilibili 暂不支持特别篇 / OVA 弹幕".to_owned(),
            ));
        }
        let context_cache_key = cache::context_key("bilibili", ctx);
        if !force_refresh {
            if let Some(key) = &context_cache_key {
                if let Some(batch) = cache::load(cache_dir, key, cache::TTL_SECONDS) {
                    return Ok(batch);
                }
            }
        }
        let (season_id, title_hint) = match ctx.manual_ref() {
            Some(manual) => self.resolve_manual(manual)?,
            None => {
                if let Some(season_id) = ctx.manual_bilibili_season_id.filter(|value| *value > 0) {
                    (season_id, None)
                } else if let Some(season_id) =
                    ctx.mapped_bilibili_season_id.filter(|value| *value > 0)
                {
                    (season_id, None)
                } else {
                    let item = self.search_best(ctx)?;
                    let season_id = item
                        .season_id
                        .filter(|value| *value > 0)
                        .or_else(|| item.pgc_season_id.filter(|value| *value > 0))
                        .ok_or_else(|| {
                            DanmakuError::NotFound("Bilibili 搜索结果没有番剧 season_id".to_owned())
                        })?;
                    (
                        season_id,
                        (!item.title.trim().is_empty()).then_some(item.title),
                    )
                }
            }
        };

        let season = self.load_season(season_id)?;
        if season.episodes.is_empty() {
            let title = season
                .title
                .clone()
                .or(title_hint.clone())
                .unwrap_or_else(|| format!("ss{season_id}"));
            return Err(DanmakuError::NotFound(format!(
                "Bilibili《{title}》暂无可播放的正片（可能未开播或版权受限）"
            )));
        }
        let episode = choose_episode(&season.episodes, ctx).ok_or_else(|| {
            let target = ctx.target_episodes().first().copied().unwrap_or(1);
            DanmakuError::NotFound(format!(
                "Bilibili 番剧第 {target} 集未找到，可在弹幕面板手动匹配（ss 号或番剧链接）"
            ))
        })?;
        let cid = episode.cid;
        let cache_key = format!("bilibili-{season_id}-{cid}");
        if !force_refresh {
            if let Some(batch) = cache::load(cache_dir, &cache_key, cache::TTL_SECONDS) {
                return Ok(batch);
            }
        }

        let duration_ms = season.durations.get(&cid).copied().unwrap_or(0);
        let comments = self.fetch_comments(cid, duration_ms)?;
        if comments.is_empty() {
            return Err(DanmakuError::Empty(format!(
                "Bilibili 这一集暂无可显示的弹幕（{}）",
                episode_display_label(ctx, &episode)
            )));
        }
        let title = season
            .title
            .filter(|title| !title.trim().is_empty())
            .or(title_hint)
            .unwrap_or_else(|| "Bilibili".to_owned());
        let batch = DanmakuBatch {
            source: DanmakuSource::Bilibili,
            source_label: DanmakuSource::Bilibili.label().to_owned(),
            title,
            episode_label: episode_display_label(ctx, &episode),
            match_ref: format!("bilibili:{season_id}:{cid}"),
            comments,
            fetched_at: cache::now_secs(),
        };
        cache::save(cache_dir, &cache_key, &batch);
        if let Some(key) = &context_cache_key {
            cache::save(cache_dir, key, &batch);
        }
        Ok(batch)
    }

    /// 按用户输入的关键词搜索作品候选，供面板手动选择标题。
    pub fn search_titles(&self, query: &str) -> Result<Vec<DanmakuTitleCandidate>, DanmakuError> {
        let keyword = query.trim();
        if keyword.is_empty() {
            return Err(DanmakuError::NotFound("请输入要搜索的标题".to_owned()));
        }
        let mixin = self.wbi_mixin()?;
        let mut candidates = Vec::new();
        let mut seen = HashSet::new();
        let mut last_error = None;
        for search_type in ["media_bangumi", "media_ft"] {
            let signed = wbi::sign_query(
                &[("keyword", keyword), ("search_type", search_type)],
                &mixin,
                cache::now_secs(),
            );
            let url = format!("{}/x/web-interface/wbi/search/type?{signed}", self.base);
            match self.get_text(&url).and_then(|body| parse_search(&body)) {
                Ok(items) => {
                    for item in items {
                        let Some(season_id) = item
                            .season_id
                            .filter(|value| *value > 0)
                            .or_else(|| item.pgc_season_id.filter(|value| *value > 0))
                        else {
                            continue;
                        };
                        if !seen.insert(season_id) {
                            continue;
                        }
                        let title = strip_tags(&item.title);
                        if title.is_empty() {
                            continue;
                        }
                        let detail = candidate_detail(&item, &title);
                        candidates.push(DanmakuTitleCandidate {
                            source: DanmakuSource::Bilibili,
                            source_label: DanmakuSource::Bilibili.label().to_owned(),
                            id: season_id,
                            title,
                            detail,
                        });
                        if candidates.len() >= 20 {
                            break;
                        }
                    }
                }
                Err(error) => last_error = Some(error),
            }
            if candidates.len() >= 20 {
                break;
            }
        }
        if candidates.is_empty() {
            if let Some(error) = last_error {
                return Err(error);
            }
        }
        Ok(candidates)
    }

    fn resolve_manual(&self, manual: &str) -> Result<(u64, Option<String>), DanmakuError> {
        match parse_manual_ref(manual)? {
            ManualRef::Season(season_id) => Ok((season_id, None)),
            ManualRef::Media(media_id) => {
                let url = format!("{}/pgc/review/user?media_id={media_id}", self.base);
                let body = self.get_text(&url)?;
                let response: ReviewResponse = serde_json::from_str(&body)
                    .map_err(|error| DanmakuError::Parse(format!("Bilibili 媒体信息：{error}")))?;
                check_api(response.code, response.message.as_deref())?;
                let media = response
                    .result
                    .and_then(|result| result.media)
                    .ok_or_else(|| {
                        DanmakuError::NotFound("Bilibili 没有找到这个 md 号对应的番剧".to_owned())
                    })?;
                let season_id = media.season_id.ok_or_else(|| {
                    DanmakuError::NotFound("Bilibili 没有返回该番剧的 season_id".to_owned())
                })?;
                Ok((
                    season_id,
                    media.title.filter(|title| !title.trim().is_empty()),
                ))
            }
        }
    }

    fn wbi_mixin(&self) -> Result<String, DanmakuError> {
        let body = self.get_text(&format!("{}/x/web-interface/nav", self.base))?;
        let value: Value = serde_json::from_str(&body)
            .map_err(|error| DanmakuError::Parse(format!("Bilibili WBI 密钥：{error}")))?;
        let wbi_img = value
            .pointer("/data/wbi_img")
            .ok_or_else(|| DanmakuError::Parse("Bilibili 没有返回 WBI 密钥".to_owned()))?;
        let img = wbi_img.get("img_url").and_then(Value::as_str).unwrap_or("");
        let sub = wbi_img.get("sub_url").and_then(Value::as_str).unwrap_or("");
        wbi::mixin_key(img, sub)
            .ok_or_else(|| DanmakuError::Parse("Bilibili WBI 密钥格式异常".to_owned()))
    }

    fn search_best(&self, ctx: &MatchContext) -> Result<SearchItem, DanmakuError> {
        let queries: Vec<String> = ctx
            .query_titles()
            .into_iter()
            .filter(|title| normalize_title(title).chars().count() >= 2)
            .take(MAX_QUERIES)
            .collect();
        if queries.is_empty() {
            return Err(DanmakuError::NotFound(
                "没有可用于匹配 Bilibili 的标题".to_owned(),
            ));
        }
        let mixin = self.wbi_mixin()?;
        let mut best: Option<(SearchItem, f32)> = None;
        let mut last_error: Option<DanmakuError> = None;
        for query in &queries {
            for search_type in ["media_bangumi", "media_ft"] {
                let signed = wbi::sign_query(
                    &[("keyword", query.as_str()), ("search_type", search_type)],
                    &mixin,
                    cache::now_secs(),
                );
                let url = format!("{}/x/web-interface/wbi/search/type?{signed}", self.base);
                let items = match self.get_text(&url).and_then(|body| parse_search(&body)) {
                    Ok(items) => items,
                    Err(error) => {
                        last_error = Some(error);
                        continue;
                    }
                };
                for item in items {
                    if let Some(score) = score_search_item(ctx, &item) {
                        if best.as_ref().is_none_or(|(_, current)| score > *current) {
                            best = Some((item, score));
                        }
                    }
                }
            }
            if best
                .as_ref()
                .is_some_and(|(_, score)| *score >= MATCH_STRONG_SCORE)
            {
                break;
            }
        }
        match best {
            Some((item, score)) if score >= MATCH_MIN_SCORE => Ok(item),
            Some((_, score)) => Err(DanmakuError::NotFound(format!(
                "没有找到可靠的 Bilibili 匹配（最高分 {score:.0}），可在弹幕面板手动匹配"
            ))),
            None => Err(last_error.unwrap_or_else(|| {
                DanmakuError::NotFound(
                    "Bilibili 没有找到匹配的作品，可在弹幕面板手动匹配".to_owned(),
                )
            })),
        }
    }

    fn load_season(&self, season_id: u64) -> Result<SeasonData, DanmakuError> {
        let section_result = self.fetch_section(season_id);
        let view_result = self.fetch_view(season_id);
        let section_episodes = match &section_result {
            Ok(episodes) => episodes.clone(),
            Err(_) => Vec::new(),
        };
        let view = match &view_result {
            Ok(view) => Some(view.clone()),
            Err(_) => None,
        };
        if section_episodes.is_empty() && view.is_none() {
            return Err(view_result
                .err()
                .or_else(|| section_result.err())
                .unwrap_or_else(|| DanmakuError::NotFound("Bilibili 番剧信息为空".to_owned())));
        }
        let mut durations = HashMap::new();
        if let Some(view) = &view {
            for episode in &view.episodes {
                if episode.cid > 0 && episode.duration > 0 {
                    durations.entry(episode.cid).or_insert(episode.duration);
                }
            }
        }
        let mut episodes = if !section_episodes.is_empty() {
            section_episodes
        } else {
            view.as_ref()
                .map(|view| {
                    view.episodes
                        .iter()
                        .filter(|episode| episode.cid > 0 && episode.badge != "预告")
                        .map(|episode| Episode {
                            cid: episode.cid,
                            title: episode.title.clone(),
                            long_title: episode.long_title.clone(),
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        };
        episodes.sort_by_key(|episode| episode_number(&episode.title).unwrap_or(u32::MAX));
        Ok(SeasonData {
            title: view.and_then(|view| view.title),
            episodes,
            durations,
        })
    }

    fn fetch_section(&self, season_id: u64) -> Result<Vec<Episode>, DanmakuError> {
        let url = format!("{}/pgc/web/season/section?season_id={season_id}", self.base);
        let body = self.get_text(&url)?;
        parse_section(&body)
    }

    fn fetch_view(&self, season_id: u64) -> Result<ViewData, DanmakuError> {
        let url = format!("{}/pgc/view/web/season?season_id={season_id}", self.base);
        let body = self.get_text(&url)?;
        parse_view(&body)
    }

    fn fetch_comments(
        &self,
        cid: u64,
        duration_ms: u64,
    ) -> Result<Vec<DanmakuComment>, DanmakuError> {
        let max_segments = if duration_ms > 0 {
            ((duration_ms + SEGMENT_MS - 1) / SEGMENT_MS).clamp(1, 72) as u32
        } else {
            24
        };
        let mut comments = Vec::new();
        for index in 1..=max_segments {
            let url = format!(
                "{}/x/v2/dm/web/seg.so?type=1&oid={cid}&segment_index={index}",
                self.base
            );
            let bytes = match self.get_bytes(&url) {
                Ok(bytes) => bytes,
                Err(DanmakuError::Http { status: 404 }) => break,
                Err(error) => return Err(error),
            };
            if bytes.is_empty() {
                break;
            }
            let segment = parse_seg_proto(&bytes)?;
            if segment.is_empty() {
                break;
            }
            comments.extend(segment);
        }
        comments.sort_by(|left, right| left.time_ms.cmp(&right.time_ms));
        Ok(comments)
    }
}

fn check_status(response: &mut ureq::http::Response<ureq::Body>) -> Result<(), DanmakuError> {
    let status = response.status().as_u16();
    if status == 429 {
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse().ok());
        return Err(DanmakuError::RateLimited { retry_after });
    }
    if !(200..300).contains(&status) {
        return Err(DanmakuError::Http { status });
    }
    Ok(())
}

fn check_api(code: Option<i64>, message: Option<&str>) -> Result<(), DanmakuError> {
    match code {
        Some(0) | None => Ok(()),
        Some(-412) | Some(-403) => Err(DanmakuError::RateLimited { retry_after: None }),
        Some(code) => Err(DanmakuError::Network(format!(
            "Bilibili 接口错误 {code}：{}",
            message.unwrap_or("")
        ))),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ManualRef {
    Season(u64),
    Media(u64),
}

fn parse_manual_ref(input: &str) -> Result<ManualRef, DanmakuError> {
    let normalized = input.trim().to_ascii_lowercase();
    let normalized = normalized
        .strip_prefix("bili:")
        .unwrap_or(&normalized)
        .trim();
    static RE: OnceLock<Regex> = OnceLock::new();
    let regex = RE.get_or_init(|| {
        Regex::new(r"(?:^|[^a-z0-9])(ss|md)([0-9]+)").expect("bilibili manual ref regex")
    });
    let Some(captures) = regex.captures(normalized) else {
        return Err(DanmakuError::NotFound(
            "无法识别 B 站匹配内容：请填写 ss46089、md21087073 或番剧链接".to_owned(),
        ));
    };
    let kind = captures.get(1).map(|m| m.as_str()).unwrap_or("");
    let id = captures
        .get(2)
        .and_then(|m| m.as_str().parse::<u64>().ok())
        .filter(|id| *id > 0)
        .ok_or_else(|| DanmakuError::NotFound("B 站匹配内容里的编号无效".to_owned()))?;
    match kind {
        "ss" => Ok(ManualRef::Season(id)),
        "md" => Ok(ManualRef::Media(id)),
        _ => Err(DanmakuError::NotFound(
            "无法识别 B 站匹配内容：请填写 ss46089、md21087073 或番剧链接".to_owned(),
        )),
    }
}

#[derive(Debug, Default, Deserialize)]
struct SearchResponse {
    #[serde(default)]
    code: Option<i64>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    data: Option<SearchData>,
}

#[derive(Debug, Default, Deserialize)]
struct SearchData {
    #[serde(default)]
    result: Vec<SearchItem>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct SearchItem {
    #[serde(default)]
    season_id: Option<u64>,
    #[serde(default)]
    pgc_season_id: Option<u64>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    org_title: String,
    #[serde(default)]
    ep_size: Option<u32>,
    #[serde(default)]
    pubtime: Option<Value>,
    #[serde(default)]
    fix_pubtime_str: String,
    #[serde(default)]
    eps: Vec<SearchEpisode>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct SearchEpisode {
    #[serde(default)]
    release_date: String,
}

#[derive(Debug, Clone, Default)]
struct Episode {
    cid: u64,
    title: String,
    long_title: String,
}

#[derive(Debug, Clone, Default)]
struct ViewData {
    title: Option<String>,
    episodes: Vec<ViewEpisode>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct ViewEpisode {
    #[serde(default)]
    cid: u64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    long_title: String,
    #[serde(default)]
    duration: u64,
    #[serde(default)]
    badge: String,
}

#[derive(Debug, Default, Deserialize)]
struct SectionResponse {
    #[serde(default)]
    code: Option<i64>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    result: Option<SectionResult>,
}

#[derive(Debug, Default, Deserialize)]
struct SectionResult {
    #[serde(default)]
    main_section: Option<SectionBlock>,
}

#[derive(Debug, Default, Deserialize)]
struct SectionBlock {
    #[serde(default)]
    episodes: Vec<SectionEpisode>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct SectionEpisode {
    #[serde(default)]
    cid: u64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    long_title: String,
}

#[derive(Debug, Default, Deserialize)]
struct ViewResponse {
    #[serde(default)]
    code: Option<i64>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    result: Option<ViewResult>,
}

#[derive(Debug, Default, Deserialize)]
struct ViewResult {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    episodes: Vec<ViewEpisode>,
}

#[derive(Debug, Default, Deserialize)]
struct ReviewResponse {
    #[serde(default)]
    code: Option<i64>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    result: Option<ReviewResult>,
}

#[derive(Debug, Default, Deserialize)]
struct ReviewResult {
    #[serde(default)]
    media: Option<ReviewMedia>,
}

#[derive(Debug, Default, Deserialize)]
struct ReviewMedia {
    #[serde(default)]
    season_id: Option<u64>,
    #[serde(default)]
    title: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct SeasonData {
    title: Option<String>,
    episodes: Vec<Episode>,
    durations: HashMap<u64, u64>,
}

fn parse_search(body: &str) -> Result<Vec<SearchItem>, DanmakuError> {
    let response: SearchResponse = serde_json::from_str(body)
        .map_err(|error| DanmakuError::Parse(format!("Bilibili 搜索：{error}")))?;
    check_api(response.code, response.message.as_deref())?;
    Ok(response.data.map(|data| data.result).unwrap_or_default())
}

fn parse_section(body: &str) -> Result<Vec<Episode>, DanmakuError> {
    let response: SectionResponse = serde_json::from_str(body)
        .map_err(|error| DanmakuError::Parse(format!("Bilibili 分集：{error}")))?;
    check_api(response.code, response.message.as_deref())?;
    let episodes = response
        .result
        .and_then(|result| result.main_section)
        .map(|section| section.episodes)
        .unwrap_or_default();
    Ok(episodes
        .into_iter()
        .filter(|episode| episode.cid > 0)
        .map(|episode| Episode {
            cid: episode.cid,
            title: episode.title,
            long_title: episode.long_title,
        })
        .collect())
}

fn parse_view(body: &str) -> Result<ViewData, DanmakuError> {
    let response: ViewResponse = serde_json::from_str(body)
        .map_err(|error| DanmakuError::Parse(format!("Bilibili 番剧详情：{error}")))?;
    check_api(response.code, response.message.as_deref())?;
    let result = response.result.unwrap_or_default();
    Ok(ViewData {
        title: result.title.filter(|title| !title.trim().is_empty()),
        episodes: result.episodes,
    })
}

fn is_dub_title(titles: &[String]) -> bool {
    const MARKERS: &[&str] = &["中配", "中文配音", "国语", "粤语", "粤配", "配音版"];
    titles
        .iter()
        .any(|title| MARKERS.iter().any(|marker| title.contains(marker)))
}

fn item_search_year(item: &SearchItem) -> Option<u32> {
    if let Some(year) = item
        .eps
        .iter()
        .find_map(|episode| parse_year_prefix(&episode.release_date))
    {
        return Some(year);
    }
    if let Some(year) = extract_year(&item.fix_pubtime_str) {
        return Some(year);
    }
    match item.pubtime.as_ref()? {
        Value::Number(number) => {
            let raw = number.as_i64()?;
            let seconds = if raw > 1_000_000_000_000 {
                raw / 1000
            } else {
                raw
            };
            year_from_unix(seconds)
        }
        Value::String(text) => parse_year_prefix(text).or_else(|| extract_year(text)),
        _ => None,
    }
}

fn candidate_detail(item: &SearchItem, title: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(year) = item_search_year(item) {
        parts.push(year.to_string());
    }
    let count = item
        .ep_size
        .filter(|count| *count > 0)
        .or_else(|| (!item.eps.is_empty()).then_some(item.eps.len() as u32));
    if let Some(count) = count {
        parts.push(format!("全 {count} 集"));
    }
    let org_title = strip_tags(&item.org_title);
    if !org_title.is_empty() && org_title != title {
        parts.push(format!("原名：{org_title}"));
    }
    parts.join(" · ")
}

fn score_search_item(ctx: &MatchContext, item: &SearchItem) -> Option<f32> {
    if item.season_id.unwrap_or(0) == 0 && item.pgc_season_id.unwrap_or(0) == 0 {
        return None;
    }
    let candidate_titles: Vec<String> = [strip_tags(&item.title), strip_tags(&item.org_title)]
        .into_iter()
        .filter(|title| !title.is_empty())
        .collect();
    if candidate_titles.is_empty() {
        return None;
    }
    let queries = ctx.query_titles();
    if queries.is_empty() {
        return None;
    }
    let mut score = best_title_similarity(&candidate_titles, &queries) * 100.0;

    let expected = expected_season(&queries);
    let candidate_season = candidate_titles
        .iter()
        .find_map(|title| season_number(title));
    match (expected, candidate_season) {
        (Some(expected), Some(candidate)) if expected == candidate => score += 8.0,
        (Some(_), Some(_)) => score -= 50.0,
        (Some(expected), None) if expected == 1 => {}
        (Some(_), None) => score -= 35.0,
        (None, Some(candidate)) if candidate > 1 => score -= 25.0,
        _ => {}
    }

    if let (Some(ctx_year), Some(candidate_year)) = (ctx.year, item_search_year(item)) {
        let diff = ctx_year.abs_diff(candidate_year);
        score += match diff {
            0 => 12.0,
            1 => 5.0,
            2 => 0.0,
            _ => -12.0,
        };
    }

    let target = ctx.target_episodes().first().copied().unwrap_or(1);
    let candidate_count = item
        .ep_size
        .filter(|count| *count > 0)
        .or_else(|| (!item.eps.is_empty()).then_some(item.eps.len() as u32));
    if let Some(count) = candidate_count {
        if target > count {
            return None;
        }
        if ctx.total_episodes.is_some_and(|total| total == count) {
            score += 6.0;
        }
    }

    if is_dub_title(&candidate_titles) && !is_dub_title(&queries) {
        score -= 18.0;
    }
    Some(score)
}

fn episode_number(title: &str) -> Option<u32> {
    let trimmed = title.trim();
    if let Ok(value) = trimmed.parse::<u32>() {
        return (value > 0).then_some(value);
    }
    let digits: String = trimmed.chars().filter(char::is_ascii_digit).collect();
    let only_episode_markers = trimmed
        .chars()
        .all(|ch| ch.is_ascii_digit() || matches!(ch, '第' | '话' | '話' | '集' | '期'));
    if only_episode_markers && !digits.is_empty() && digits.len() <= 3 {
        digits.parse::<u32>().ok().filter(|value| *value > 0)
    } else {
        None
    }
}

fn choose_episode(episodes: &[Episode], ctx: &MatchContext) -> Option<Episode> {
    let targets = ctx.target_episodes();
    for target in &targets {
        if let Some(episode) = episodes
            .iter()
            .find(|episode| episode_number(&episode.title) == Some(*target))
        {
            return Some(episode.clone());
        }
    }
    if episodes.len() == 1 && targets.iter().any(|target| *target <= 1) {
        return Some(episodes[0].clone());
    }
    if let Some(target) = targets.first() {
        let index = *target as usize;
        if (1..=episodes.len()).contains(&index) {
            return Some(episodes[index - 1].clone());
        }
    }
    None
}

fn episode_display_label(ctx: &MatchContext, episode: &Episode) -> String {
    let base = if ctx.episode_label.trim().is_empty() {
        format!("第 {} 集", episode_number(&episode.title).unwrap_or(1))
    } else {
        ctx.episode_label.trim().to_owned()
    };
    if episode.long_title.trim().is_empty() {
        base
    } else {
        format!("{base} · {}", episode.long_title.trim())
    }
}

#[cfg(test)]
fn push_varint(buffer: &mut Vec<u8>, mut value: u64) {
    loop {
        let mut byte = (value & 0x7f) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        buffer.push(byte);
        if value == 0 {
            break;
        }
    }
}

#[cfg(test)]
fn push_bytes_field(buffer: &mut Vec<u8>, field: u32, bytes: &[u8]) {
    push_varint(buffer, ((field << 3) | 2) as u64);
    push_varint(buffer, bytes.len() as u64);
    buffer.extend_from_slice(bytes);
}

#[cfg(test)]
fn push_uint_field(buffer: &mut Vec<u8>, field: u32, value: u64) {
    push_varint(buffer, ((field << 3) | 0) as u64);
    push_varint(buffer, value);
}

fn read_varint(bytes: &[u8], position: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    let mut shift = 0u32;
    loop {
        let byte = *bytes.get(*position)?;
        *position += 1;
        if shift >= 64 {
            return None;
        }
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
        shift += 7;
    }
}

fn skip_field(bytes: &[u8], position: &mut usize, wire_type: u64) -> Option<()> {
    match wire_type {
        0 => {
            read_varint(bytes, position)?;
        }
        1 => {
            *position = position.checked_add(8)?;
        }
        2 => {
            let length = read_varint(bytes, position)? as usize;
            *position = position.checked_add(length)?;
        }
        5 => {
            *position = position.checked_add(4)?;
        }
        _ => return None,
    }
    (*position <= bytes.len()).then_some(())
}

fn parse_seg_elem(bytes: &[u8]) -> Option<DanmakuComment> {
    let mut position = 0usize;
    let mut progress_ms = 0u64;
    let mut mode = 0u64;
    let mut color = 0u32;
    let mut text = String::new();
    while position < bytes.len() {
        let tag = read_varint(bytes, &mut position)?;
        let field = tag >> 3;
        let wire = tag & 7;
        match (field, wire) {
            (2, 0) => progress_ms = read_varint(bytes, &mut position)?,
            (3, 0) => mode = read_varint(bytes, &mut position)?,
            (5, 0) => color = read_varint(bytes, &mut position)? as u32,
            (7, 2) => {
                let length = read_varint(bytes, &mut position)? as usize;
                let end = position.checked_add(length)?;
                let slice = bytes.get(position..end)?;
                text = String::from_utf8_lossy(slice).into_owned();
                position = end;
            }
            _ => skip_field(bytes, &mut position, wire)?,
        }
    }
    let mode = match mode {
        1 | 2 | 3 => DanmakuMode::Scroll,
        4 => DanmakuMode::Bottom,
        5 => DanmakuMode::Top,
        _ => return None,
    };
    let text = sanitize_comment(&text);
    if text.is_empty() {
        return None;
    }
    Some(DanmakuComment {
        time_ms: progress_ms.min(u32::MAX as u64) as u32,
        mode,
        color: crate::text::color_from_rgb(color),
        text,
    })
}

fn parse_seg_proto(bytes: &[u8]) -> Result<Vec<DanmakuComment>, DanmakuError> {
    let mut position = 0usize;
    let mut comments = Vec::new();
    while position < bytes.len() {
        let tag = read_varint(bytes, &mut position)
            .ok_or_else(|| DanmakuError::Parse("Bilibili 弹幕分片标签损坏".to_owned()))?;
        let field = tag >> 3;
        let wire = tag & 7;
        if field == 1 && wire == 2 {
            let length = read_varint(bytes, &mut position)
                .ok_or_else(|| DanmakuError::Parse("Bilibili 弹幕分片长度损坏".to_owned()))?
                as usize;
            let end = position
                .checked_add(length)
                .filter(|end| *end <= bytes.len())
                .ok_or_else(|| DanmakuError::Parse("Bilibili 弹幕分片越界".to_owned()))?;
            if let Some(comment) = parse_seg_elem(&bytes[position..end]) {
                comments.push(comment);
            }
            position = end;
        } else {
            skip_field(bytes, &mut position, wire)
                .ok_or_else(|| DanmakuError::Parse("Bilibili 弹幕分片字段损坏".to_owned()))?;
        }
    }
    Ok(comments)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> MatchContext {
        MatchContext {
            subject_id: 400602,
            episode_id: 1227087,
            episode: 1.0,
            source_episode: 1,
            episode_type: 0,
            subject_title: "葬送的芙莉莲".to_owned(),
            episode_label: "第 1 集".to_owned(),
            titles: vec!["葬送的芙莉莲".to_owned(), "葬送のフリーレン".to_owned()],
            year: Some(2023),
            total_episodes: Some(28),
            manual: None,
            ..Default::default()
        }
    }

    fn search_item(
        season_id: u64,
        title: &str,
        org_title: &str,
        release_date: &str,
        ep_size: u32,
    ) -> SearchItem {
        SearchItem {
            season_id: Some(season_id),
            title: title.to_owned(),
            org_title: org_title.to_owned(),
            ep_size: Some(ep_size),
            eps: vec![SearchEpisode {
                release_date: release_date.to_owned(),
            }],
            ..Default::default()
        }
    }

    #[test]
    fn picks_base_version_over_dub_and_other_season() {
        let ctx = context();
        let normal = search_item(
            46089,
            "<em class=\"keyword\">葬送的芙莉莲</em>",
            "葬送のフリーレン",
            "2023-09-29",
            28,
        );
        let dub = search_item(
            102261,
            "<em class=\"keyword\">葬送的芙莉莲</em> 中配版",
            "葬送のフリーレン",
            "2023-09-29",
            28,
        );
        let normal_score = score_search_item(&ctx, &normal).expect("normal score");
        let dub_score = score_search_item(&ctx, &dub).expect("dub score");
        assert!(normal_score > dub_score, "{normal_score} <= {dub_score}");
        assert!(normal_score >= MATCH_MIN_SCORE);

        let second = MatchContext {
            subject_title: "我独自升级 第二季".to_owned(),
            titles: vec!["我独自升级 第二季".to_owned()],
            year: Some(2025),
            total_episodes: Some(13),
            ..Default::default()
        };
        let season_one = search_item(
            47211,
            "<em class=\"keyword\">我独自升级</em>",
            "俺だけレベルアップな件",
            "2024-01-06",
            12,
        );
        let season_two = search_item(
            80763,
            "<em class=\"keyword\">我独自升级</em> 第二季 -起于暗影-",
            "俺だけレベルアップな件Season 2 -Arise from the Shadow-",
            "2025-01-04",
            13,
        );
        let one = score_search_item(&second, &season_one).expect("s1");
        let two = score_search_item(&second, &season_two).expect("s2");
        assert!(two > one + 30.0, "s2={two} s1={one}");
    }

    #[test]
    fn parses_manual_refs() {
        assert_eq!(
            parse_manual_ref("ss46089").expect("ss"),
            ManualRef::Season(46089)
        );
        assert_eq!(
            parse_manual_ref("https://www.bilibili.com/bangumi/play/ss46089?spm=x").expect("url"),
            ManualRef::Season(46089)
        );
        assert_eq!(
            parse_manual_ref("bili:md21087073").expect("md"),
            ManualRef::Media(21087073)
        );
        assert!(parse_manual_ref("ep779775").is_err());
    }

    #[test]
    fn chooses_main_episode_by_number_and_rejects_missing() {
        let episodes = vec![
            Episode {
                cid: 30,
                title: "3".to_owned(),
                long_title: "第三话".to_owned(),
            },
            Episode {
                cid: 10,
                title: "1".to_owned(),
                long_title: "第一话".to_owned(),
            },
            Episode {
                cid: 20,
                title: "2".to_owned(),
                long_title: "第二话".to_owned(),
            },
        ];
        let ctx = context();
        let chosen = choose_episode(&episodes, &ctx).expect("episode");
        assert_eq!(chosen.cid, 10);
        let missing = MatchContext {
            episode: 9.0,
            source_episode: 9,
            ..context()
        };
        assert!(choose_episode(&episodes, &missing).is_none());
    }

    #[test]
    fn parses_seg_protobuf_fields_and_skips_unknown_modes() {
        let mut elem = Vec::new();
        push_uint_field(&mut elem, 1, 42);
        push_uint_field(&mut elem, 2, 1500);
        push_uint_field(&mut elem, 3, 1);
        push_uint_field(&mut elem, 5, 0xFFFFFF);
        push_bytes_field(&mut elem, 7, "你好".as_bytes());
        let mut elem_unknown = Vec::new();
        push_uint_field(&mut elem_unknown, 3, 7);
        push_bytes_field(&mut elem_unknown, 7, "高级弹幕".as_bytes());
        let mut top = Vec::new();
        push_bytes_field(&mut top, 1, &elem);
        push_bytes_field(&mut top, 1, &elem_unknown);
        let comments = parse_seg_proto(&top).expect("parse");
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].time_ms, 1500);
        assert_eq!(comments[0].mode, DanmakuMode::Scroll);
        assert_eq!(comments[0].color, "#FFFFFF");
        assert_eq!(comments[0].text, "你好");
    }

    #[test]
    fn parses_search_and_section_payloads() {
        let body = r#"{"code":0,"data":{"result":[{"season_id":46089,"title":"<em>葬送的芙莉莲</em>","org_title":"葬送のフリーレン","eps":[{"release_date":"2023-09-29"}]}]}}"#;
        let items = parse_search(body).expect("search");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].season_id, Some(46089));

        let section = r#"{"code":0,"result":{"main_section":{"episodes":[{"cid":11,"title":"1","long_title":"冒险的结束"},{"cid":12,"title":"2","long_title":"第二话"}]}}}"#;
        let episodes = parse_section(section).expect("section");
        assert_eq!(episodes.len(), 2);
        assert_eq!(episodes[0].cid, 11);

        let view = r#"{"code":0,"result":{"title":"葬送的芙莉莲","episodes":[{"cid":11,"title":"1","long_title":"冒险的结束","duration":1559933,"badge":""},{"cid":99,"title":"2","badge":"预告","duration":1000}]}}"#;
        let view = parse_view(view).expect("view");
        assert_eq!(view.title.as_deref(), Some("葬送的芙莉莲"));
        assert_eq!(view.episodes.len(), 2);
    }

    #[test]
    fn errors_on_bilibili_code() {
        let error = parse_search(r#"{"code":-412,"message":"risk"}"#).unwrap_err();
        assert!(matches!(error, DanmakuError::RateLimited { .. }));
    }

    #[test]
    fn fetches_parses_and_caches_a_realistic_flow() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let nav = server.mock(|when, then| {
            when.method(GET).path("/x/web-interface/nav");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"code":-101,"data":{"wbi_img":{"img_url":"https://i0.hdslb.com/bfs/wbi/7cd084941338484aae1ad9425b84077c.png","sub_url":"https://i0.hdslb.com/bfs/wbi/4932caff0ff746eab6f01bf08b70ac45.png"}}}"#,
                );
        });
        let search = server.mock(|when, then| {
            when.method(GET).path("/x/web-interface/wbi/search/type");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"code":0,"data":{"result":[{"season_id":46089,"title":"<em class=\"keyword\">葬送的芙莉莲</em>","org_title":"葬送のフリーレン","ep_size":28,"eps":[{"release_date":"2023-09-29"}]}]}}"#,
                );
        });
        let section = server.mock(|when, then| {
            when.method(GET).path("/pgc/web/season/section");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"code":0,"result":{"main_section":{"episodes":[{"cid":1339446971,"title":"1","long_title":"冒险的结束"}]}}}"#,
                );
        });
        let view = server.mock(|when, then| {
            when.method(GET).path("/pgc/view/web/season");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"code":0,"result":{"title":"葬送的芙莉莲","episodes":[{"cid":1339446971,"title":"1","long_title":"冒险的结束","duration":300000,"badge":""}]}}"#,
                );
        });
        let mut elem = Vec::new();
        push_uint_field(&mut elem, 2, 1200);
        push_uint_field(&mut elem, 3, 1);
        push_uint_field(&mut elem, 5, 0xFF0000);
        push_bytes_field(&mut elem, 7, "测试弹幕".as_bytes());
        let mut proto = Vec::new();
        push_bytes_field(&mut proto, 1, &elem);
        let segment_body = proto.clone();
        let segment = server.mock(|when, then| {
            when.method(GET).path("/x/v2/dm/web/seg.so");
            then.status(200)
                .header("content-type", "application/octet-stream")
                .body(segment_body);
        });

        let cache = tempfile::tempdir().expect("tempdir");
        let client = BilibiliClient::new(server.base_url());
        let batch = client
            .fetch(&context(), cache.path(), false)
            .expect("fetch");
        assert_eq!(nav.calls(), 1);
        assert_eq!(search.calls(), 2);
        assert_eq!(section.calls(), 1);
        assert_eq!(view.calls(), 1);
        assert_eq!(segment.calls(), 1);
        assert_eq!(batch.source, DanmakuSource::Bilibili);
        assert_eq!(batch.title, "葬送的芙莉莲");
        assert_eq!(batch.match_ref, "bilibili:46089:1339446971");
        assert!(batch.episode_label.contains("冒险的结束"));
        assert_eq!(batch.comments.len(), 1);
        assert_eq!(batch.comments[0].time_ms, 1200);
        assert_eq!(batch.comments[0].mode, DanmakuMode::Scroll);
        assert_eq!(batch.comments[0].color, "#FF0000");
        assert_eq!(batch.comments[0].text, "测试弹幕");

        let cached = client
            .fetch(&context(), cache.path(), false)
            .expect("cached");
        assert_eq!(cached, batch);
        assert_eq!(nav.calls(), 1);
        assert_eq!(search.calls(), 2);
        assert_eq!(section.calls(), 1);
        assert_eq!(view.calls(), 1);
        assert_eq!(segment.calls(), 1);

        let refreshed = client
            .fetch(&context(), cache.path(), true)
            .expect("refreshed");
        assert_eq!(refreshed.comments.len(), 1);
        assert_eq!(nav.calls(), 2);
        assert_eq!(search.calls(), 4);
        assert_eq!(section.calls(), 2);
        assert_eq!(view.calls(), 2);
        assert_eq!(segment.calls(), 2);
    }

    #[test]
    fn mapped_season_skips_wbi_search() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let nav = server.mock(|when, then| {
            when.method(GET).path("/x/web-interface/nav");
            then.status(200).body("{}");
        });
        let search = server.mock(|when, then| {
            when.method(GET).path("/x/web-interface/wbi/search/type");
            then.status(200).body("{}");
        });
        let section = server.mock(|when, then| {
            when.method(GET).path("/pgc/web/season/section");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"code":0,"result":{"main_section":{"episodes":[{"cid":1339446971,"title":"1","long_title":"冒险的结束"}]}}}"#,
                );
        });
        let view = server.mock(|when, then| {
            when.method(GET).path("/pgc/view/web/season");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"code":0,"result":{"title":"葬送的芙莉莲","episodes":[{"cid":1339446971,"title":"1","long_title":"冒险的结束","duration":300000,"badge":""}]}}"#,
                );
        });
        let mut elem = Vec::new();
        push_uint_field(&mut elem, 2, 500);
        push_uint_field(&mut elem, 3, 1);
        push_bytes_field(&mut elem, 7, "映射命中".as_bytes());
        let mut proto = Vec::new();
        push_bytes_field(&mut proto, 1, &elem);
        let segment = server.mock(|when, then| {
            when.method(GET).path("/x/v2/dm/web/seg.so");
            then.status(200)
                .header("content-type", "application/octet-stream")
                .body(proto);
        });

        let mut ctx = context();
        ctx.mapped_bilibili_season_id = Some(46089);
        let cache = tempfile::tempdir().expect("tempdir");
        let client = BilibiliClient::new(server.base_url());
        let batch = client.fetch(&ctx, cache.path(), false).expect("fetch");
        assert_eq!(nav.calls(), 0);
        assert_eq!(search.calls(), 0);
        assert_eq!(section.calls(), 1);
        assert_eq!(view.calls(), 1);
        assert_eq!(segment.calls(), 1);
        assert_eq!(batch.match_ref, "bilibili:46089:1339446971");
        assert_eq!(batch.comments[0].text, "映射命中");
    }

    #[test]
    fn manual_match_overrides_mapped_season() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let section = server.mock(|when, then| {
            when.method(GET)
                .path("/pgc/web/season/section")
                .query_param("season_id", "46089");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"code":0,"result":{"main_section":{"episodes":[{"cid":1339446971,"title":"1","long_title":"冒险的结束"}]}}}"#,
                );
        });
        let view = server.mock(|when, then| {
            when.method(GET)
                .path("/pgc/view/web/season")
                .query_param("season_id", "46089");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"code":0,"result":{"title":"葬送的芙莉莲","episodes":[{"cid":1339446971,"title":"1","long_title":"冒险的结束","duration":300000,"badge":""}]}}"#,
                );
        });
        let mut elem = Vec::new();
        push_uint_field(&mut elem, 2, 700);
        push_uint_field(&mut elem, 3, 1);
        push_bytes_field(&mut elem, 7, "手动优先".as_bytes());
        let mut proto = Vec::new();
        push_bytes_field(&mut proto, 1, &elem);
        let segment = server.mock(|when, then| {
            when.method(GET).path("/x/v2/dm/web/seg.so");
            then.status(200)
                .header("content-type", "application/octet-stream")
                .body(proto);
        });

        let mut ctx = context();
        ctx.mapped_bilibili_season_id = Some(999_999);
        ctx.manual = Some("ss46089".to_owned());
        let cache = tempfile::tempdir().expect("tempdir");
        let client = BilibiliClient::new(server.base_url());
        let batch = client.fetch(&ctx, cache.path(), false).expect("fetch");
        assert_eq!(section.calls(), 1);
        assert_eq!(view.calls(), 1);
        assert_eq!(segment.calls(), 1);
        assert_eq!(batch.match_ref, "bilibili:46089:1339446971");
        assert_eq!(batch.comments[0].text, "手动优先");
    }

    fn segment_proto(time_ms: u64, text: &str) -> Vec<u8> {
        let mut elem = Vec::new();
        push_uint_field(&mut elem, 2, time_ms);
        push_uint_field(&mut elem, 3, 1);
        push_uint_field(&mut elem, 5, 0xFFFFFF);
        push_bytes_field(&mut elem, 7, text.as_bytes());
        let mut proto = Vec::new();
        push_bytes_field(&mut proto, 1, &elem);
        proto
    }

    #[test]
    fn search_titles_returns_candidates_and_dedupes_season_ids() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let nav = server.mock(|when, then| {
            when.method(GET).path("/x/web-interface/nav");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"code":0,"data":{"wbi_img":{"img_url":"https://i0.hdslb.com/bfs/wbi/7cd084941338484aae1ad9425b84077c.png","sub_url":"https://i0.hdslb.com/bfs/wbi/4932caff0ff746eab6f01bf08b70ac45.png"}}}"#,
                );
        });
        let bangumi = server.mock(|when, then| {
            when.method(GET)
                .path("/x/web-interface/wbi/search/type")
                .query_param("search_type", "media_bangumi");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"code":0,"data":{"result":[{"season_id":46089,"title":"<em class=\"keyword\">葬送的芙莉莲</em>","org_title":"葬送のフリーレン","ep_size":28,"eps":[{"release_date":"2023-09-29"}]},{"title":"<em class=\"keyword\">没有编号</em>","org_title":"NO ID"}]}}"#,
                );
        });
        let ft = server.mock(|when, then| {
            when.method(GET)
                .path("/x/web-interface/wbi/search/type")
                .query_param("search_type", "media_ft");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"code":0,"data":{"result":[{"season_id":46089,"title":"<em class=\"keyword\">重复条目</em>","org_title":"重複","ep_size":28},{"pgc_season_id":80763,"title":"<em class=\"keyword\">我独自升级</em> 第二季 -起于暗影-","org_title":"俺だけレベルアップな件Season 2 -Arise from the Shadow-","ep_size":13,"eps":[{"release_date":"2025-01-04"}]}]}}"#,
                );
        });

        let client = BilibiliClient::new(server.base_url());
        let candidates = client.search_titles("葬送的芙莉莲").expect("search");
        assert_eq!(nav.calls(), 1);
        assert_eq!(bangumi.calls(), 1);
        assert_eq!(ft.calls(), 1);
        assert_eq!(candidates.len(), 2, "{candidates:?}");
        assert_eq!(
            candidates[0],
            DanmakuTitleCandidate {
                source: DanmakuSource::Bilibili,
                source_label: "Bilibili".to_owned(),
                id: 46089,
                title: "葬送的芙莉莲".to_owned(),
                detail: "2023 · 全 28 集 · 原名：葬送のフリーレン".to_owned(),
            }
        );
        assert_eq!(
            candidates[1],
            DanmakuTitleCandidate {
                source: DanmakuSource::Bilibili,
                source_label: "Bilibili".to_owned(),
                id: 80763,
                title: "我独自升级 第二季 -起于暗影-".to_owned(),
                detail:
                    "2025 · 全 13 集 · 原名：俺だけレベルアップな件Season 2 -Arise from the Shadow-"
                        .to_owned(),
            }
        );
        assert_eq!(candidates.iter().filter(|item| item.id == 46089).count(), 1);

        let blank = client.search_titles("   ").unwrap_err();
        assert!(matches!(blank, DanmakuError::NotFound(_)));
        assert_eq!(nav.calls(), 1);
        assert_eq!(bangumi.calls(), 1);
        assert_eq!(ft.calls(), 1);
    }

    #[test]
    fn manual_title_overrides_mapped_season() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let nav = server.mock(|when, then| {
            when.method(GET).path("/x/web-interface/nav");
            then.status(200).body("{}");
        });
        let search = server.mock(|when, then| {
            when.method(GET).path("/x/web-interface/wbi/search/type");
            then.status(200).body("{}");
        });
        let mapped_section = server.mock(|when, then| {
            when.method(GET)
                .path("/pgc/web/season/section")
                .query_param("season_id", "80763");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"code":0,"result":{"main_section":{"episodes":[{"cid":807630001,"title":"1","long_title":"映射集"}]}}}"#,
                );
        });
        let mapped_view = server.mock(|when, then| {
            when.method(GET)
                .path("/pgc/view/web/season")
                .query_param("season_id", "80763");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"code":0,"result":{"title":"我独自升级 第二季","episodes":[{"cid":807630001,"title":"1","long_title":"映射集","duration":300000,"badge":""}]}}"#,
                );
        });
        let section = server.mock(|when, then| {
            when.method(GET)
                .path("/pgc/web/season/section")
                .query_param("season_id", "46089");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"code":0,"result":{"main_section":{"episodes":[{"cid":1339446971,"title":"1","long_title":"冒险的结束"}]}}}"#,
                );
        });
        let view = server.mock(|when, then| {
            when.method(GET)
                .path("/pgc/view/web/season")
                .query_param("season_id", "46089");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"code":0,"result":{"title":"葬送的芙莉莲","episodes":[{"cid":1339446971,"title":"1","long_title":"冒险的结束","duration":300000,"badge":""}]}}"#,
                );
        });
        let segment = server.mock(|when, then| {
            when.method(GET)
                .path("/x/v2/dm/web/seg.so")
                .query_param("oid", "1339446971");
            then.status(200)
                .header("content-type", "application/octet-stream")
                .body(segment_proto(900, "手动标题优先"));
        });

        let mut ctx = context();
        ctx.manual_bilibili_season_id = Some(46089);
        ctx.mapped_bilibili_season_id = Some(80763);
        let cache = tempfile::tempdir().expect("tempdir");
        let client = BilibiliClient::new(server.base_url());
        let batch = client.fetch(&ctx, cache.path(), false).expect("fetch");

        assert_eq!(nav.calls(), 0);
        assert_eq!(search.calls(), 0);
        assert_eq!(mapped_section.calls(), 0);
        assert_eq!(mapped_view.calls(), 0);
        assert_eq!(section.calls(), 1);
        assert_eq!(view.calls(), 1);
        assert_eq!(segment.calls(), 1);
        assert_eq!(batch.match_ref, "bilibili:46089:1339446971");
        assert_eq!(batch.title, "葬送的芙莉莲");
        assert!(batch.episode_label.contains("冒险的结束"));
        assert_eq!(batch.comments.len(), 1);
        assert_eq!(batch.comments[0].time_ms, 900);
        assert_eq!(batch.comments[0].text, "手动标题优先");
    }
}
