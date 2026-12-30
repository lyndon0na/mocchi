//! 巴哈姆特動畫瘋：搜索 → 分集 → 弹幕（免登录 JSON API）。

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use regex::Regex;
use serde::Deserialize;

use crate::cache;
use crate::error::DanmakuError;
use crate::model::{
    DanmakuBatch, DanmakuComment, DanmakuMode, DanmakuSource, DanmakuTitleCandidate, MatchContext,
};
use crate::text::{
    best_title_similarity, has_kana, normalize_title, parse_hex_color, percent_encode,
    sanitize_comment, season_number, strip_baha_episode_suffix,
};

const USER_AGENT: &str =
    "Anime/2.29.2 (7N5749MM3F.tw.com.gamer.anime; build:972; iOS 26.0.0) Alamofire/5.6.4";
const REFERER: &str = "https://ani.gamer.com.tw/";
const MATCH_MIN_SCORE: f32 = 12.0;
const MATCH_STRONG_SCORE: f32 = 55.0;
const MAX_QUERIES: usize = 6;
/// 搜索结果明显是“当前季列表”之类的宽泛结果时的数量门槛。
const NOISY_RESULT_LIMIT: usize = 20;
/// 宽泛结果里 / 中文标题查询下，候选标题必须达到的字面相似度下限。
const TITLE_ANCHOR_SIMILARITY: f32 = 0.35;
/// 简繁 / 日文汉字差异下按共同字符判定的下限。
const SCRIPT_ANCHOR_SIMILARITY: f32 = 0.25;
/// 同位置共同字符至少达到两个，避免四字标题只重合一个常见字就误配。
const SCRIPT_ANCHOR_MIN_ALIGNED: usize = 2;
/// 只有接近精确的标题才跳过后续别名查询；最低准入门槛不能当作高置信度。
const CONFIDENT_TITLE_SIMILARITY: f32 = 0.75;
/// 巴哈匹配规则变化后忽略旧上下文缓存；B 站缓存不受影响。
const CONTEXT_CACHE_VERSION: u32 = 3;

pub struct BahamutClient {
    base: String,
    agent: ureq::Agent,
}

impl BahamutClient {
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
            .header("Accept", "application/json")
            .call()
            .map_err(|error| DanmakuError::Network(error.to_string()))
    }

    fn get_text(&self, url: &str) -> Result<String, DanmakuError> {
        let mut response = self.request(url)?;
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
        response
            .body_mut()
            .read_to_string()
            .map_err(|error| DanmakuError::Network(error.to_string()))
    }

    pub fn fetch(
        &self,
        ctx: &MatchContext,
        cache_dir: &Path,
        force_refresh: bool,
    ) -> Result<DanmakuBatch, DanmakuError> {
        if ctx.episode_type != 0
            && ctx.manual_ref().is_none()
            && ctx.manual_bahamut_video_sn.is_none()
        {
            return Err(DanmakuError::Unsupported(
                "巴哈姆特特别篇 / OVA 需要手动匹配视频 sn".to_owned(),
            ));
        }
        let context_cache_key =
            cache::versioned_context_key("bahamut", CONTEXT_CACHE_VERSION, ctx);
        if !force_refresh {
            if let Some(key) = &context_cache_key {
                if let Some(batch) = cache::load(cache_dir, key, cache::TTL_SECONDS) {
                    return Ok(batch);
                }
            }
        }
        let (episode_video_sn, title, episode_label) = match ctx.manual_ref() {
            Some(manual) => {
                let video_sn = parse_manual_ref(manual).ok_or_else(|| {
                    DanmakuError::NotFound(
                        "无法识别巴哈匹配内容：请填 baha:35242 或 animeVideo.php?sn=35242"
                            .to_owned(),
                    )
                })?;
                self.resolve_manual(video_sn, ctx)?
            }
            None => self.resolve_auto(ctx)?,
        };
        let cache_key = format!("bahamut-{episode_video_sn}");
        if !force_refresh {
            if let Some(batch) = cache::load(cache_dir, &cache_key, cache::TTL_SECONDS) {
                return Ok(batch);
            }
        }
        let comments = self.fetch_comments(episode_video_sn)?;
        if comments.is_empty() {
            return Err(DanmakuError::Empty(format!(
                "巴哈姆特这一集暂无可显示的弹幕（{episode_label}）"
            )));
        }
        let batch = DanmakuBatch {
            source: DanmakuSource::Bahamut,
            source_label: DanmakuSource::Bahamut.label().to_owned(),
            title: if title.trim().is_empty() {
                "巴哈姆特動畫瘋".to_owned()
            } else {
                title
            },
            episode_label,
            match_ref: format!("bahamut:{episode_video_sn}"),
            comments,
            fetched_at: cache::now_secs(),
        };
        cache::save(cache_dir, &cache_key, &batch);
        if let Some(key) = &context_cache_key {
            cache::save(cache_dir, key, &batch);
        }
        Ok(batch)
    }

    fn resolve_manual(
        &self,
        video_sn: u64,
        ctx: &MatchContext,
    ) -> Result<(u64, String, String), DanmakuError> {
        let video = self.fetch_video(video_sn)?;
        let title = strip_baha_episode_suffix(&video.anime_title);
        let label = if let Some(number) = video.episode_number {
            format!("第 {number} 集")
        } else if !ctx.episode_label.trim().is_empty() {
            ctx.episode_label.trim().to_owned()
        } else {
            "手动匹配".to_owned()
        };
        Ok((video_sn, title, label))
    }

    fn resolve_auto(&self, ctx: &MatchContext) -> Result<(u64, String, String), DanmakuError> {
        if let Some(video_sn) = ctx.manual_bahamut_video_sn.filter(|value| *value > 0) {
            return self.resolve_video(video_sn, ctx);
        }
        if let Some(video_sn) = ctx.mapped_bahamut_video_sn.filter(|value| *value > 0) {
            if let Ok(result) = self.resolve_video(video_sn, ctx) {
                return Ok(result);
            }
        }
        let queries = self.query_order(ctx);
        if queries.is_empty() {
            return Err(DanmakuError::NotFound(
                "没有可用于匹配巴哈姆特的标题".to_owned(),
            ));
        }
        let mut best: Option<SearchItem> = None;
        let mut best_score = 0.0f32;
        let mut best_confident = false;
        let mut last_error: Option<DanmakuError> = None;
        let context_titles = ctx.query_titles();
        for query in &queries {
            let items = match self.search(query) {
                Ok(items) => items,
                Err(error) => {
                    last_error = Some(error);
                    continue;
                }
            };
            let items = filter_noisy_results(items, &context_titles);
            for item in items {
                if let Some(evaluation) = evaluate_search_item(ctx, &item) {
                    if !candidate_allowed(evaluation) {
                        continue;
                    }
                    // 搜索结果顺序只影响同分时的先后：只有内容分更高才替换。
                    if best.is_none() || evaluation.score > best_score {
                        best = Some(item);
                        best_score = evaluation.score;
                        best_confident = evaluation.is_confident();
                    }
                }
            }
            if best_confident {
                break;
            }
        }
        let item = match best {
            Some(best) => best,
            None => {
                return Err(last_error.unwrap_or_else(|| {
                    DanmakuError::NotFound(
                        "巴哈姆特没有找到匹配的作品，可在弹幕面板手动匹配".to_owned(),
                    )
                }))
            }
        };
        let search_video_sn = item
            .video_sn
            .ok_or_else(|| DanmakuError::NotFound("巴哈姆特搜索结果缺少 video_sn".to_owned()))?;
        self.resolve_video(search_video_sn, ctx)
    }

    fn resolve_video(
        &self,
        search_video_sn: u64,
        ctx: &MatchContext,
    ) -> Result<(u64, String, String), DanmakuError> {
        let video = self.fetch_video(search_video_sn)?;
        let group = choose_group(&video.episodes, Some(search_video_sn))?;
        let targets = ctx.target_episodes();
        let episode = choose_episode(&group, &targets).ok_or_else(|| {
            let target = targets.first().copied().unwrap_or(1);
            DanmakuError::NotFound(format!(
                "巴哈姆特《{}》里没有找到第 {target} 集",
                strip_baha_episode_suffix(&video.anime_title)
            ))
        })?;
        let video_sn = episode.video_sn;
        let target_label = if ctx.episode_label.trim().is_empty() {
            episode
                .number()
                .map(|number| format!("第 {number} 集"))
                .unwrap_or_else(|| "第 1 集".to_owned())
        } else {
            ctx.episode_label.trim().to_owned()
        };
        Ok((
            video_sn,
            strip_baha_episode_suffix(&video.anime_title),
            target_label,
        ))
    }

    fn query_order(&self, ctx: &MatchContext) -> Vec<String> {
        bahamut_queries(ctx)
    }

    fn search(&self, query: &str) -> Result<Vec<SearchItem>, DanmakuError> {
        let url = format!(
            "{}/mobile_app/anime/v1/search.php?kw={}",
            self.base,
            percent_encode(query)
        );
        let body = self.get_text(&url)?;
        parse_search(&body)
    }

    /// 按用户输入的关键词搜索作品候选，供面板手动选择标题。
    pub fn search_titles(&self, query: &str) -> Result<Vec<DanmakuTitleCandidate>, DanmakuError> {
        let keyword = query.trim();
        if keyword.is_empty() {
            return Err(DanmakuError::NotFound("请输入要搜索的标题".to_owned()));
        }
        let mut items = self.search(keyword)?;
        if items.len() > NOISY_RESULT_LIMIT {
            let base = base_query_title(keyword);
            let mut filter_titles = vec![keyword.to_owned()];
            if let Some(base) = &base {
                filter_titles.push(base.clone());
                if let Ok(base_items) = self.search(base) {
                    if !base_items.is_empty() {
                        items = base_items;
                    }
                }
            }
            items = filter_noisy_results(items, &filter_titles);
        }
        let mut seen = HashSet::new();
        let mut candidates = Vec::new();
        for item in items {
            let Some(video_sn) = item.video_sn.filter(|value| *value > 0) else {
                continue;
            };
            let title = item.title.trim();
            if title.is_empty() || !seen.insert(video_sn) {
                continue;
            }
            candidates.push(DanmakuTitleCandidate {
                source: DanmakuSource::Bahamut,
                source_label: DanmakuSource::Bahamut.label().to_owned(),
                id: video_sn,
                title: title.to_owned(),
                detail: item.info.trim().to_owned(),
            });
            if candidates.len() >= 20 {
                break;
            }
        }
        Ok(candidates)
    }

    /// 依次用多个关键词搜索并合并候选（用于按当前条目别名补充巴哈结果）。
    pub fn search_titles_many(
        &self,
        queries: &[String],
    ) -> Result<Vec<DanmakuTitleCandidate>, DanmakuError> {
        let mut merged = Vec::new();
        let mut seen = HashSet::new();
        let mut last_error = None;
        for query in queries {
            match self.search_titles(query) {
                Ok(candidates) => {
                    for candidate in candidates {
                        if seen.insert(candidate.id) {
                            merged.push(candidate);
                            if merged.len() >= 20 {
                                return Ok(merged);
                            }
                        }
                    }
                }
                Err(error) => last_error = Some(error),
            }
        }
        if merged.is_empty() {
            if let Some(error) = last_error {
                return Err(error);
            }
        }
        Ok(merged)
    }

    fn fetch_video(&self, video_sn: u64) -> Result<VideoData, DanmakuError> {
        let url = format!("{}/anime/v1/video.php?videoSn={video_sn}", self.base);
        let body = self.get_text(&url)?;
        parse_video(&body)
    }

    fn fetch_comments(&self, video_sn: u64) -> Result<Vec<DanmakuComment>, DanmakuError> {
        let url = format!(
            "{}/anime/v1/danmu.php?geo=TW%2CHK&videoSn={video_sn}",
            self.base
        );
        let body = self.get_text(&url)?;
        parse_danmu(&body)
    }
}

fn parse_manual_ref(input: &str) -> Option<u64> {
    let normalized = input.trim().to_ascii_lowercase();
    let stripped = normalized
        .strip_prefix("baha:")
        .unwrap_or(&normalized)
        .trim();
    if !stripped.is_empty() && stripped.chars().all(|ch| ch.is_ascii_digit()) {
        return stripped.parse::<u64>().ok().filter(|value| *value > 0);
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    let regex = RE.get_or_init(|| {
        Regex::new(r"(?:animevideo\.php\?[^\s#]*\bsn=|videosn=|video_sn=)([0-9]+)")
            .expect("bahamut manual ref regex")
    });
    regex
        .captures(&normalized)
        .and_then(|captures| captures.get(1))
        .and_then(|value| value.as_str().parse::<u64>().ok())
        .filter(|value| *value > 0)
}

#[derive(Debug, Clone, Default, Deserialize)]
struct ApiError {
    #[serde(default)]
    code: Option<i64>,
    #[serde(default)]
    message: String,
}

fn check_api_error(error: Option<ApiError>) -> Result<(), DanmakuError> {
    match error {
        Some(error) => Err(DanmakuError::Network(format!(
            "巴哈姆特接口返回：{}",
            if error.message.trim().is_empty() {
                format!("错误码 {}", error.code.unwrap_or(0))
            } else {
                error.message
            }
        ))),
        None => Ok(()),
    }
}

#[derive(Debug, Default, Deserialize)]
struct SearchResponse {
    #[serde(default)]
    anime: Vec<SearchItem>,
    #[serde(default)]
    error: Option<ApiError>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct SearchItem {
    #[serde(default)]
    title: String,
    #[serde(default)]
    video_sn: Option<u64>,
    #[serde(default)]
    info: String,
    #[serde(default)]
    score: Option<f64>,
}

fn parse_search(body: &str) -> Result<Vec<SearchItem>, DanmakuError> {
    let response: SearchResponse = serde_json::from_str(body)
        .map_err(|error| DanmakuError::Parse(format!("巴哈姆特搜索：{error}")))?;
    check_api_error(response.error)?;
    Ok(response.anime)
}

impl SearchItem {
    fn info_parts(&self) -> (Option<u32>, Option<u32>) {
        parse_info(&self.info)
    }
}

fn parse_info(info: &str) -> (Option<u32>, Option<u32>) {
    static RE: OnceLock<Regex> = OnceLock::new();
    let regex = RE.get_or_init(|| {
        Regex::new(r"([0-9]{4})/[0-9]{1,2}[^\n]*?共\s*([0-9]+)\s*集").expect("baha info regex")
    });
    if let Some(captures) = regex.captures(info) {
        let year = captures
            .get(1)
            .and_then(|value| value.as_str().parse::<u32>().ok());
        let episodes = captures
            .get(2)
            .and_then(|value| value.as_str().parse::<u32>().ok());
        return (year, episodes);
    }
    let year = crate::text::extract_year(info);
    let episodes = Regex::new(r"共\s*([0-9]+)\s*集")
        .ok()
        .and_then(|regex| regex.captures(info))
        .and_then(|captures| captures.get(1))
        .and_then(|value| value.as_str().parse::<u32>().ok());
    (year, episodes)
}

fn is_dub_title(title: &str) -> bool {
    ["中文配音", "中配", "國語", "粵語", "国语", "粤语", "配音版"]
        .iter()
        .any(|marker| title.contains(marker))
}

fn title_category(title: &str, primary: bool) -> u8 {
    let ascii = title.chars().all(|ch| ch.is_ascii());
    if !primary && !ascii && !has_kana(title) {
        // 非主标题的中文别名通常是台译 / 港译繁体，巴哈搜索最可靠。
        0
    } else if has_kana(title) {
        1
    } else if ascii {
        2
    } else {
        3
    }
}

fn is_digit_char(ch: char) -> bool {
    ch.is_ascii_digit() || ('０'..='９').contains(&ch)
}

fn normalized_digit(ch: char) -> char {
    match ch {
        '０'..='９' => char::from_u32('0' as u32 + ch as u32 - '０' as u32).unwrap_or(ch),
        _ => ch,
    }
}

fn trim_separators(text: &str) -> &str {
    text.trim_end_matches(|ch: char| {
        ch.is_whitespace() || matches!(ch, ':' | '：' | '-' | '–' | '—' | '·' | '~' | '～')
    })
    .trim()
}

fn trailing_continuation(title: &str) -> Option<(String, u32)> {
    let chars: Vec<char> = trim_separators(title).chars().collect();
    let end = chars.len();
    let mut start = end;
    while start > 0 && is_digit_char(chars[start - 1]) {
        start -= 1;
    }
    let count = end - start;
    if !(1..=2).contains(&count) {
        return None;
    }
    let allowed = match start.checked_sub(1).and_then(|index| chars.get(index)) {
        Some(ch) => {
            ch.is_whitespace()
                || matches!(ch, ':' | '：' | '-' | '–' | '—' | '·' | '~' | '～')
                || !ch.is_ascii()
        }
        None => false,
    };
    if !allowed {
        return None;
    }
    let base = trim_separators(&chars[..start].iter().collect::<String>()).to_owned();
    let normalized_base = normalize_title(&base);
    if normalized_base.is_empty()
        || (normalized_base
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric())
            && normalized_base.chars().count() < 3)
    {
        return None;
    }
    let number = chars[start..end]
        .iter()
        .map(|ch| normalized_digit(*ch))
        .collect::<String>()
        .parse()
        .ok()?;
    Some((base, number))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Continuation {
    Number(u32),
    Final,
}

fn continuation_marker(title: &str) -> Option<Continuation> {
    if let Some(number) = season_number(title) {
        return Some(Continuation::Number(number));
    }
    static PART_RE: OnceLock<Regex> = OnceLock::new();
    let part_re = PART_RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:part|cour)\s*([0-9]{1,2})\b").expect("continuation regex")
    });
    if let Some(number) = part_re
        .captures(title)
        .and_then(|captures| captures.get(1))
        .and_then(|value| value.as_str().parse::<u32>().ok())
    {
        return Some(Continuation::Number(number));
    }
    if ["最终季", "最終季", "完结篇", "完結篇"]
        .iter()
        .any(|marker| title.contains(marker))
    {
        return Some(Continuation::Final);
    }
    trailing_continuation(title).map(|(_, number)| Continuation::Number(number))
}

fn expected_continuation(titles: &[String]) -> Option<Continuation> {
    titles.iter().find_map(|title| continuation_marker(title))
}

fn continuation_bonus(
    expected: Option<Continuation>,
    candidate: Option<Continuation>,
) -> Option<f32> {
    match (expected, candidate) {
        (Some(expected), Some(candidate)) if expected == candidate => Some(8.0),
        (Some(Continuation::Number(number)), Some(Continuation::Final)) if number >= 2 => {
            Some(8.0)
        }
        (Some(Continuation::Number(1)), None) | (None, Some(Continuation::Number(1))) => Some(0.0),
        (None, None) => Some(0.0),
        _ => None,
    }
}

/// 去掉末尾的季数标记 / 1-2 位续作数字，避免搜索接口把数字当成“第二季”召回整季列表。
fn base_query_title(title: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let regex = RE.get_or_init(|| {
        Regex::new(
            r"(?i)\s*(?:第\s*[0-9一二三四五六七八九十两]+\s*[季期部]|season\s*[0-9]+|[0-9]+(?:st|nd|rd|th)\s*season|part\s*[0-9]+|cour\s*[0-9]+|\bs[0-9]{1,2})\s*$",
        )
        .expect("base query regex")
    });
    let trimmed = title.trim();
    let replaced = regex.replace(trimmed, "");
    let without_season = trim_separators(replaced.as_ref());
    let base = if normalize_title(without_season) != normalize_title(trimmed) {
        without_season.to_owned()
    } else {
        trailing_continuation(without_season)?.0
    };
    if base.is_empty() || normalize_title(&base) == normalize_title(trimmed) {
        return None;
    }
    Some(base)
}

fn bahamut_queries(ctx: &MatchContext) -> Vec<String> {
    let titles = ctx.query_titles();
    let primary = normalize_title(&ctx.subject_title);
    let mut entries: Vec<(u8, u8, String)> = Vec::new();
    for title in &titles {
        let is_primary = normalize_title(title) == primary;
        if let Some(base) = base_query_title(title) {
            entries.push((0, title_category(&base, is_primary), base));
        }
        entries.push((1, title_category(title, is_primary), title.clone()));
    }
    entries.sort_by(|left, right| (left.0, left.1).cmp(&(right.0, right.1)));
    let mut queries: Vec<String> = Vec::new();
    for (_, _, query) in entries {
        let normalized = normalize_title(&query);
        if normalized.is_empty()
            || queries
                .iter()
                .any(|existing| normalize_title(existing) == normalized)
        {
            continue;
        }
        queries.push(query);
        if queries.len() >= MAX_QUERIES {
            break;
        }
    }
    queries
}

/// 搜索接口对不存在的“标题 + 数字”可能返回整季列表；宽泛结果只保留标题强匹配的候选。
fn filter_noisy_results(items: Vec<SearchItem>, context_titles: &[String]) -> Vec<SearchItem> {
    if items.len() <= NOISY_RESULT_LIMIT {
        return items;
    }
    let context_cores: Vec<String> = context_titles
        .iter()
        .map(|title| match_core_title(title))
        .collect();
    items
        .into_iter()
        .filter(|item| {
            let core = match_core_title(&item.title);
            let evidence = anchor_evidence(&core, &context_cores);
            best_title_similarity(std::slice::from_ref(&core), &context_cores)
                >= TITLE_ANCHOR_SIMILARITY
                || (evidence.similarity >= SCRIPT_ANCHOR_SIMILARITY
                    && evidence.aligned_matches >= SCRIPT_ANCHOR_MIN_ALIGNED)
        })
        .collect()
}

/// 匹配锚点使用的核心标题：去掉季数 / 续作 / 分割放送标记与末尾续作数字，
/// 避免“X 第二季”和“Y 第二季”仅凭共有的“第二季”就被判为相似。
fn match_core_title(title: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let regex = RE.get_or_init(|| {
        Regex::new(
            r"(?i)\s*(?:第\s*[0-9一二三四五六七八九十两]+\s*[季期部]|season\s*[0-9]+|[0-9]+(?:st|nd|rd|th)\s*season|part\s*[0-9]+|cour\s*[0-9]+|\bs[0-9]{1,2}|最终季|最終季|完结篇|完結篇)\s*",
        )
        .expect("core title regex")
    });
    let stripped = regex.replace_all(title.trim(), " ");
    let mut core = trim_separators(&stripped).to_owned();
    if let Some((base, _)) = trailing_continuation(&core) {
        core = base;
    }
    if core.is_empty() {
        title.trim().to_owned()
    } else {
        core
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct SearchEvaluation {
    /// 标题、季数、年份、集数与热度折算出的内容分（不含搜索排名）。
    score: f32,
    /// 候选核心标题与条目核心标题（含别名）的最高相似度（0..=1）。
    title_similarity: f32,
    /// 仅按同位置汉字 / 数字计算的相似度，用于覆盖简繁 / 日文汉字写法差异。
    anchor_similarity: f32,
    /// 候选与任一条目别名在同位置上重合的字符数。
    aligned_matches: usize,
}

impl SearchEvaluation {
    /// 是否已经足够可信，可以提前结束后续查询。
    fn is_confident(&self) -> bool {
        self.score >= MATCH_STRONG_SCORE
            && self.title_similarity >= CONFIDENT_TITLE_SIMILARITY
    }
}

fn contains_han(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F
    )
}

fn anchor_characters(input: &str) -> Vec<char> {
    input
        .chars()
        .filter_map(|ch| {
            if contains_han(ch) {
                Some(ch)
            } else if is_digit_char(ch) {
                Some(normalized_digit(ch))
            } else {
                None
            }
        })
        .collect()
}

fn anchor_dice_similarity(left: &[char], right: &[char]) -> f32 {
    let left: HashSet<char> = left.iter().copied().collect();
    let right: HashSet<char> = right.iter().copied().collect();
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let common = left.intersection(&right).count();
    (2.0 * common as f32) / (left.len() + right.len()) as f32
}

#[derive(Debug, Clone, Copy, Default)]
struct AnchorEvidence {
    similarity: f32,
    aligned_matches: usize,
}

fn anchor_evidence(candidate: &str, queries: &[String]) -> AnchorEvidence {
    let candidate = anchor_characters(candidate);
    let mut evidence = AnchorEvidence::default();
    let mut aligned = HashSet::new();
    for query in queries {
        let query = anchor_characters(query);
        evidence.similarity = evidence
            .similarity
            .max(anchor_dice_similarity(&candidate, &query));
        for (index, (left, right)) in candidate.iter().zip(query.iter()).enumerate() {
            if left == right {
                aligned.insert((index, *left));
            }
        }
    }
    evidence.aligned_matches = aligned.len();
    evidence
}

fn candidate_allowed(evaluation: SearchEvaluation) -> bool {
    if evaluation.score < MATCH_MIN_SCORE {
        return false;
    }
    evaluation.title_similarity >= TITLE_ANCHOR_SIMILARITY
        || (evaluation.anchor_similarity >= SCRIPT_ANCHOR_SIMILARITY
            && evaluation.aligned_matches >= SCRIPT_ANCHOR_MIN_ALIGNED)
}

fn evaluate_search_item(ctx: &MatchContext, item: &SearchItem) -> Option<SearchEvaluation> {
    if item.video_sn.unwrap_or(0) == 0 {
        return None;
    }
    let title = item.title.trim();
    if title.is_empty() {
        return None;
    }
    let queries = ctx.query_titles();
    if queries.is_empty() {
        return None;
    }
    let (info_year, info_episodes) = item.info_parts();
    let query_cores: Vec<String> = queries
        .iter()
        .map(|query| match_core_title(query))
        .collect();
    let core_title = match_core_title(title);
    let title_similarity = best_title_similarity(&[core_title.clone()], &query_cores);
    let anchor = anchor_evidence(&core_title, &query_cores);
    let title_score = title_similarity * 100.0;
    // 字符锚点只作为辅助证据（简繁 / 日文汉字写法差异），不能盖过年份、集数等信号。
    let mut score = title_score + anchor.similarity * 10.0;

    let expected = expected_continuation(&queries);
    let candidate = continuation_marker(title);
    score += continuation_bonus(expected, candidate)?;

    if let (Some(ctx_year), Some(candidate_year)) = (ctx.year, info_year) {
        let diff = ctx_year.abs_diff(candidate_year);
        if diff > 2 {
            return None;
        }
        score += match diff {
            0 => 12.0,
            1 => 5.0,
            2 => 0.0,
            _ => 0.0,
        };
    }

    let target = ctx.target_episodes().first().copied().unwrap_or(1);
    if let Some(count) = info_episodes {
        if target > count {
            return None;
        }
        if ctx.total_episodes.is_some_and(|total| total == count) {
            score += 6.0;
        }
        if count == 1 && ctx.total_episodes.is_some_and(|total| total > 1) {
            score -= 25.0;
        }
    }

    if is_dub_title(title) && !queries.iter().any(|query| is_dub_title(query)) {
        score -= 15.0;
    }
    // 评分只作为同分时的弱参考，避免热门度盖过标题/年份/季数。
    if let Some(api_score) = item.score {
        score += (api_score as f32).clamp(0.0, 5.0) * 0.2;
    }
    Some(SearchEvaluation {
        score,
        title_similarity,
        anchor_similarity: anchor.similarity,
        aligned_matches: anchor.aligned_matches,
    })
}

#[derive(Debug, Default, Deserialize)]
struct VideoResponse {
    #[serde(default)]
    data: Option<VideoPayload>,
    #[serde(default)]
    error: Option<ApiError>,
}

#[derive(Debug, Default, Deserialize)]
struct VideoPayload {
    #[serde(default)]
    video: Option<VideoInfo>,
    #[serde(default)]
    anime: Option<AnimeInfo>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct VideoInfo {
    #[serde(default, rename = "videoSn")]
    video_sn: Option<u64>,
    #[serde(default)]
    title: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AnimeInfo {
    #[serde(default)]
    title: String,
    #[serde(default)]
    episodes: Option<BTreeMap<String, Vec<EpisodeEntry>>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpisodeEntry {
    #[serde(default)]
    episode: serde_json::Value,
    #[serde(default)]
    video_sn: u64,
}

impl EpisodeEntry {
    fn number(&self) -> Option<u32> {
        match &self.episode {
            serde_json::Value::Number(number) => number.as_u64().map(|value| value as u32),
            serde_json::Value::String(text) => text.trim().parse::<u32>().ok(),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct VideoData {
    anime_title: String,
    episodes: BTreeMap<String, Vec<EpisodeEntry>>,
    episode_number: Option<u32>,
}

fn parse_video(body: &str) -> Result<VideoData, DanmakuError> {
    let response: VideoResponse = serde_json::from_str(body)
        .map_err(|error| DanmakuError::Parse(format!("巴哈姆特分集：{error}")))?;
    check_api_error(response.error)?;
    let payload = response.data.ok_or_else(|| {
        DanmakuError::NotFound("巴哈姆特没有返回分集信息（可能已下架或授权到期）".to_owned())
    })?;
    let video = payload.video;
    let anime = payload.anime.ok_or_else(|| {
        DanmakuError::NotFound("巴哈姆特没有返回作品信息（可能已下架或授权到期）".to_owned())
    })?;
    let episode_number = video
        .as_ref()
        .and_then(|video| video.video_sn)
        .and_then(|sn| {
            anime.episodes.as_ref().and_then(|groups| {
                groups.values().find_map(|eps| {
                    eps.iter()
                        .find(|episode| episode.video_sn == sn)
                        .and_then(EpisodeEntry::number)
                })
            })
        })
        .or_else(|| {
            video.as_ref().and_then(|video| {
                let digits: String = video.title.chars().filter(char::is_ascii_digit).collect();
                digits.parse::<u32>().ok()
            })
        });
    let anime_title = if anime.title.trim().is_empty() {
        video.map(|video| video.title).unwrap_or_default()
    } else {
        anime.title
    };
    Ok(VideoData {
        anime_title,
        episodes: anime.episodes.unwrap_or_default(),
        episode_number,
    })
}

fn choose_group(
    episodes: &BTreeMap<String, Vec<EpisodeEntry>>,
    preferred_video_sn: Option<u64>,
) -> Result<Vec<EpisodeEntry>, DanmakuError> {
    if let Some(sn) = preferred_video_sn {
        if let Some(group) = episodes
            .values()
            .find(|group| group.iter().any(|episode| episode.video_sn == sn))
        {
            return Ok(group.clone());
        }
    }
    for key in ["0", "1"] {
        if let Some(group) = episodes.get(key) {
            return Ok(group.clone());
        }
    }
    episodes
        .values()
        .next()
        .cloned()
        .ok_or_else(|| DanmakuError::NotFound("巴哈姆特没有可选的分集分组".to_owned()))
}

fn choose_episode(group: &[EpisodeEntry], targets: &[u32]) -> Option<EpisodeEntry> {
    for target in targets {
        if let Some(episode) = group
            .iter()
            .find(|episode| episode.number() == Some(*target))
        {
            return Some(episode.clone());
        }
    }
    // 巴哈部分续季沿用全系列连续集号（例如第二季列表为 13..25），
    // 而 Bangumi 按本季从 1 开始；此时按本季顺序取第 N 集。
    if let Some(target) = targets.first() {
        let index = *target as usize;
        if (1..=group.len()).contains(&index) {
            return group.get(index - 1).cloned();
        }
    }
    None
}

#[derive(Debug, Default, Deserialize)]
struct DanmuResponse {
    #[serde(default)]
    data: Option<DanmuData>,
    #[serde(default)]
    error: Option<ApiError>,
}

#[derive(Debug, Default, Deserialize)]
struct DanmuData {
    #[serde(default)]
    danmu: Vec<DanmuItem>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct DanmuItem {
    #[serde(default)]
    text: String,
    #[serde(default)]
    color: String,
    #[serde(default)]
    position: i32,
    #[serde(default)]
    time: f64,
    #[serde(default)]
    sn: Option<u64>,
}

fn parse_danmu(body: &str) -> Result<Vec<DanmakuComment>, DanmakuError> {
    let response: DanmuResponse = serde_json::from_str(body)
        .map_err(|error| DanmakuError::Parse(format!("巴哈姆特弹幕：{error}")))?;
    check_api_error(response.error)?;
    let items = response.data.map(|data| data.danmu).unwrap_or_default();
    let mut seen = HashSet::new();
    let mut comments = Vec::with_capacity(items.len());
    for item in items {
        if let Some(sn) = item.sn {
            if !seen.insert(sn) {
                continue;
            }
        }
        let text = sanitize_comment(&item.text);
        if text.is_empty() {
            continue;
        }
        let mode = match item.position {
            1 => DanmakuMode::Top,
            2 => DanmakuMode::Bottom,
            _ => DanmakuMode::Scroll,
        };
        let time_ms = if item.time.is_finite() && item.time > 0.0 {
            (item.time * 100.0).round().clamp(0.0, u32::MAX as f64) as u32
        } else {
            0
        };
        comments.push(DanmakuComment {
            time_ms,
            mode,
            color: parse_hex_color(&item.color).unwrap_or_else(|| "#FFFFFF".to_owned()),
            text,
        });
    }
    comments.sort_by_key(|comment| comment.time_ms);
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

    fn search_item(title: &str, video_sn: u64, info: &str, score: f64) -> SearchItem {
        SearchItem {
            title: title.to_owned(),
            video_sn: Some(video_sn),
            info: info.to_owned(),
            score: Some(score),
            ..Default::default()
        }
    }

    fn content_score(ctx: &MatchContext, item: &SearchItem) -> Option<f32> {
        evaluate_search_item(ctx, item).map(|evaluation| evaluation.score)
    }

    #[test]
    fn parses_info_and_selects_correct_season() {
        assert_eq!(parse_info("年份：2023/09 共 28 集"), (Some(2023), Some(28)));
        let ctx = context();
        let season_two = search_item("葬送的芙莉蓮 第二季", 47221, "年份：2026/01 共 10 集", 5.0);
        let season_one = search_item("葬送的芙莉蓮", 35241, "年份：2023/09 共 28 集", 5.0);
        let one = content_score(&ctx, &season_one).expect("s1");
        assert!(one >= MATCH_MIN_SCORE);
        assert!(content_score(&ctx, &season_two).is_none());

        let season_two_ctx = MatchContext {
            subject_title: "葬送的芙莉莲 第二季".to_owned(),
            titles: vec![
                "葬送的芙莉莲 第二季".to_owned(),
                "葬送のフリーレン 第2期".to_owned(),
            ],
            year: Some(2026),
            total_episodes: Some(10),
            ..Default::default()
        };
        let two = content_score(&season_two_ctx, &season_two).expect("s2");
        assert!(two >= MATCH_MIN_SCORE);
        assert!(content_score(&season_two_ctx, &season_one).is_none());

        let bare_two_ctx = MatchContext {
            subject_title: "葬送的芙莉莲 2".to_owned(),
            titles: vec!["葬送的芙莉莲 2".to_owned()],
            year: Some(2026),
            total_episodes: Some(10),
            ..Default::default()
        };
        assert!(content_score(&bare_two_ctx, &season_two).is_some());
        assert!(content_score(&bare_two_ctx, &season_one).is_none());
        assert_eq!(
            continuation_marker("作品 Part 2"),
            Some(Continuation::Number(2))
        );
        assert_eq!(
            continuation_marker("作品 完结篇"),
            Some(Continuation::Final)
        );
    }

    #[test]
    fn query_order_prefers_japanese_titles() {
        let client = BahamutClient::new("http://127.0.0.1");
        let queries = client.query_order(&context());
        assert_eq!(queries[0], "葬送のフリーレン");
        assert!(queries.contains(&"葬送的芙莉莲".to_owned()));
    }

    #[test]
    fn strips_season_suffixes_for_queries() {
        assert_eq!(
            base_query_title("Cyberpunk: Edgerunners 2").as_deref(),
            Some("Cyberpunk: Edgerunners")
        );
        assert_eq!(
            base_query_title("赛博朋克：边缘行者 2").as_deref(),
            Some("赛博朋克：边缘行者")
        );
        assert_eq!(
            base_query_title("サイバーパンク: エッジランナーズ２").as_deref(),
            Some("サイバーパンク: エッジランナーズ")
        );
        assert_eq!(
            base_query_title("我独自升级 第二季").as_deref(),
            Some("我独自升级")
        );
        assert_eq!(base_query_title("MASHLE S2").as_deref(), Some("MASHLE"));
        assert_eq!(base_query_title("Mob Psycho 100"), None);
        assert_eq!(base_query_title("86"), None);
        assert_eq!(base_query_title("No. 6"), None);
    }

    #[test]
    fn query_order_tries_base_titles_before_noisy_season_queries() {
        let client = BahamutClient::new("http://127.0.0.1");
        let ctx = MatchContext {
            subject_title: "我独自升级 第二季".to_owned(),
            titles: vec![
                "我独自升级 第二季".to_owned(),
                "俺だけレベルアップな件 Season 2".to_owned(),
            ],
            ..Default::default()
        };
        let queries = client.query_order(&ctx);
        assert_eq!(queries[0], "俺だけレベルアップな件");
        assert!(queries.contains(&"我独自升级".to_owned()));
    }

    #[test]
    fn rejects_unrelated_candidate_and_noisy_results() {
        let ctx = MatchContext {
            subject_title: "赛博朋克：边缘行者 2".to_owned(),
            titles: vec![
                "赛博朋克：边缘行者 2".to_owned(),
                "Cyberpunk: Edgerunners 2".to_owned(),
                "サイバーパンク: エッジランナーズ２".to_owned(),
                "電馭叛客：邊緣行者 2".to_owned(),
            ],
            episode: 4.0,
            source_episode: 4,
            year: Some(2026),
            total_episodes: Some(12),
            ..Default::default()
        };
        let wrong = search_item(
            "重生者的魔法一定要特別 第二季",
            51871,
            "年份：2026/10 共 12 集",
            4.6,
        );
        let wrong_eval = evaluate_search_item(&ctx, &wrong).expect("evaluation");
        assert!(!candidate_allowed(wrong_eval));

        let title_list = ctx.titles.clone();
        let noisy: Vec<SearchItem> = (0..30)
            .map(|index| {
                search_item(
                    &format!("無關作品 {index}"),
                    50000 + index as u64,
                    "年份：2026/10 共 12 集",
                    4.0,
                )
            })
            .collect();
        assert!(filter_noisy_results(noisy, &title_list).is_empty());
        assert_eq!(
            filter_noisy_results(vec![wrong.clone()], &title_list).len(),
            1
        );

        let single_character = MatchContext {
            subject_title: "星穹铁道".to_owned(),
            titles: vec!["星穹铁道".to_owned()],
            year: Some(2025),
            total_episodes: Some(12),
            ..Default::default()
        };
        let single_character_item =
            search_item("星空列车", 50010, "年份：2025/01 共 12 集", 4.8);
        let single_character_eval =
            evaluate_search_item(&single_character, &single_character_item).expect("evaluation");
        assert_eq!(single_character_eval.aligned_matches, 1);
        assert!(!candidate_allowed(single_character_eval));

        let shifted_word = MatchContext {
            subject_title: "蓝色监狱".to_owned(),
            titles: vec!["蓝色监狱".to_owned()],
            year: Some(2025),
            total_episodes: Some(12),
            ..Default::default()
        };
        let shifted_item = search_item("监狱学园", 50011, "年份：2025/01 共 12 集", 4.8);
        let shifted_eval =
            evaluate_search_item(&shifted_word, &shifted_item).expect("evaluation");
        assert_eq!(shifted_eval.aligned_matches, 0);
        assert!(!candidate_allowed(shifted_eval));

        let weak_context = MatchContext {
            subject_title: "Alpha".to_owned(),
            titles: vec!["Alpha".to_owned()],
            year: Some(2025),
            total_episodes: Some(12),
            ..Default::default()
        };
        let weak = search_item("Alpha Side Story", 50012, "年份：2025/01 共 1 集", 4.0);
        let weak_eval = evaluate_search_item(&weak_context, &weak).expect("evaluation");
        assert!(weak_eval.title_similarity >= TITLE_ANCHOR_SIMILARITY);
        assert!(!weak_eval.is_confident());
        let exact = search_item("Alpha", 50013, "年份：2025/01 共 12 集", 4.0);
        assert!(
            evaluate_search_item(&weak_context, &exact)
                .expect("evaluation")
                .is_confident()
        );
    }

    fn cyberpunk_context() -> MatchContext {
        MatchContext {
            subject_id: 513878,
            episode_id: 1_532_453,
            episode: 4.0,
            source_episode: 4,
            episode_type: 0,
            subject_title: "赛博朋克：边缘行者 2".to_owned(),
            episode_label: "第 4 集".to_owned(),
            titles: vec![
                "赛博朋克：边缘行者 2".to_owned(),
                "Cyberpunk: Edgerunners 2".to_owned(),
                "サイバーパンク: エッジランナーズ２".to_owned(),
                "電馭叛客：邊緣行者 2".to_owned(),
            ],
            year: Some(2026),
            total_episodes: Some(12),
            ..Default::default()
        }
    }

    #[test]
    fn rejects_unrelated_short_result_for_numbered_title() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        for query in [
            "電馭叛客：邊緣行者",
            "サイバーパンク: エッジランナーズ",
            "Cyberpunk: Edgerunners",
            "赛博朋克：边缘行者",
            "サイバーパンク: エッジランナーズ２",
        ] {
            server.mock(|when, then| {
                when.method(GET)
                    .path("/mobile_app/anime/v1/search.php")
                    .query_param("kw", query);
                then.status(200)
                    .header("content-type", "application/json")
                    .body(r#"{"anime":[]}"#);
            });
        }
        // 模拟巴哈对“标题 + 数字”查询返回的短噪声列表：旧逻辑会凭搜索排名把
        // 第一条无关候选（或第二条带数字的续作）当成匹配。
        let noisy = server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "電馭叛客：邊緣行者 2");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"anime":[
                        {"title":"無關作品","video_sn":50001,"info":"年份：2026/10 共 12 集","score":4},
                        {"title":"重生者的魔法一定要特別 第二季","video_sn":51871,"info":"年份：2026/10 共 12 集","score":4.6},
                        {"title":"幼女戰記 2","video_sn":50002,"info":"年份：2026/10 共 12 集","score":4.2}
                    ]}"#,
                );
        });
        let video = server.mock(|when, then| {
            when.method(GET).path("/anime/v1/video.php");
            then.status(200).body("{}");
        });

        let cache = tempfile::tempdir().expect("tempdir");
        let client = BahamutClient::new(server.base_url());
        let error = client
            .fetch(&cyberpunk_context(), cache.path(), false)
            .unwrap_err();

        assert!(matches!(error, DanmakuError::NotFound(_)), "{error:?}");
        assert!(
            error.message().contains("没有找到匹配的作品"),
            "{}",
            error.message()
        );
        assert_eq!(noisy.calls(), 1);
        assert_eq!(video.calls(), 0);
    }

    #[test]
    fn matches_cross_language_title_by_shared_han_characters() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let japanese = server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "俺だけレベルアップな件");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"anime":[
                        {"title":"我獨自升級","video_sn":36882,"info":"年份：2024/01 共 12 集","score":5},
                        {"title":"我獨自升級 第二季","video_sn":41645,"info":"年份：2025/01 共 13 集","score":5}
                    ]}"#,
                );
        });
        let english = server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "Solo Leveling");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"anime":[
                        {"title":"我獨自升級","video_sn":36882,"info":"年份：2024/01 共 12 集","score":5}
                    ]}"#,
                );
        });
        let chinese = server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "我独自升级");
            then.status(200)
                .header("content-type", "application/json")
                .body(r#"{"anime":[]}"#);
        });
        let video = server.mock(|when, then| {
            when.method(GET)
                .path("/anime/v1/video.php")
                .query_param("videoSn", "36882");
            then.status(200)
                .header("content-type", "application/json")
                .body(video_body(36882, "我獨自升級", &[(1, 36882)]));
        });
        let danmu = server.mock(|when, then| {
            when.method(GET)
                .path("/anime/v1/danmu.php")
                .query_param("videoSn", "36882");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r##"{"data":{"danmu":[{"text":"跨语言匹配","color":"#FFFFFF","position":0,"time":15,"sn":1}]}}"##,
                );
        });

        let ctx = MatchContext {
            subject_id: 400602,
            episode_id: 1,
            episode: 1.0,
            source_episode: 1,
            episode_type: 0,
            subject_title: "我独自升级".to_owned(),
            episode_label: "第 1 集".to_owned(),
            titles: vec![
                "我独自升级".to_owned(),
                "俺だけレベルアップな件".to_owned(),
                "Solo Leveling".to_owned(),
            ],
            year: Some(2024),
            total_episodes: Some(12),
            ..Default::default()
        };
        let cache = tempfile::tempdir().expect("tempdir");
        let client = BahamutClient::new(server.base_url());
        let batch = client.fetch(&ctx, cache.path(), false).expect("fetch");

        assert_eq!(batch.match_ref, "bahamut:36882");
        assert_eq!(batch.title, "我獨自升級");
        assert_eq!(batch.comments.len(), 1);
        assert_eq!(batch.comments[0].text, "跨语言匹配");
        assert_eq!(japanese.calls(), 1);
        assert_eq!(english.calls(), 1);
        assert_eq!(chinese.calls(), 1);
        assert_eq!(video.calls(), 1);
        assert_eq!(danmu.calls(), 1);
    }

    #[test]
    fn season_markers_do_not_count_as_title_evidence() {
        assert_eq!(match_core_title("孤独摇滚！第二季"), "孤独摇滚！");
        assert_eq!(
            match_core_title("重生者的魔法一定要特別 第二季"),
            "重生者的魔法一定要特別"
        );
        assert_eq!(
            match_core_title("薬屋のひとりごと 第3期"),
            "薬屋のひとりごと"
        );
        assert_eq!(
            match_core_title("Bocchi the Rock! Season 2"),
            "Bocchi the Rock!"
        );
        assert_eq!(
            match_core_title("赛博朋克：边缘行者 2"),
            "赛博朋克：边缘行者"
        );
        assert_eq!(match_core_title("86"), "86");
        assert_eq!(match_core_title("No. 6"), "No. 6");
        let unrelated = anchor_evidence(
            &match_core_title("某动画 第二季"),
            &[match_core_title("另一作品 第二季")],
        );
        assert_eq!(unrelated.similarity, 0.0);
        let single_character = anchor_evidence(
            &match_core_title("孤獨搖滾！"),
            &[match_core_title("孤独摇滚！")],
        );
        assert_eq!(single_character.aligned_matches, 1);
        assert!(!(single_character.similarity >= SCRIPT_ANCHOR_SIMILARITY
            && single_character.aligned_matches >= SCRIPT_ANCHOR_MIN_ALIGNED));
        assert_eq!(
            best_title_similarity(
                &[match_core_title("Alpha Season 2")],
                &[match_core_title("Beta Season 2")]
            ),
            0.0
        );
    }

    #[test]
    fn rejects_same_season_unrelated_short_results_for_sequels() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let search = server.mock(|when, then| {
            when.method(GET).path("/mobile_app/anime/v1/search.php");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"anime":[
                        {"title":"轉生貴族憑鑑定技能扭轉人生 第三季","video_sn":51574,"info":"年份：2026/09 共 12 集","score":4.7},
                        {"title":"異世界四重奏 3","video_sn":46217,"info":"年份：2025/10 共 11 集","score":5},
                        {"title":"路人超能 100 第三季","video_sn":31587,"info":"年份：2022/10 共 12 集","score":5}
                    ]}"#,
                );
        });
        let video = server.mock(|when, then| {
            when.method(GET).path("/anime/v1/video.php");
            then.status(200).body("{}");
        });

        let ctx = MatchContext {
            subject_id: 568244,
            episode: 1.0,
            source_episode: 1,
            subject_title: "药屋少女的呢喃 第三季".to_owned(),
            episode_label: "第 1 集".to_owned(),
            titles: vec![
                "药屋少女的呢喃 第三季".to_owned(),
                "薬屋のひとりごと 第3期".to_owned(),
                "Kusuriya no Hitorigoto 3rd Season".to_owned(),
                "The Apothecary Diaries Season 3".to_owned(),
            ],
            year: Some(2026),
            total_episodes: Some(12),
            ..Default::default()
        };
        let cache = tempfile::tempdir().expect("tempdir");
        let client = BahamutClient::new(server.base_url());
        let error = client.fetch(&ctx, cache.path(), false).unwrap_err();

        assert!(matches!(error, DanmakuError::NotFound(_)), "{error:?}");
        assert!(search.calls() > 0);
        assert_eq!(video.calls(), 0);
    }

    #[test]
    fn rejects_same_season_unrelated_results_when_year_is_missing() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let search = server.mock(|when, then| {
            when.method(GET).path("/mobile_app/anime/v1/search.php");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"anime":[
                        {"title":"重生者的魔法一定要特別 第二季","video_sn":51871,"info":"年份：2026/10 共 12 集","score":4.6},
                        {"title":"擅長逃跑的殿下 第二季","video_sn":49853,"info":"年份：2026/07 共 12 集","score":4.9},
                        {"title":"杖與劍的魔劍譚 Season 2","video_sn":48439,"info":"年份：2026/04 共 13 集","score":4.8}
                    ]}"#,
                );
        });
        let video = server.mock(|when, then| {
            when.method(GET).path("/anime/v1/video.php");
            then.status(200).body("{}");
        });

        let ctx = MatchContext {
            subject_id: 537409,
            episode: 1.0,
            source_episode: 1,
            subject_title: "孤独摇滚！第二季".to_owned(),
            episode_label: "第 1 集".to_owned(),
            titles: vec![
                "孤独摇滚！第二季".to_owned(),
                "ぼっち・ざ・ろっく！ 第2期".to_owned(),
                "BTR 2".to_owned(),
                "Bocchi the Rock! Season 2".to_owned(),
            ],
            ..Default::default()
        };
        let cache = tempfile::tempdir().expect("tempdir");
        let client = BahamutClient::new(server.base_url());
        let error = client.fetch(&ctx, cache.path(), false).unwrap_err();

        assert!(matches!(error, DanmakuError::NotFound(_)), "{error:?}");
        assert!(search.calls() > 0);
        assert_eq!(video.calls(), 0);
    }

    #[test]
    fn rejects_unrelated_cross_language_result_without_title_overlap() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let search = server.mock(|when, then| {
            when.method(GET).path("/mobile_app/anime/v1/search.php");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"anime":[{"title":"幼女戰記 2","video_sn":50002,"info":"年份：2026/10 共 12 集","score":4.2}]}"#,
                );
        });
        let video = server.mock(|when, then| {
            when.method(GET).path("/anime/v1/video.php");
            then.status(200).body("{}");
        });

        let cache = tempfile::tempdir().expect("tempdir");
        let client = BahamutClient::new(server.base_url());
        let error = client
            .fetch(&cyberpunk_context(), cache.path(), false)
            .unwrap_err();

        assert!(matches!(error, DanmakuError::NotFound(_)), "{error:?}");
        assert!(search.calls() > 0);
        assert_eq!(video.calls(), 0);
    }

    #[test]
    fn rejects_rank_only_candidate_without_metadata() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let japanese = server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "ぼっち・ざ・ろっく！");
            then.status(200)
                .header("content-type", "application/json")
                .body(r#"{"anime":[{"title":"無關作品","video_sn":31599,"info":"","score":5}]}"#);
        });
        for query in [
            "BTR",
            "Bocchi the Rock!",
            "Bocchi the \"Guitar Hero\" Rock Story",
            "孤独摇滚！",
        ] {
            server.mock(|when, then| {
                when.method(GET)
                    .path("/mobile_app/anime/v1/search.php")
                    .query_param("kw", query);
                then.status(200)
                    .header("content-type", "application/json")
                    .body(r#"{"anime":[]}"#);
            });
        }
        let video = server.mock(|when, then| {
            when.method(GET).path("/anime/v1/video.php");
            then.status(200).body("{}");
        });

        let ctx = MatchContext {
            subject_id: 328609,
            episode: 1.0,
            source_episode: 1,
            subject_title: "孤独摇滚！".to_owned(),
            titles: vec![
                "孤独摇滚！".to_owned(),
                "ぼっち・ざ・ろっく！".to_owned(),
                "BTR".to_owned(),
                "Bocchi the Rock!".to_owned(),
                "Bocchi the \"Guitar Hero\" Rock Story".to_owned(),
            ],
            year: Some(2022),
            total_episodes: Some(12),
            ..Default::default()
        };
        let cache = tempfile::tempdir().expect("tempdir");
        let client = BahamutClient::new(server.base_url());
        let error = client.fetch(&ctx, cache.path(), false).unwrap_err();

        assert!(matches!(error, DanmakuError::NotFound(_)), "{error:?}");
        assert_eq!(japanese.calls(), 1);
        assert_eq!(video.calls(), 0);
    }

    #[test]
    fn script_anchor_covers_script_and_kanji_variants() {
        let jujutsu = anchor_evidence(
            "咒術迴戰",
            &["咒术回战".to_owned(), "呪術廻戦".to_owned()],
        );
        assert!(jujutsu.similarity >= SCRIPT_ANCHOR_SIMILARITY);
        assert!(jujutsu.aligned_matches >= SCRIPT_ANCHOR_MIN_ALIGNED);

        let monster = anchor_evidence("怪獸 8 號", &["怪獣8号".to_owned()]);
        assert!(monster.similarity >= SCRIPT_ANCHOR_SIMILARITY);
        assert!(monster.aligned_matches >= SCRIPT_ANCHOR_MIN_ALIGNED);

        let solo = anchor_evidence("我獨自升級", &["我独自升级".to_owned()]);
        assert!(solo.similarity >= SCRIPT_ANCHOR_SIMILARITY);
        assert!(solo.aligned_matches >= SCRIPT_ANCHOR_MIN_ALIGNED);

        let single_character = anchor_evidence("星空列车", &["星穹铁道".to_owned()]);
        assert!(single_character.similarity >= SCRIPT_ANCHOR_SIMILARITY);
        assert!(single_character.aligned_matches < SCRIPT_ANCHOR_MIN_ALIGNED);

        let shifted = anchor_evidence("监狱学园", &["蓝色监狱".to_owned()]);
        assert_eq!(shifted.aligned_matches, 0);
    }

    #[test]
    fn matches_kanji_only_japanese_title_by_shared_han_characters() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let japanese = server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "呪術廻戦");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"anime":[
                        {"title":"咒術迴戰 死滅迴游 前篇","video_sn":47013,"info":"年份：2026/01 共 12 集","score":4.9},
                        {"title":"劇場版 咒術迴戰 懷玉・玉折","video_sn":52979,"info":"年份：2025/05 共 1 集","score":4.9},
                        {"title":"咒術迴戰 第二季","video_sn":34074,"info":"年份：2023/07 共 23 集","score":4.9},
                        {"title":"咒術迴戰","video_sn":18626,"info":"年份：2020/10 共 24 集","score":4.9}
                    ]}"#,
                );
        });
        let english = server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "Jujutsu Kaisen");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"anime":[
                        {"title":"咒術迴戰 死滅迴游 前篇","video_sn":47013,"info":"年份：2026/01 共 12 集","score":4.9},
                        {"title":"劇場版 咒術迴戰 懷玉・玉折","video_sn":52979,"info":"年份：2025/05 共 1 集","score":4.9},
                        {"title":"咒術迴戰 第二季","video_sn":34074,"info":"年份：2023/07 共 23 集","score":4.9}
                    ]}"#,
                );
        });
        let chinese = server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "咒术回战");
            then.status(200)
                .header("content-type", "application/json")
                .body(r#"{"anime":[]}"#);
        });
        let video = server.mock(|when, then| {
            when.method(GET)
                .path("/anime/v1/video.php")
                .query_param("videoSn", "18626");
            then.status(200)
                .header("content-type", "application/json")
                .body(video_body(18626, "咒術迴戰", &[(1, 18626)]));
        });
        let danmu = server.mock(|when, then| {
            when.method(GET)
                .path("/anime/v1/danmu.php")
                .query_param("videoSn", "18626");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r##"{"data":{"danmu":[{"text":"汉字匹配","color":"#FFFFFF","position":0,"time":15,"sn":1}]}}"##,
                );
        });

        let ctx = MatchContext {
            subject_id: 294993,
            episode: 1.0,
            source_episode: 1,
            subject_title: "咒术回战".to_owned(),
            episode_label: "第 1 集".to_owned(),
            titles: vec![
                "咒术回战".to_owned(),
                "呪術廻戦".to_owned(),
                "Jujutsu Kaisen".to_owned(),
            ],
            year: Some(2020),
            total_episodes: Some(25),
            ..Default::default()
        };
        let cache = tempfile::tempdir().expect("tempdir");
        let client = BahamutClient::new(server.base_url());
        let batch = client.fetch(&ctx, cache.path(), false).expect("fetch");

        assert_eq!(batch.match_ref, "bahamut:18626");
        assert_eq!(batch.title, "咒術迴戰");
        assert_eq!(batch.comments.len(), 1);
        assert_eq!(japanese.calls(), 1);
        assert_eq!(english.calls(), 1);
        assert_eq!(chinese.calls(), 1);
        assert_eq!(video.calls(), 1);
        assert_eq!(danmu.calls(), 1);
    }

    #[test]
    fn query_order_prioritizes_traditional_alias_over_primary_chinese() {
        let client = BahamutClient::new("http://127.0.0.1");
        let ctx = MatchContext {
            subject_title: "赛博朋克：边缘行者 2".to_owned(),
            titles: vec![
                "赛博朋克：边缘行者 2".to_owned(),
                "Cyberpunk: Edgerunners 2".to_owned(),
                "サイバーパンク: エッジランナーズ２".to_owned(),
                "電馭叛客：邊緣行者 2".to_owned(),
            ],
            ..Default::default()
        };
        let queries = client.query_order(&ctx);
        assert_eq!(
            &queries[..4],
            &[
                "電馭叛客：邊緣行者".to_owned(),
                "サイバーパンク: エッジランナーズ".to_owned(),
                "Cyberpunk: Edgerunners".to_owned(),
                "赛博朋克：边缘行者".to_owned(),
            ]
        );
    }

    #[test]
    fn selects_group_with_search_video_sn_and_movie_group() {
        let mut groups = BTreeMap::new();
        groups.insert(
            "0".to_owned(),
            vec![EpisodeEntry {
                episode: serde_json::json!(1),
                video_sn: 35241,
            }],
        );
        groups.insert(
            "3".to_owned(),
            vec![EpisodeEntry {
                episode: serde_json::json!(1),
                video_sn: 39208,
            }],
        );
        let chosen = choose_group(&groups, Some(35241)).expect("group");
        assert_eq!(chosen[0].video_sn, 35241);
        let fallback = choose_group(&groups, Some(999)).expect("fallback");
        assert_eq!(fallback[0].video_sn, 35241);

        let mut movie = BTreeMap::new();
        movie.insert(
            "1".to_owned(),
            vec![EpisodeEntry {
                episode: serde_json::json!(1),
                video_sn: 39596,
            }],
        );
        movie.insert(
            "4".to_owned(),
            vec![EpisodeEntry {
                episode: serde_json::json!("1"),
                video_sn: 40000,
            }],
        );
        let chosen = choose_group(&movie, Some(39596)).expect("movie");
        assert_eq!(chosen[0].video_sn, 39596);
        assert_eq!(chosen[0].number(), Some(1));
    }

    #[test]
    fn parses_video_payload() {
        let body = r#"{"data":{"video":{"videoSn":35241,"title":"葬送的芙莉蓮 [1]"},"anime":{"title":"葬送的芙莉蓮 [1]","totalEpisode":28,"episodes":{"0":[{"episode":1,"videoSn":35241,"state":1},{"episode":2,"videoSn":35242,"state":0}],"3":[{"episode":1,"videoSn":39208,"state":0}]}}}}"#;
        let video = parse_video(body).expect("video");
        assert_eq!(video.anime_title, "葬送的芙莉蓮 [1]");
        assert_eq!(video.episode_number, Some(1));
        let group = choose_group(&video.episodes, Some(35241)).expect("group");
        assert_eq!(group.len(), 2);
    }

    #[test]
    fn parses_danmu_units_colors_positions_and_dedupes() {
        let body = r##"{"data":{"danmu":[{"text":"第一","color":"#FF00AA","position":0,"time":0,"sn":1},{"text":"顶部","color":"#ffffff","position":1,"time":15,"sn":2},{"text":"底部","color":"bad","position":2,"time":15599,"sn":3},{"text":"重复","color":"#FFFFFF","position":0,"time":10,"sn":1},{"text":"  ","color":"#FFFFFF","position":0,"time":11,"sn":4}]}}"##;
        let comments = parse_danmu(body).expect("danmu");
        assert_eq!(comments.len(), 3);
        assert_eq!(comments[0].time_ms, 0);
        assert_eq!(comments[0].color, "#FF00AA");
        assert_eq!(comments[1].mode, DanmakuMode::Top);
        assert_eq!(comments[1].time_ms, 1500);
        assert_eq!(comments[2].mode, DanmakuMode::Bottom);
        assert_eq!(comments[2].time_ms, 1_559_900);
        assert_eq!(comments[2].color, "#FFFFFF");
    }

    #[test]
    fn maps_api_error_object() {
        let error = parse_danmu(r#"{"error":{"code":400,"message":"無效的地區"}}"#).unwrap_err();
        assert!(error.message().contains("無效的地區"));
        let error =
            parse_video(r#"{"error":{"code":400,"message":"目前無此動畫或動畫授權已到期！"}}"#)
                .unwrap_err();
        assert!(error.message().contains("目前無此動畫"));
    }

    #[test]
    fn parses_manual_refs() {
        assert_eq!(parse_manual_ref("baha:35242"), Some(35242));
        assert_eq!(
            parse_manual_ref("https://ani.gamer.com.tw/animeVideo.php?sn=35242"),
            Some(35242)
        );
        assert_eq!(
            parse_manual_ref("https://ani.gamer.com.tw/animeRef.php?sn=127137"),
            None
        );
    }

    #[test]
    fn maps_season_numbering_by_index_when_site_uses_absolute_numbers() {
        let group: Vec<EpisodeEntry> = (13..=25)
            .enumerate()
            .map(|(index, number)| EpisodeEntry {
                episode: serde_json::json!(number),
                video_sn: 41_645 + index as u64,
            })
            .collect();
        let chosen = choose_episode(&group, &[1]).expect("episode 1");
        assert_eq!(chosen.video_sn, 41_645);
        assert_eq!(chosen.number(), Some(13));
        let chosen = choose_episode(&group, &[5]).expect("episode 5");
        assert_eq!(chosen.video_sn, 41_649);
        assert!(choose_episode(&group, &[26]).is_none());
    }

    #[test]
    fn fetches_parses_and_caches_bahamut_flow() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let search = server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"anime":[{"title":"葬送的芙莉蓮","video_sn":35241,"info":"年份：2023/09 共 28 集","score":5}]}"#,
                );
        });
        let video = server.mock(|when, then| {
            when.method(GET).path("/anime/v1/video.php");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"data":{"video":{"videoSn":35241,"title":"葬送的芙莉蓮 [1]"},"anime":{"title":"葬送的芙莉蓮 [1]","episodes":{"0":[{"episode":1,"videoSn":35241}],"3":[{"episode":1,"videoSn":39208}]}}}}"#,
                );
        });
        let danmu = server.mock(|when, then| {
            when.method(GET).path("/anime/v1/danmu.php");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r##"{"data":{"danmu":[{"text":"第一","color":"#FF00AA","position":0,"time":15,"sn":1},{"text":"顶部","color":"#FFFFFF","position":1,"time":20,"sn":2}]}}"##,
                );
        });

        let cache = tempfile::tempdir().expect("tempdir");
        let client = BahamutClient::new(server.base_url());
        let batch = client
            .fetch(&context(), cache.path(), false)
            .expect("fetch");
        assert_eq!(search.calls(), 1);
        assert_eq!(video.calls(), 1);
        assert_eq!(danmu.calls(), 1);
        assert_eq!(batch.source, DanmakuSource::Bahamut);
        assert_eq!(batch.title, "葬送的芙莉蓮");
        assert_eq!(batch.episode_label, "第 1 集");
        assert_eq!(batch.match_ref, "bahamut:35241");
        assert_eq!(batch.comments.len(), 2);
        assert_eq!(batch.comments[0].time_ms, 1500);
        assert_eq!(batch.comments[0].mode, DanmakuMode::Scroll);
        assert_eq!(batch.comments[0].color, "#FF00AA");
        assert_eq!(batch.comments[1].time_ms, 2000);
        assert_eq!(batch.comments[1].mode, DanmakuMode::Top);

        let cached = client
            .fetch(&context(), cache.path(), false)
            .expect("cached");
        assert_eq!(cached, batch);
        assert_eq!(danmu.calls(), 1);
        assert_eq!(search.calls(), 1);
        assert_eq!(video.calls(), 1);

        let refreshed = client
            .fetch(&context(), cache.path(), true)
            .expect("refreshed");
        assert_eq!(refreshed.comments.len(), 2);
        assert_eq!(search.calls(), 2);
        assert_eq!(video.calls(), 2);
        assert_eq!(danmu.calls(), 2);
    }

    #[test]
    fn mapped_video_sn_skips_search() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let search = server.mock(|when, then| {
            when.method(GET).path("/mobile_app/anime/v1/search.php");
            then.status(200).body("{}");
        });
        let video = server.mock(|when, then| {
            when.method(GET).path("/anime/v1/video.php");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"data":{"video":{"videoSn":35241,"title":"葬送的芙莉蓮 [1]"},"anime":{"title":"葬送的芙莉蓮 [1]","episodes":{"0":[{"episode":1,"videoSn":35241}]}}}}"#,
                );
        });
        let danmu = server.mock(|when, then| {
            when.method(GET).path("/anime/v1/danmu.php");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r##"{"data":{"danmu":[{"text":"映射命中","color":"#FFFFFF","position":0,"time":10,"sn":1}]}}"##,
                );
        });

        let mut ctx = context();
        ctx.mapped_bahamut_video_sn = Some(35241);
        let cache = tempfile::tempdir().expect("tempdir");
        let client = BahamutClient::new(server.base_url());
        let batch = client.fetch(&ctx, cache.path(), false).expect("fetch");
        assert_eq!(search.calls(), 0);
        assert_eq!(video.calls(), 1);
        assert_eq!(danmu.calls(), 1);
        assert_eq!(batch.match_ref, "bahamut:35241");
        assert_eq!(batch.comments[0].text, "映射命中");
    }

    #[test]
    fn manual_match_overrides_mapped_video_sn() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let video = server.mock(|when, then| {
            when.method(GET)
                .path("/anime/v1/video.php")
                .query_param("videoSn", "35241");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"data":{"video":{"videoSn":35241,"title":"葬送的芙莉蓮 [1]"},"anime":{"title":"葬送的芙莉蓮 [1]","episodes":{"0":[{"episode":1,"videoSn":35241}]}}}}"#,
                );
        });
        let danmu = server.mock(|when, then| {
            when.method(GET)
                .path("/anime/v1/danmu.php")
                .query_param("videoSn", "35241");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r##"{"data":{"danmu":[{"text":"手动优先","color":"#FFFFFF","position":0,"time":10,"sn":1}]}}"##,
                );
        });

        let mut ctx = context();
        ctx.mapped_bahamut_video_sn = Some(999_999);
        ctx.manual = Some("baha:35241".to_owned());
        let cache = tempfile::tempdir().expect("tempdir");
        let client = BahamutClient::new(server.base_url());
        let batch = client.fetch(&ctx, cache.path(), false).expect("fetch");
        assert_eq!(video.calls(), 1);
        assert_eq!(danmu.calls(), 1);
        assert_eq!(batch.match_ref, "bahamut:35241");
        assert_eq!(batch.comments[0].text, "手动优先");
    }

    fn video_body(video_sn: u64, anime_title: &str, episodes: &[(u32, u64)]) -> String {
        let entries: Vec<serde_json::Value> = episodes
            .iter()
            .map(|(episode, sn)| serde_json::json!({"episode": episode, "videoSn": sn}))
            .collect();
        serde_json::json!({
            "data": {
                "video": {
                    "videoSn": video_sn,
                    "title": format!("{anime_title} [1]"),
                },
                "anime": {
                    "title": format!("{anime_title} [1]"),
                    "episodes": {"0": entries},
                },
            },
        })
        .to_string()
    }

    #[test]
    fn search_titles_returns_candidates_and_dedupes_video_sn() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let search = server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "葬送的芙莉蓮");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"anime":[{"title":"葬送的芙莉蓮","video_sn":35241,"info":"年份：2023/09 共 28 集","score":5},{"title":"葬送的芙莉蓮","video_sn":35241,"info":"重复条目","score":4},{"title":"","video_sn":35242,"info":"空标题"},{"title":"没有编号","info":"缺少 video_sn"}]}"#,
                );
        });

        let client = BahamutClient::new(server.base_url());
        let candidates = client.search_titles("  葬送的芙莉蓮  ").expect("search");
        assert_eq!(search.calls(), 1);
        assert_eq!(
            candidates,
            vec![DanmakuTitleCandidate {
                source: DanmakuSource::Bahamut,
                source_label: "巴哈姆特動畫瘋".to_owned(),
                id: 35241,
                title: "葬送的芙莉蓮".to_owned(),
                detail: "年份：2023/09 共 28 集".to_owned(),
            }]
        );

        let blank = client.search_titles(" \t ").unwrap_err();
        assert!(matches!(blank, DanmakuError::NotFound(_)));
        assert_eq!(search.calls(), 1);
    }

    #[test]
    fn search_titles_retries_base_title_for_noisy_results() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let mut noisy_items: Vec<serde_json::Value> = (0..25)
            .map(|index| {
                serde_json::json!({
                    "title": format!("無關作品 {index}"),
                    "video_sn": 50_000 + index,
                    "info": "年份：2026/10 共 12 集",
                    "score": 4,
                })
            })
            .collect();
        noisy_items.push(serde_json::json!({
            "title": "我独自升级 第二季",
            "video_sn": 99999,
            "info": "年份：2025/01 共 13 集",
            "score": 4,
        }));
        let noisy = server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "我独自升级 第二季");
            then.status(200)
                .header("content-type", "application/json")
                .body(serde_json::json!({"anime": noisy_items}).to_string());
        });
        let base = server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "我独自升级");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"anime":[{"title":"我獨自升級 第二季","video_sn":41645,"info":"年份：2025/01 共 13 集","score":5}]}"#,
                );
        });

        let client = BahamutClient::new(server.base_url());
        let candidates = client.search_titles("我独自升级 第二季").expect("search");
        assert_eq!(noisy.calls(), 1);
        assert_eq!(base.calls(), 1);
        assert_eq!(
            candidates,
            vec![DanmakuTitleCandidate {
                source: DanmakuSource::Bahamut,
                source_label: "巴哈姆特動畫瘋".to_owned(),
                id: 41645,
                title: "我獨自升級 第二季".to_owned(),
                detail: "年份：2025/01 共 13 集".to_owned(),
            }]
        );
    }

    #[test]
    fn search_titles_filters_noisy_results_when_base_title_has_no_hits() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let noisy_items: Vec<serde_json::Value> = (0..25)
            .map(|index| {
                serde_json::json!({
                    "title": format!("無關作品 {index}"),
                    "video_sn": 60_000 + index,
                    "info": "年份：2026/10 共 12 集",
                    "score": 4,
                })
            })
            .collect();
        let noisy = server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "赛博朋克：边缘行者 2");
            then.status(200)
                .header("content-type", "application/json")
                .body(serde_json::json!({"anime": noisy_items}).to_string());
        });
        let base = server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "赛博朋克：边缘行者");
            then.status(200)
                .header("content-type", "application/json")
                .body(r#"{"anime":[]}"#);
        });

        let client = BahamutClient::new(server.base_url());
        let candidates = client
            .search_titles("赛博朋克：边缘行者 2")
            .expect("search");
        assert_eq!(noisy.calls(), 1);
        assert_eq!(base.calls(), 1);
        assert!(candidates.is_empty(), "{candidates:?}");
    }

    #[test]
    fn manual_title_overrides_mapped_video_sn() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let search = server.mock(|when, then| {
            when.method(GET).path("/mobile_app/anime/v1/search.php");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"anime":[{"title":"葬送的芙莉蓮","video_sn":35241,"info":"年份：2023/09 共 28 集","score":5}]}"#,
                );
        });
        let manual_video = server.mock(|when, then| {
            when.method(GET)
                .path("/anime/v1/video.php")
                .query_param("videoSn", "35241");
            then.status(200)
                .header("content-type", "application/json")
                .body(video_body(35241, "葬送的芙莉蓮", &[(1, 35241), (2, 35242)]));
        });
        let manual_danmu = server.mock(|when, then| {
            when.method(GET)
                .path("/anime/v1/danmu.php")
                .query_param("videoSn", "35241");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r##"{"data":{"danmu":[{"text":"手动标题优先","color":"#FFFFFF","position":0,"time":15,"sn":1}]}}"##,
                );
        });
        let mapped_video = server.mock(|when, then| {
            when.method(GET)
                .path("/anime/v1/video.php")
                .query_param("videoSn", "41645");
            then.status(200)
                .header("content-type", "application/json")
                .body(video_body(41645, "我獨自升級 第二季", &[(1, 41645)]));
        });
        let mapped_danmu = server.mock(|when, then| {
            when.method(GET)
                .path("/anime/v1/danmu.php")
                .query_param("videoSn", "41645");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r##"{"data":{"danmu":[{"text":"映射不该出现","color":"#FFFFFF","position":0,"time":15,"sn":1}]}}"##,
                );
        });

        let mut ctx = context();
        ctx.manual_bahamut_video_sn = Some(35241);
        ctx.mapped_bahamut_video_sn = Some(41645);
        let cache = tempfile::tempdir().expect("tempdir");
        let client = BahamutClient::new(server.base_url());
        let batch = client.fetch(&ctx, cache.path(), false).expect("fetch");

        assert_eq!(search.calls(), 0);
        assert_eq!(manual_video.calls(), 1);
        assert_eq!(manual_danmu.calls(), 1);
        assert_eq!(mapped_video.calls(), 0);
        assert_eq!(mapped_danmu.calls(), 0);
        assert_eq!(batch.match_ref, "bahamut:35241");
        assert_eq!(batch.title, "葬送的芙莉蓮");
        assert_eq!(batch.episode_label, "第 1 集");
        assert_eq!(batch.comments.len(), 1);
        assert_eq!(batch.comments[0].time_ms, 1500);
        assert_eq!(batch.comments[0].text, "手动标题优先");
    }

    #[test]
    fn manual_title_failure_does_not_fall_back_to_mapped_or_search() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let manual_video = server.mock(|when, then| {
            when.method(GET)
                .path("/anime/v1/video.php")
                .query_param("videoSn", "999999");
            then.status(200)
                .header("content-type", "application/json")
                .body(r#"{"error":{"code":400,"message":"目前無此動畫或動畫授權已到期！"}}"#);
        });
        let manual_danmu = server.mock(|when, then| {
            when.method(GET)
                .path("/anime/v1/danmu.php")
                .query_param("videoSn", "999999");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r##"{"data":{"danmu":[{"text":"不该出现","color":"#FFFFFF","position":0,"time":15,"sn":1}]}}"##,
                );
        });
        let mapped_video = server.mock(|when, then| {
            when.method(GET)
                .path("/anime/v1/video.php")
                .query_param("videoSn", "35241");
            then.status(200)
                .header("content-type", "application/json")
                .body(video_body(35241, "葬送的芙莉蓮", &[(1, 35241)]));
        });
        let mapped_danmu = server.mock(|when, then| {
            when.method(GET)
                .path("/anime/v1/danmu.php")
                .query_param("videoSn", "35241");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r##"{"data":{"danmu":[{"text":"映射回退","color":"#FFFFFF","position":0,"time":15,"sn":1}]}}"##,
                );
        });
        let search = server.mock(|when, then| {
            when.method(GET).path("/mobile_app/anime/v1/search.php");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"anime":[{"title":"葬送的芙莉蓮","video_sn":35241,"info":"年份：2023/09 共 28 集","score":5}]}"#,
                );
        });

        let mut ctx = context();
        ctx.manual_bahamut_video_sn = Some(999_999);
        ctx.mapped_bahamut_video_sn = Some(35241);
        let cache = tempfile::tempdir().expect("tempdir");
        let client = BahamutClient::new(server.base_url());
        let error = client.fetch(&ctx, cache.path(), false).unwrap_err();

        assert!(matches!(&error, DanmakuError::Network(_)), "{error:?}");
        assert!(
            error.message().contains("目前無此動畫"),
            "{}",
            error.message()
        );
        assert_eq!(manual_video.calls(), 1);
        assert_eq!(manual_danmu.calls(), 0);
        assert_eq!(mapped_video.calls(), 0);
        assert_eq!(mapped_danmu.calls(), 0);
        assert_eq!(search.calls(), 0);
    }

    #[test]
    fn search_titles_many_merges_and_dedupes_alias_results() {
        use httpmock::prelude::*;

        let server = MockServer::start();
        let simplified = server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "我独自升级 第二季");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"anime":[{"title":"我獨自升級 第二季","video_sn":41645,"info":"年份：2025/01 共 13 集","score":5}]}"#,
                );
        });
        let traditional = server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "我獨自升級 第二季");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"anime":[{"title":"我獨自升級 第二季","video_sn":41645,"info":"年份：2025/01 共 13 集","score":5},{"title":"我獨自升級","video_sn":36882,"info":"年份：2024/01 共 12 集","score":4}]}"#,
                );
        });

        let client = BahamutClient::new(server.base_url());
        let queries = [
            "我独自升级 第二季".to_owned(),
            "我獨自升級 第二季".to_owned(),
        ];
        let candidates = client.search_titles_many(&queries).expect("search");
        assert_eq!(simplified.calls(), 1);
        assert_eq!(traditional.calls(), 1);
        assert_eq!(
            candidates,
            vec![
                DanmakuTitleCandidate {
                    source: DanmakuSource::Bahamut,
                    source_label: "巴哈姆特動畫瘋".to_owned(),
                    id: 41645,
                    title: "我獨自升級 第二季".to_owned(),
                    detail: "年份：2025/01 共 13 集".to_owned(),
                },
                DanmakuTitleCandidate {
                    source: DanmakuSource::Bahamut,
                    source_label: "巴哈姆特動畫瘋".to_owned(),
                    id: 36882,
                    title: "我獨自升級".to_owned(),
                    detail: "年份：2024/01 共 12 集".to_owned(),
                },
            ]
        );

        let empty_first = server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "我独自升级");
            then.status(200)
                .header("content-type", "application/json")
                .body(r#"{"anime":[]}"#);
        });
        let alias_second = server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "俺だけレベルアップな件");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"anime":[{"title":"我獨自升級","video_sn":36882,"info":"年份：2024/01 共 12 集","score":5}]}"#,
                );
        });
        let candidates = client
            .search_titles_many(&["我独自升级".to_owned(), "俺だけレベルアップな件".to_owned()])
            .expect("search");
        assert_eq!(empty_first.calls(), 1);
        assert_eq!(alias_second.calls(), 1);
        assert_eq!(
            candidates,
            vec![DanmakuTitleCandidate {
                source: DanmakuSource::Bahamut,
                source_label: "巴哈姆特動畫瘋".to_owned(),
                id: 36882,
                title: "我獨自升級".to_owned(),
                detail: "年份：2024/01 共 12 集".to_owned(),
            }]
        );
    }
}
