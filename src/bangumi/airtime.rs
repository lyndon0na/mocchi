//! AniList 放送时刻。
//!
//! Bangumi 的 `episode.airdate` 只有日期，且 subject infobox 里没有 AniList
//! ID。优先用 BangumiExtLinker 的 `bgm_id -> anilist_id` 直接映射，但直接
//! 映射也要按原文标题、开始年份和集数校验；指向另一季时退回 AniList 标题
//! 搜索。映射成功后缓存 subject -> media，再按 media 缓存整季
//! `airingSchedule`。网络层通过 `AirtimeSource` 抽象，单元测试只使用内存
//! 或 httpmock 数据源。新番更新表不逐条拉整季，而是查询本周前后数周的
//! `Page.airingSchedules`，再按标题、年份、集数与本地日历条目匹配。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::bangumi::cache::Cache;
use crate::bangumi::ext_linker::{BangumiExtLinker, LinkMap};
use crate::bangumi::schedule_catalog::{BangumiSchedule, BangumiScheduleMap, ScheduleCatalog};

const DEFAULT_ANILIST_API: &str = "https://graphql.anilist.co";
const SEARCH_LIMIT: i32 = 10;
const SCORE_THRESHOLD: i32 = 60;
const FAILURE_BACKOFF_START: u64 = 6 * 60 * 60;
const FAILURE_BACKOFF_MAX: u64 = 24 * 60 * 60;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);
/// 停播、改档不会改变集数，排期必须定期重拉才能跟上 AniList 的调整。
const SCHEDULE_TTL: Duration = Duration::from_secs(6 * 60 * 60);
/// 更新表查询前后各三周：向前的窗口用于找固定档，向后的窗口同时发现
/// 本周仍在更新和即将开播的条目，不再依赖 Bangumi 按季度切换的日历。
const WEEK_SCHEDULE_MARGIN: i64 = 21 * 24 * 60 * 60;
const WEEK_SCHEDULE_MAX_PAGES: i32 = 30;

const SEARCH_QUERY: &str = r#"
query ($search: String, $perPage: Int) {
  Page(page: 1, perPage: $perPage) {
    media(search: $search, type: ANIME, sort: SEARCH_MATCH) {
      id
      title { romaji native english }
      startDate { year month day }
      episodes
      format
      averageScore
      isAdult
      coverImage { large medium }
    }
  }
}
"#;

const SCHEDULE_QUERY: &str = r#"
query ($id: Int, $page: Int) {
  Media(id: $id, type: ANIME) {
    id
    airingSchedule(page: $page, perPage: 50) {
      pageInfo { hasNextPage }
      nodes { episode airingAt }
    }
  }
}
"#;

const WEEK_SCHEDULE_QUERY: &str = r#"
query ($from: Int, $to: Int, $page: Int) {
  Page(page: $page, perPage: 50) {
    pageInfo { hasNextPage }
    airingSchedules(airingAt_greater: $from, airingAt_lesser: $to) {
      episode
      airingAt
      mediaId
      media {
        id
        title { romaji native english }
        startDate { year month day }
        episodes
        format
        averageScore
        isAdult
        coverImage { large medium }
      }
    }
  }
}
"#;

const STREAMING_QUERY: &str = r#"
query ($id: Int) {
  Media(id: $id, type: ANIME) {
    id
    episodes
    streamingEpisodes { title thumbnail url site }
  }
}
"#;

const MEDIA_INFO_QUERY: &str = r#"
query ($id: Int) {
  Media(id: $id) {
    id
    title { romaji native english }
    startDate { year month day }
    episodes
    format
    averageScore
    isAdult
    coverImage { large medium }
  }
}
"#;

/// 一部番在 AniList 上的整季放送时刻。`nodes` 的 key 是集号（四舍五入），
/// value 是 epoch 秒。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiringSchedule {
    pub media_id: i64,
    pub nodes: BTreeMap<i32, i64>,
    /// 抓取时已知的总集数。新增集数后据此重新拉整季。
    #[serde(default)]
    pub episode_count: i32,
    #[serde(default)]
    pub fetched_at: u64,
}

impl AiringSchedule {
    pub fn airing_at(&self, episode: f64) -> Option<i64> {
        let number = episode.round() as i32;
        self.nodes.get(&number).copied().filter(|value| *value > 0)
    }
}

/// 向 AniList 查询所需的条目信息。`title` 必须是 Bangumi 的原文名。
#[derive(Debug, Clone, Default)]
pub struct AirtimeRequest {
    pub subject_id: i32,
    pub title: String,
    pub year: Option<i32>,
    pub episodes: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MediaTitle {
    #[serde(default)]
    pub romaji: Option<String>,
    #[serde(default)]
    pub native: Option<String>,
    #[serde(default)]
    pub english: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FuzzyDate {
    #[serde(default)]
    pub year: Option<i32>,
    #[serde(default)]
    pub month: Option<i32>,
    #[serde(default)]
    pub day: Option<i32>,
}

impl FuzzyDate {
    pub fn date_text(&self) -> String {
        match (self.year, self.month, self.day) {
            (Some(year), Some(month), Some(day))
                if (1..=12).contains(&month) && (1..=31).contains(&day) =>
            {
                format!("{year:04}-{month:02}-{day:02}")
            }
            _ => String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MediaCover {
    #[serde(default)]
    pub large: Option<String>,
    #[serde(default)]
    pub medium: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MediaCandidate {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub title: MediaTitle,
    #[serde(default, rename = "startDate")]
    pub start_date: FuzzyDate,
    #[serde(default)]
    pub episodes: Option<i32>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default, rename = "averageScore")]
    pub average_score: Option<i32>,
    #[serde(default, rename = "isAdult")]
    pub is_adult: Option<bool>,
    #[serde(default, rename = "coverImage")]
    pub cover_image: Option<MediaCover>,
}

impl MediaCandidate {
    fn titles(&self) -> impl Iterator<Item = &str> {
        [
            self.title.native.as_deref(),
            self.title.romaji.as_deref(),
            self.title.english.as_deref(),
        ]
        .into_iter()
        .flatten()
        .filter(|title| !title.trim().is_empty())
    }

    pub fn preferred_title(&self) -> &str {
        self.titles().next().unwrap_or("")
    }

    pub fn cover_urls(&self) -> (String, String) {
        let Some(cover) = self.cover_image.as_ref() else {
            return (String::new(), String::new());
        };
        let large = cover
            .large
            .as_deref()
            .filter(|value| !value.trim().is_empty());
        let medium = cover
            .medium
            .as_deref()
            .filter(|value| !value.trim().is_empty());
        match (large, medium) {
            (Some(large), Some(medium)) => (large.to_owned(), medium.to_owned()),
            (Some(large), None) => (large.to_owned(), large.to_owned()),
            (None, Some(medium)) => (medium.to_owned(), medium.to_owned()),
            (None, None) => (String::new(), String::new()),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct AiringNode {
    #[serde(default)]
    pub episode: i32,
    #[serde(default, rename = "airingAt")]
    pub airing_at: i64,
}

/// 整周放送查询返回的单集记录。`media` 用于把 AniList 条目和 Bangumi
/// 日历条目按标题、开播年份与集数匹配，不依赖逐个条目的额外查询。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WeeklyAiringNode {
    #[serde(default)]
    pub episode: i32,
    #[serde(default, rename = "airingAt")]
    pub airing_at: i64,
    #[serde(default, rename = "mediaId")]
    pub media_id: i64,
    #[serde(default)]
    pub media: MediaCandidate,
}

/// 日历条目在当前本机周内的放送时刻。`air_this_week` 为 false 时，
/// `air_at` 是按前后几周的同档记录投回本周的固定时段，`episode` 为 0。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeekAirtime {
    pub air_at: i64,
    pub episode: i32,
    pub air_this_week: bool,
}

/// 新番更新表查询需要额外的 Bangumi 星期，用来在同一条目一周多集时
/// 优先选择与 Bangumi 分组一致的那一集。
#[derive(Debug, Clone)]
pub struct WeekAirtimeRequest {
    pub request: AirtimeRequest,
    pub weekday: i32,
}

/// AniList 的 `streamingEpisodes` 没有集号字段，编号只在标题里
/// （`Episode 1 - ...`）；列表也可能混入同系列其它季的集。
#[derive(Debug, Clone, Default, Deserialize)]
pub struct StreamingEpisode {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub thumbnail: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct StreamingListing {
    /// AniList 记录的本季总集数；未知时为空。
    #[serde(default)]
    pub episodes: Option<i32>,
    #[serde(default)]
    pub items: Vec<StreamingEpisode>,
}

/// 可替换的网络层。测试实现不访问真实 AniList。
pub trait AirtimeSource: Send + Sync {
    fn search(&self, title: &str) -> Result<Vec<MediaCandidate>, String>;
    fn media(&self, media_id: i64) -> Result<Option<MediaCandidate>, String>;
    fn airing_schedule(&self, media_id: i64) -> Result<Vec<AiringNode>, String>;

    /// 当前时间窗内所有条目的放送记录，供新番更新表一次补齐整周时刻。
    fn airing_schedules(&self, _from: i64, _to: i64) -> Result<Vec<WeeklyAiringNode>, String> {
        Err("AniList 整周放送时刻未启用".to_owned())
    }
}

pub struct AniListClient {
    agent: ureq::Agent,
    endpoint: String,
    user_agent: String,
}

impl AniListClient {
    pub fn new() -> Self {
        Self::with_endpoint(
            std::env::var("MOCHI_ANILIST_API").unwrap_or_else(|_| DEFAULT_ANILIST_API.to_owned()),
        )
    }

    fn with_endpoint(endpoint: String) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(REQUEST_TIMEOUT))
            .timeout_connect(Some(Duration::from_secs(4)))
            .http_status_as_error(false)
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
            endpoint: endpoint.trim_end_matches('/').to_owned(),
            user_agent: format!(
                "lyndon0na/mocchi/{} (https://github.com/lyndon0na/mocchi)",
                env!("CARGO_PKG_VERSION")
            ),
        }
    }

    fn post<T: DeserializeOwned>(
        &self,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<T, String> {
        #[derive(Deserialize)]
        struct ErrorItem {
            #[serde(default)]
            message: String,
        }

        #[derive(Deserialize)]
        struct Envelope<T> {
            data: Option<T>,
            #[serde(default)]
            errors: Vec<ErrorItem>,
        }

        let body = serde_json::json!({
            "query": query,
            "variables": variables,
        });
        let text = serde_json::to_string(&body)
            .map_err(|error| format!("AniList 请求序列化失败：{error}"))?;
        let mut response = self
            .agent
            .post(&self.endpoint)
            .header("User-Agent", &self.user_agent)
            .header("Accept", "application/json")
            .header("Content-Type", "application/json")
            .send(text.as_str())
            .map_err(|error| format!("AniList 网络失败：{error}"))?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|error| format!("AniList 响应读取失败：{error}"))?;
        if !(200..300).contains(&status) {
            return Err(format!("AniList 返回 HTTP {status}"));
        }
        let envelope: Envelope<T> = serde_json::from_str(&body)
            .map_err(|error| format!("AniList 响应解析失败：{error}"))?;
        if !envelope.errors.is_empty() {
            let message = envelope
                .errors
                .iter()
                .map(|error| error.message.as_str())
                .filter(|message| !message.is_empty())
                .collect::<Vec<_>>()
                .join("；");
            return Err(if message.is_empty() {
                "AniList 返回 GraphQL 错误".to_owned()
            } else {
                format!("AniList：{message}")
            });
        }
        envelope
            .data
            .ok_or_else(|| "AniList 响应缺少 data".to_owned())
    }

    /// 某条 AniList 条目的流媒体分集（含缩略图）。条目不存在时返回空列表。
    pub fn streaming_listing(&self, media_id: i64) -> Result<StreamingListing, String> {
        #[derive(Deserialize)]
        struct Data {
            #[serde(default, rename = "Media")]
            media: Option<Media>,
        }
        #[derive(Deserialize)]
        struct Media {
            #[serde(default)]
            episodes: Option<i32>,
            #[serde(default, rename = "streamingEpisodes")]
            streaming_episodes: Vec<StreamingEpisode>,
        }

        let data: Data = self.post(STREAMING_QUERY, serde_json::json!({ "id": media_id }))?;
        Ok(data
            .media
            .map(|media| StreamingListing {
                episodes: media.episodes,
                items: media.streaming_episodes,
            })
            .unwrap_or_default())
    }
}

impl Default for AniListClient {
    fn default() -> Self {
        Self::new()
    }
}

impl AirtimeSource for AniListClient {
    fn search(&self, title: &str) -> Result<Vec<MediaCandidate>, String> {
        #[derive(Deserialize)]
        struct Data {
            #[serde(default, rename = "Page")]
            page: Option<Page>,
        }
        #[derive(Deserialize, Default)]
        struct Page {
            #[serde(default)]
            media: Vec<MediaCandidate>,
        }

        let data: Data = self.post(
            SEARCH_QUERY,
            serde_json::json!({
                "search": title,
                "perPage": SEARCH_LIMIT,
            }),
        )?;
        Ok(data.page.unwrap_or_default().media)
    }

    fn media(&self, media_id: i64) -> Result<Option<MediaCandidate>, String> {
        #[derive(Deserialize)]
        struct Data {
            #[serde(default, rename = "Media")]
            media: Option<MediaCandidate>,
        }

        let data: Data = self.post(MEDIA_INFO_QUERY, serde_json::json!({ "id": media_id }))?;
        Ok(data.media)
    }

    fn airing_schedule(&self, media_id: i64) -> Result<Vec<AiringNode>, String> {
        #[derive(Deserialize)]
        struct Data {
            #[serde(default, rename = "Media")]
            media: Option<Media>,
        }
        #[derive(Deserialize)]
        struct Media {
            #[serde(default, rename = "airingSchedule")]
            airing_schedule: Option<Connection>,
        }
        #[derive(Deserialize, Default)]
        struct Connection {
            #[serde(default)]
            nodes: Vec<AiringNode>,
            #[serde(default, rename = "pageInfo")]
            page_info: PageInfo,
        }
        #[derive(Deserialize, Default)]
        struct PageInfo {
            #[serde(default, rename = "hasNextPage")]
            has_next_page: bool,
        }

        let mut nodes = Vec::new();
        for page in 1..=10 {
            let data: Data = self.post(
                SCHEDULE_QUERY,
                serde_json::json!({ "id": media_id, "page": page }),
            )?;
            let connection = data
                .media
                .and_then(|media| media.airing_schedule)
                .unwrap_or_default();
            nodes.extend(connection.nodes);
            if !connection.page_info.has_next_page {
                break;
            }
        }
        Ok(nodes)
    }

    fn airing_schedules(&self, from: i64, to: i64) -> Result<Vec<WeeklyAiringNode>, String> {
        #[derive(Deserialize)]
        struct Data {
            #[serde(default, rename = "Page")]
            page: Option<Page>,
        }
        #[derive(Deserialize, Default)]
        struct Page {
            #[serde(default, rename = "airingSchedules")]
            airing_schedules: Vec<WeeklyAiringNode>,
            #[serde(default, rename = "pageInfo")]
            page_info: PageInfo,
        }
        #[derive(Deserialize, Default)]
        struct PageInfo {
            #[serde(default, rename = "hasNextPage")]
            has_next_page: bool,
        }

        let mut nodes = Vec::new();
        for page in 1..=WEEK_SCHEDULE_MAX_PAGES {
            let data: Data = self.post(
                WEEK_SCHEDULE_QUERY,
                serde_json::json!({
                    "from": from,
                    "to": to,
                    "page": page,
                }),
            )?;
            let page = data.page.unwrap_or_default();
            for mut node in page.airing_schedules {
                if node.media.id == 0 {
                    node.media.id = node.media_id;
                }
                nodes.push(node);
            }
            if !page.page_info.has_next_page {
                break;
            }
        }
        Ok(nodes)
    }
}

#[cfg(test)]
struct DisabledSource;

#[cfg(test)]
impl AirtimeSource for DisabledSource {
    fn search(&self, _title: &str) -> Result<Vec<MediaCandidate>, String> {
        Err("AniList 放送时刻未启用".to_owned())
    }

    fn media(&self, _media_id: i64) -> Result<Option<MediaCandidate>, String> {
        Err("AniList 放送时刻未启用".to_owned())
    }

    fn airing_schedule(&self, _media_id: i64) -> Result<Vec<AiringNode>, String> {
        Err("AniList 放送时刻未启用".to_owned())
    }
}

/// 映射与整季时刻都落在 `MOCHI_CACHE_DIR` 下。映射只在换季时重新校验；
/// 排期每 6 小时、新增集数或上次失败退避结束后重新访问 AniList。
pub struct AirtimeResolver {
    cache: Cache,
    source: Arc<dyn AirtimeSource>,
    linker: BangumiExtLinker,
    schedule_catalog: ScheduleCatalog,
    enabled: bool,
}

impl AirtimeResolver {
    pub fn new() -> Self {
        let cache = Cache::new();
        Self {
            cache: cache.clone(),
            source: Arc::new(AniListClient::new()),
            linker: BangumiExtLinker::new(),
            schedule_catalog: ScheduleCatalog::new(cache),
            enabled: true,
        }
    }

    #[cfg(test)]
    pub fn disabled() -> Self {
        let cache = Cache::new();
        Self {
            cache: cache.clone(),
            source: Arc::new(DisabledSource),
            linker: BangumiExtLinker::disabled(),
            schedule_catalog: ScheduleCatalog::disabled(cache),
            enabled: false,
        }
    }

    #[cfg(test)]
    fn with_source(cache: Cache, source: Arc<dyn AirtimeSource>) -> Self {
        Self::with_linker(cache, source, BangumiExtLinker::disabled())
    }

    #[cfg(test)]
    fn with_linker(cache: Cache, source: Arc<dyn AirtimeSource>, linker: BangumiExtLinker) -> Self {
        Self {
            schedule_catalog: ScheduleCatalog::disabled(cache.clone()),
            cache,
            source,
            linker,
            enabled: true,
        }
    }

    #[cfg(test)]
    fn with_schedule_catalog(mut self, catalog: ScheduleCatalog) -> Self {
        self.schedule_catalog = catalog;
        self
    }

    /// 批量解析；失败的条目直接缺省，调用方回退到 Bangumi 日期。
    pub fn resolve_many(&self, requests: &[AirtimeRequest]) -> HashMap<i32, AiringSchedule> {
        let mut resolved = HashMap::new();
        if !self.enabled {
            return resolved;
        }
        if requests.is_empty() {
            return resolved;
        }
        let now = now_secs();
        let season = local_season_key(now);
        let links = self.linker.snapshot();
        let mut source_failed = false;
        for request in requests {
            if let Some(schedule) =
                self.resolve_one(request, now, &season, &mut source_failed, &links)
            {
                resolved.insert(request.subject_id, schedule);
            }
            // 离线时不要让 50 部番各等一次超时；本次刷新先停在这里，
            // 剩下的条目继续按 Bangumi 日期回退。
            if source_failed {
                break;
            }
        }
        resolved
    }

    /// 一次查询本周前后数周的 AniList 放送记录，为 Bangumi 日历条目匹配
    /// 本周实际集数，或按固定周档投回本周时刻。失败或无法匹配的条目直接
    /// 缺省，界面归入「时间待定」。
    pub fn resolve_week(
        &self,
        week_start: i64,
        week_end: i64,
        requests: &[WeekAirtimeRequest],
    ) -> HashMap<i32, WeekAirtime> {
        self.resolve_week_inner(week_start, week_end, requests, true)
    }

    /// 只读已有的整周缓存，供刷新时的旧数据预览使用，不阻塞网络请求。
    pub fn cached_week(
        &self,
        week_start: i64,
        week_end: i64,
        requests: &[WeekAirtimeRequest],
    ) -> HashMap<i32, WeekAirtime> {
        self.resolve_week_inner(week_start, week_end, requests, false)
    }

    /// 当前本周前后三周的全部 AniList 放送节点。调用方可以据此发现
    /// Bangumi 当前季度日历里没有的长篇、跨季番和即将开播条目。
    pub fn week_nodes(
        &self,
        week_start: i64,
        week_end: i64,
        allow_network: bool,
    ) -> Vec<WeeklyAiringNode> {
        if !self.enabled || week_end <= week_start {
            return Vec::new();
        }
        let key = week_schedule_key(week_start);
        let cached = self.cache.load::<Vec<WeeklyAiringNode>>(&key, SCHEDULE_TTL);
        match cached {
            Some(cached) if cached.fresh || !allow_network => cached.data,
            Some(cached) => self
                .fetch_week_schedule(week_start, week_end, &key)
                .unwrap_or(cached.data),
            None if allow_network => self
                .fetch_week_schedule(week_start, week_end, &key)
                .unwrap_or_default(),
            None => Vec::new(),
        }
    }

    pub fn schedule_catalog(&self, allow_network: bool) -> BangumiScheduleMap {
        if !self.enabled {
            return HashMap::new();
        }
        self.schedule_catalog.entries(allow_network)
    }

    /// BangumiExtLinker 的 AniList → Bangumi 反向映射，用于补齐
    /// `bangumi-data` 没收录但 AniList 有本周放送记录的条目。
    pub fn link_snapshot(&self, allow_network: bool) -> Option<Arc<LinkMap>> {
        if !self.enabled {
            return None;
        }
        if allow_network {
            Some(self.linker.snapshot())
        } else {
            self.linker.cached_snapshot()
        }
    }

    fn resolve_week_inner(
        &self,
        week_start: i64,
        week_end: i64,
        requests: &[WeekAirtimeRequest],
        allow_network: bool,
    ) -> HashMap<i32, WeekAirtime> {
        if !self.enabled || requests.is_empty() || week_end <= week_start {
            return HashMap::new();
        }
        let nodes = self.week_nodes(week_start, week_end, allow_network);
        let catalog = self.schedule_catalog.entries(allow_network);
        self.match_week_schedule(requests, &nodes, week_start, week_end, &catalog)
    }

    fn fetch_week_schedule(
        &self,
        week_start: i64,
        week_end: i64,
        key: &str,
    ) -> Option<Vec<WeeklyAiringNode>> {
        let now = now_secs();
        let fail_key = failure_key("week-schedule", week_start);
        if self.backing_off(&fail_key, now) {
            return None;
        }
        let window_start = week_start.saturating_sub(WEEK_SCHEDULE_MARGIN);
        let window_end = week_end.saturating_add(WEEK_SCHEDULE_MARGIN);
        match self
            .source
            .airing_schedules(window_start.saturating_sub(1), window_end)
        {
            Ok(nodes) => {
                let nodes = nodes
                    .into_iter()
                    .filter(|node| {
                        node.media.id > 0
                            && node.episode > 0
                            && node.airing_at >= window_start
                            && node.airing_at < window_end
                    })
                    .collect::<Vec<_>>();
                let _ = self.cache.store(key, &nodes);
                let _ = self.cache.remove(&fail_key);
                Some(nodes)
            }
            Err(error) => {
                self.record_failure(&fail_key, now, &error);
                None
            }
        }
    }

    fn match_week_schedule(
        &self,
        requests: &[WeekAirtimeRequest],
        nodes: &[WeeklyAiringNode],
        week_start: i64,
        week_end: i64,
        catalog: &BangumiScheduleMap,
    ) -> HashMap<i32, WeekAirtime> {
        let mut resolved = HashMap::new();
        let mut used_media = HashSet::new();
        let mut covered_requests = vec![false; requests.len()];

        for (index, requirement) in requests.iter().enumerate() {
            let entry = catalog.get(&requirement.request.subject_id);
            if entry.is_some_and(|entry| !catalog_premiered_by(entry, week_end)) {
                covered_requests[index] = true;
                continue;
            }
            let premiere = entry.and_then(|entry| {
                entry
                    .begin
                    .or_else(|| (entry.start > 0).then_some(entry.start))
            });
            let media_id = entry.and_then(|entry| entry.anilist_id.filter(|id| *id > 0));
            let mut airtime = None;
            if let Some(media_id) = media_id {
                used_media.insert(media_id);
                if let Some(node) = choose_week_node(
                    nodes,
                    media_id,
                    week_start,
                    week_end,
                    requirement.weekday,
                    premiere,
                ) {
                    airtime = Some(WeekAirtime {
                        air_at: node.airing_at,
                        episode: node.episode,
                        air_this_week: true,
                    });
                }
            }
            if airtime.is_none() {
                if let Some(entry) = entry {
                    airtime =
                        catalog_week_airtime(entry, week_start, week_end, requirement.weekday);
                }
            }
            if airtime.is_none() {
                if let Some(media_id) = media_id {
                    let has_started = match entry {
                        Some(entry) => catalog_premiered_by(entry, week_end),
                        None => media_started_by(nodes, media_id, week_end),
                    };
                    if has_started {
                        if let Some((weekday, minute)) = regular_week_slot(
                            nodes.iter().filter(|node| node.media.id == media_id),
                            requirement.weekday,
                            week_start,
                        ) {
                            if let Some(air_at) = local_week_slot(week_start, weekday, minute) {
                                airtime = Some(WeekAirtime {
                                    air_at,
                                    episode: 0,
                                    air_this_week: false,
                                });
                            }
                        }
                    }
                }
            }
            if let Some(airtime) = airtime {
                resolved.insert(requirement.request.subject_id, airtime);
                covered_requests[index] = true;
            } else if media_id.is_some() {
                // 目录已经给出可信的 AniList 对应关系，只是本轮没有可用
                // 放送节点；宁可留在待定，也不要再模糊匹配到别的作品。
                covered_requests[index] = true;
            }
        }

        let mut media_by_id: HashMap<i64, MediaCandidate> = HashMap::new();
        for node in nodes {
            if node.media.id > 0 && !used_media.contains(&node.media.id) {
                media_by_id
                    .entry(node.media.id)
                    .or_insert_with(|| node.media.clone());
            }
        }

        let link_map = self.linker.cached_snapshot();
        let mut pairs = Vec::new();
        for (index, item) in requests.iter().enumerate() {
            if covered_requests[index] {
                continue;
            }
            let cached_media_id = self
                .cache
                .load::<Mapping>(&mapping_key(item.request.subject_id), Duration::ZERO)
                .map(|mapped| mapped.data.media_id);
            let linked_media_id = link_map
                .as_ref()
                .and_then(|links| links.get(item.request.subject_id));
            for candidate in media_by_id.values() {
                let score = score_candidate(&item.request, candidate);
                if score < SCORE_THRESHOLD {
                    continue;
                }
                let bonus = if cached_media_id == Some(candidate.id) {
                    50
                } else if linked_media_id == Some(candidate.id) {
                    30
                } else {
                    0
                };
                pairs.push((score.saturating_add(bonus), index, candidate.id));
            }
        }
        pairs.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| right.2.cmp(&left.2)));

        let mut used_requests = covered_requests;
        for (_, index, media_id) in pairs {
            if used_requests[index] || used_media.contains(&media_id) {
                continue;
            }
            let requirement = &requests[index];
            let entry = catalog.get(&requirement.request.subject_id);
            let premiere = entry.and_then(|entry| {
                entry
                    .begin
                    .or_else(|| (entry.start > 0).then_some(entry.start))
            });
            if let Some(node) = choose_week_node(
                nodes,
                media_id,
                week_start,
                week_end,
                requirement.weekday,
                premiere,
            ) {
                used_requests[index] = true;
                used_media.insert(media_id);
                resolved.insert(
                    requirement.request.subject_id,
                    WeekAirtime {
                        air_at: node.airing_at,
                        episode: node.episode,
                        air_this_week: true,
                    },
                );
                continue;
            }
            let has_started = match entry {
                Some(entry) => catalog_premiered_by(entry, week_end),
                None => media_started_by(nodes, media_id, week_end),
            };
            if !has_started {
                continue;
            }

            let Some((weekday, minute)) = regular_week_slot(
                nodes.iter().filter(|node| node.media.id == media_id),
                requirement.weekday,
                week_start,
            ) else {
                continue;
            };
            let Some(air_at) = local_week_slot(week_start, weekday, minute) else {
                continue;
            };
            used_requests[index] = true;
            used_media.insert(media_id);
            resolved.insert(
                requirement.request.subject_id,
                WeekAirtime {
                    air_at,
                    episode: 0,
                    air_this_week: false,
                },
            );
        }
        resolved
    }

    /// 只做 Bangumi -> AniList 的条目映射，不拉放送时刻。分集缩略图等
    /// 其它 AniList 数据复用同一份映射缓存。
    pub fn media_id(&self, request: &AirtimeRequest) -> Option<i64> {
        if !self.enabled || request.title.trim().is_empty() {
            return None;
        }
        let now = now_secs();
        let season = local_season_key(now);
        let links = self.linker.snapshot();
        let mut source_failed = false;
        self.ensure_mapping(request, now, &season, &mut source_failed, &links)
            .map(|(mapping, _)| mapping.media_id)
    }

    fn resolve_one(
        &self,
        request: &AirtimeRequest,
        now: u64,
        season: &str,
        source_failed: &mut bool,
        links: &LinkMap,
    ) -> Option<AiringSchedule> {
        let (mapping, mapped_now) =
            self.ensure_mapping(request, now, season, source_failed, links)?;
        let schedule_key = schedule_key(mapping.media_id);
        let schedule_fail_key = failure_key("schedule", mapping.media_id);
        let schedule_failed = self.backing_off(&schedule_fail_key, now);
        let cached_schedule = self
            .cache
            .load::<AiringSchedule>(&schedule_key, Duration::ZERO);
        let need_schedule = mapped_now
            || cached_schedule
                .as_ref()
                .is_none_or(|cached| schedule_stale(&cached.data, request, now));
        if need_schedule && !schedule_failed {
            match self.source.airing_schedule(mapping.media_id) {
                Ok(nodes) => {
                    let schedule = AiringSchedule {
                        media_id: mapping.media_id,
                        nodes: nodes
                            .into_iter()
                            .filter(|node| node.episode > 0 && node.airing_at > 0)
                            .map(|node| (node.episode, node.airing_at))
                            .collect(),
                        episode_count: request.episodes,
                        fetched_at: now,
                    };
                    let _ = self.cache.store(&schedule_key, &schedule);
                    let _ = self.cache.remove(&schedule_fail_key);
                    return Some(schedule);
                }
                Err(error) => {
                    *source_failed = true;
                    self.record_failure(&schedule_fail_key, now, &error);
                }
            }
        }
        cached_schedule.map(|cached| cached.data)
    }

    /// 返回映射和本次是否重新做了映射（决定排期要不要重拉）。
    fn ensure_mapping(
        &self,
        request: &AirtimeRequest,
        now: u64,
        season: &str,
        source_failed: &mut bool,
        links: &LinkMap,
    ) -> Option<(Mapping, bool)> {
        let map_key = mapping_key(request.subject_id);
        let map_fail_key = failure_key("map", request.subject_id as i64);
        let mut mapping = self.cache.load::<Mapping>(&map_key, Duration::ZERO);
        let map_failed = self.backing_off(&map_fail_key, now);

        let mut mapped_now = false;
        let direct_id = links.get(request.subject_id);
        // 已经校验过的缓存（即使来自搜索、与 ExtLinker 的直接 ID 不同）在
        // 换季前继续复用；集数变化只需要重拉排期，不必重做标题映射。
        let needs_mapping = mapping
            .as_ref()
            .is_none_or(|cached| mapping_stale(&cached.data, season));
        if needs_mapping {
            // 直接映射可能指向同一系列的另一季（例如第一季），所以也要用
            // 标题、年份和集数校验；不匹配就退回标题搜索。
            let direct = direct_id.and_then(|media_id| match self.source.media(media_id) {
                Ok(Some(candidate))
                    if candidate.id > 0
                        && score_candidate(request, &candidate) >= SCORE_THRESHOLD =>
                {
                    Some(mapping_from_candidate(request, &candidate, season))
                }
                _ => None,
            });
            let next = match direct {
                Some(mapping) => mapping,
                None => {
                    if map_failed {
                        return None;
                    }
                    let mut candidates = Vec::new();
                    let mut last_error = None;
                    for term in search_terms(&request.title) {
                        match self.source.search(&term) {
                            Ok(found) => {
                                candidates.extend(found);
                                if pick_candidate(request, &candidates).is_some() {
                                    break;
                                }
                            }
                            Err(error) => {
                                last_error = Some(error);
                                break;
                            }
                        }
                    }
                    let Some(candidate) = pick_candidate(request, &candidates) else {
                        if let Some(error) = last_error {
                            *source_failed = true;
                            self.record_failure(&map_fail_key, now, &error);
                        } else {
                            self.record_failure(&map_fail_key, now, "AniList 没有足够可信的匹配");
                        }
                        return None;
                    };
                    mapping_from_candidate(request, candidate, season)
                }
            };
            if self.cache.store(&map_key, &next).is_err() {
                return None;
            }
            let _ = self.cache.remove(&map_fail_key);
            mapping = self.cache.load::<Mapping>(&map_key, Duration::ZERO);
            mapped_now = true;
        }

        mapping.map(|cached| (cached.data, mapped_now))
    }

    fn backing_off(&self, key: &str, now: u64) -> bool {
        self.cache
            .load::<FailureState>(key, Duration::ZERO)
            .is_some_and(|cached| cached.data.retry_at > now)
    }

    fn record_failure(&self, key: &str, now: u64, message: &str) {
        let attempts = self
            .cache
            .load::<FailureState>(key, Duration::ZERO)
            .map_or(0, |cached| cached.data.attempts)
            .saturating_add(1);
        let factor = 1u64 << attempts.min(4).saturating_sub(1);
        let delay = FAILURE_BACKOFF_START
            .saturating_mul(factor)
            .min(FAILURE_BACKOFF_MAX);
        let _ = self.cache.store(
            key,
            &FailureState {
                attempts,
                retry_at: now.saturating_add(delay),
                message: message.to_owned(),
            },
        );
    }
}

impl Default for AirtimeResolver {
    fn default() -> Self {
        Self::new()
    }
}

/// 读取已缓存的 AniList 标题（原文 / 罗马音 / 英文），不发起网络请求。
///
/// 只有之前为放送时刻建立过映射的条目才有结果；旧缓存没有标题列表时
/// 只返回主标题。
pub fn cached_titles(subject_id: i32) -> Vec<String> {
    cached_titles_in(&Cache::new(), subject_id)
}

fn cached_titles_in(cache: &Cache, subject_id: i32) -> Vec<String> {
    let Some(mapping) = cache.load::<Mapping>(&mapping_key(subject_id), Duration::ZERO) else {
        return Vec::new();
    };
    let mut titles = Vec::new();
    for title in std::iter::once(&mapping.data.title).chain(mapping.data.titles.iter()) {
        let title = title.trim();
        if !title.is_empty()
            && !titles
                .iter()
                .any(|existing: &String| existing.as_str() == title)
        {
            titles.push(title.to_owned());
        }
    }
    titles
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Mapping {
    media_id: i64,
    title: String,
    #[serde(default)]
    titles: Vec<String>,
    year: Option<i32>,
    episodes: i32,
    score: i32,
    checked_season: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FailureState {
    attempts: u32,
    retry_at: u64,
    #[serde(default)]
    message: String,
}

fn mapping_key(subject_id: i32) -> String {
    // v2：旧版本无条件信任 BangumiExtLinker 的直接 ID，可能把续作映射到
    // 第一季；换 key 让这些错误映射自动失效。
    format!("anilist-map-v2-{subject_id}")
}

fn failure_key(kind: &str, id: i64) -> String {
    // v2：旧的标题匹配失败退避来自 GraphQL 大小写解析 bug，换 key 让这些
    // 退避自动失效；真实网络失败仍会重新记录新的退避。
    format!("anilist-{kind}-fail-v2-{id}")
}

fn schedule_key(media_id: i64) -> String {
    // v3：v2 里可能存在由错误直接映射得到的另一季排期；映射校验修复后
    // 重新拉取，避免继续复用旧季的 airingSchedule。
    format!("anilist-schedule-v3-{media_id}")
}

fn week_schedule_key(week_start: i64) -> String {
    format!("anilist-week-schedule-v3-{week_start}")
}

fn mapping_stale(mapping: &Mapping, season: &str) -> bool {
    if mapping.media_id <= 0 || mapping.score < SCORE_THRESHOLD {
        return true;
    }
    if mapping.checked_season != season {
        return true;
    }
    false
}

fn mapping_from_candidate(
    request: &AirtimeRequest,
    candidate: &MediaCandidate,
    season: &str,
) -> Mapping {
    let titles = candidate
        .titles()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let title = titles
        .first()
        .cloned()
        .unwrap_or_else(|| request.title.clone());
    Mapping {
        media_id: candidate.id,
        title,
        titles,
        year: candidate.start_date.year,
        episodes: candidate.episodes.unwrap_or(request.episodes),
        score: score_candidate(request, candidate),
        checked_season: season.to_owned(),
    }
}

fn search_terms(title: &str) -> Vec<String> {
    let trimmed = title.trim();
    let mut terms = Vec::new();
    if !trimmed.is_empty() {
        terms.push(trimmed.to_owned());
    }
    if let Some(base) = season_base_title(trimmed) {
        if !base.is_empty() && base != trimmed {
            terms.push(base);
        }
    }
    terms
}

fn schedule_stale(schedule: &AiringSchedule, request: &AirtimeRequest, now: u64) -> bool {
    now.saturating_sub(schedule.fetched_at) >= SCHEDULE_TTL.as_secs()
        || (request.episodes > 0
            && schedule.episode_count > 0
            && request.episodes > schedule.episode_count)
}

/// 标题相似度、开播年份、集数三项相加；低于阈值不采用。
pub fn score_candidate(request: &AirtimeRequest, candidate: &MediaCandidate) -> i32 {
    let target = normalize_title(&request.title);
    if target.is_empty() {
        return 0;
    }
    let title_score = candidate
        .titles()
        .map(normalize_title)
        .map(|title| title_similarity(&target, &title))
        .max()
        .unwrap_or(0);
    let year_score = match (request.year, candidate.start_date.year) {
        (Some(left), Some(right)) if left == right => 20,
        (Some(_), Some(_)) => -25,
        _ => 0,
    };
    let episodes_score = match candidate.episodes {
        Some(episodes) if request.episodes > 0 && episodes == request.episodes => 20,
        Some(episodes) if request.episodes > 0 && (episodes - request.episodes).abs() <= 1 => 10,
        Some(_) if request.episodes > 0 => -20,
        _ => 0,
    };
    (title_score + year_score + episodes_score).max(0)
}

fn pick_candidate<'a>(
    request: &AirtimeRequest,
    candidates: &'a [MediaCandidate],
) -> Option<&'a MediaCandidate> {
    candidates
        .iter()
        .map(|candidate| (score_candidate(request, candidate), candidate))
        .filter(|(score, candidate)| *score >= SCORE_THRESHOLD && candidate.id > 0)
        .max_by(|(left_score, left), (right_score, right)| {
            left_score
                .cmp(right_score)
                .then_with(|| right.id.cmp(&left.id))
        })
        .map(|(_, candidate)| candidate)
}

fn title_similarity(target: &str, candidate: &str) -> i32 {
    if candidate.is_empty() {
        return 0;
    }
    if target == candidate {
        return 60;
    }
    let shorter = target.chars().count().min(candidate.chars().count());
    if shorter >= 4 && (target.contains(candidate) || candidate.contains(target)) {
        return 45;
    }
    let similarity = bigram_similarity(target, candidate);
    if similarity >= 0.82 {
        45
    } else if similarity >= 0.68 {
        30
    } else if similarity >= 0.55 {
        15
    } else {
        0
    }
}

fn bigram_similarity(left: &str, right: &str) -> f64 {
    let left = bigrams(left);
    let right = bigrams(right);
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let intersection = left.intersection(&right).count();
    (2.0 * intersection as f64) / (left.len() + right.len()) as f64
}

fn bigrams(value: &str) -> HashSet<(char, char)> {
    let chars = value.chars().collect::<Vec<_>>();
    chars.windows(2).map(|pair| (pair[0], pair[1])).collect()
}

fn normalize_title(value: &str) -> String {
    let normalized = value
        .chars()
        .map(|ch| match ch {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(ch as u32 - 0xFEE0).unwrap_or(ch),
            '\u{3000}' => ' ',
            _ => ch,
        })
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect::<String>();
    replace_season_marker(&normalized)
}

/// 把「第二季」「第2期」「Season 2」「2nd Season」统一成末尾数字，
/// 让 Bangumi 的续作标题和 AniList 的标题能精确对上。
fn replace_season_marker(value: &str) -> String {
    for suffix in ["季", "期"] {
        if let Some(stem) = value.strip_suffix(suffix) {
            if let Some((prefix, number)) = split_trailing_season_number(stem) {
                return format!("{prefix}{number}");
            }
        }
    }
    if let Some((stem, number)) = split_trailing_ascii_digits(value) {
        if let Some(prefix) = stem.strip_suffix("season") {
            return format!("{prefix}{number}");
        }
    }
    for suffix in ["stseason", "ndseason", "rdseason", "thseason"] {
        if let Some(stem) = value.strip_suffix(suffix) {
            if let Some((prefix, number)) = split_trailing_ascii_digits(stem) {
                return format!("{prefix}{number}");
            }
        }
    }
    value.to_owned()
}

fn split_trailing_ascii_digits(text: &str) -> Option<(&str, u32)> {
    let start = text
        .char_indices()
        .rev()
        .take_while(|(_, ch)| ch.is_ascii_digit())
        .map(|(index, _)| index)
        .last()?;
    let number = text[start..].parse::<u32>().ok()?;
    Some((&text[..start], number))
}

fn split_trailing_season_number(text: &str) -> Option<(&str, u32)> {
    let start = text
        .char_indices()
        .rev()
        .take_while(|(_, ch)| ch.is_ascii_digit() || *ch == '第' || is_chinese_numeral(*ch))
        .map(|(index, _)| index)
        .last()?;
    let number = parse_season_number(&text[start..])?;
    Some((&text[..start], number))
}

fn is_chinese_numeral(ch: char) -> bool {
    matches!(
        ch,
        '零' | '〇' | '一' | '二' | '两' | '三' | '四' | '五' | '六' | '七' | '八' | '九' | '十'
    )
}

fn parse_season_number(text: &str) -> Option<u32> {
    let text = text.trim();
    let text = text.strip_prefix('第').unwrap_or(text);
    if text.is_empty() {
        return None;
    }
    if let Ok(number) = text.parse::<u32>() {
        return Some(number);
    }
    parse_chinese_number(text)
}

fn parse_chinese_number(text: &str) -> Option<u32> {
    let mut total = 0u32;
    let mut current = 0u32;
    let mut saw = false;
    for ch in text.chars() {
        let digit = match ch {
            '零' | '〇' => 0,
            '一' => 1,
            '二' | '两' => 2,
            '三' => 3,
            '四' => 4,
            '五' => 5,
            '六' => 6,
            '七' => 7,
            '八' => 8,
            '九' => 9,
            '十' => {
                total = total.saturating_add(if current == 0 { 10 } else { current * 10 });
                current = 0;
                saw = true;
                continue;
            }
            _ => return None,
        };
        current = digit;
        saw = true;
    }
    saw.then_some(total.saturating_add(current))
}

fn season_base_title(title: &str) -> Option<String> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return None;
    }
    for suffix in ["季", "期"] {
        if let Some(stem) = trimmed.strip_suffix(suffix) {
            if let Some(position) = stem.rfind('第') {
                if parse_season_number(&stem[position + '第'.len_utf8()..]).is_some() {
                    let base = trim_title_base(&stem[..position]);
                    if !base.is_empty() && base != trimmed {
                        return Some(base.to_owned());
                    }
                }
            }
        }
    }

    let lower = trimmed.to_lowercase();
    for marker in ["season", "part"] {
        if let Some(position) = lower.rfind(marker) {
            let after = lower[position + marker.len()..].trim();
            let before = trim_title_base(&trimmed[..position]);
            if !after.is_empty()
                && after.chars().all(|ch| ch.is_ascii_digit())
                && !before.is_empty()
            {
                return Some(before.to_owned());
            }
            let base = strip_ascii_ordinal_suffix(before);
            if after.is_empty() && !base.is_empty() && base != trimmed {
                return Some(base.to_owned());
            }
        }
    }
    None
}

fn trim_title_base(value: &str) -> &str {
    value
        .trim_end_matches([' ', '　', '-', '·', ':', '：'])
        .trim()
}

fn strip_ascii_ordinal_suffix(value: &str) -> &str {
    let lower = value.to_lowercase();
    for suffix in ["st", "nd", "rd", "th"] {
        if lower.ends_with(suffix) {
            let stem = &value[..value.len() - suffix.len()];
            if stem.chars().last().is_some_and(|ch| ch.is_ascii_digit()) {
                return trim_title_base(stem);
            }
        }
    }
    value
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// 本机时区中 `timestamp` 所在周的周一 00:00 与下周一 00:00（epoch 秒）。
pub fn local_week_bounds(timestamp: i64) -> Option<(i64, i64)> {
    let seconds = timestamp as libc::time_t;
    let mut local = unsafe { std::mem::zeroed::<libc::tm>() };
    if unsafe { libc::localtime_r(&seconds, &mut local) }.is_null() {
        return None;
    }
    let days_since_monday = (local.tm_wday + 6) % 7;
    let mut start = unsafe { std::mem::zeroed::<libc::tm>() };
    if unsafe { libc::localtime_r(&seconds, &mut start) }.is_null() {
        return None;
    }
    start.tm_mday -= days_since_monday;
    start.tm_hour = 0;
    start.tm_min = 0;
    start.tm_sec = 0;
    start.tm_isdst = -1;
    let mut end = unsafe { std::mem::zeroed::<libc::tm>() };
    if unsafe { libc::localtime_r(&seconds, &mut end) }.is_null() {
        return None;
    }
    end.tm_mday += 7 - days_since_monday;
    end.tm_hour = 0;
    end.tm_min = 0;
    end.tm_sec = 0;
    end.tm_isdst = -1;
    let start = unsafe { libc::mktime(&mut start) };
    let end = unsafe { libc::mktime(&mut end) };
    if start == -1 || end == -1 || end <= start {
        return None;
    }
    Some((start as i64, end as i64))
}

/// 1 = 周一 ... 7 = 周日，与 Bangumi 日历的 weekday.id 对齐。
pub(crate) fn local_weekday(timestamp: i64) -> i32 {
    local_clock(timestamp).map_or(0, |(weekday, _)| weekday)
}

/// 本机时区中的星期与当天分钟数。
fn local_clock(timestamp: i64) -> Option<(i32, i32)> {
    let seconds = timestamp as libc::time_t;
    let mut local = unsafe { std::mem::zeroed::<libc::tm>() };
    if unsafe { libc::localtime_r(&seconds, &mut local) }.is_null() {
        return None;
    }
    let weekday = if local.tm_wday == 0 { 7 } else { local.tm_wday };
    Some((weekday, local.tm_hour * 60 + local.tm_min))
}

fn choose_week_node<'a>(
    nodes: &'a [WeeklyAiringNode],
    media_id: i64,
    week_start: i64,
    week_end: i64,
    preferred_weekday: i32,
    not_before: Option<i64>,
) -> Option<&'a WeeklyAiringNode> {
    let mut chosen = None;
    for node in nodes.iter().filter(|node| {
        node.media.id == media_id
            && node.airing_at >= week_start
            && node.airing_at < week_end
            && not_before.is_none_or(|begin| node.airing_at >= begin)
    }) {
        chosen = match chosen {
            None => Some(node),
            Some(current) => {
                let weekday_matches = local_weekday(node.airing_at) == preferred_weekday;
                let current_matches = local_weekday(current.airing_at) == preferred_weekday;
                let better = if weekday_matches != current_matches {
                    weekday_matches
                } else {
                    (node.airing_at, node.episode) < (current.airing_at, current.episode)
                };
                if better {
                    Some(node)
                } else {
                    Some(current)
                }
            }
        };
    }
    chosen
}

fn catalog_premiered_by(entry: &BangumiSchedule, week_end: i64) -> bool {
    entry
        .begin
        .or_else(|| (entry.start > 0).then_some(entry.start))
        .is_none_or(|begin| begin < week_end)
}

fn media_started_by(nodes: &[WeeklyAiringNode], media_id: i64, week_end: i64) -> bool {
    nodes
        .iter()
        .any(|node| node.media.id == media_id && node.airing_at < week_end)
}

/// 把同一 media 前后几周里最常见的本机星期 / 时刻投回 `week_start` 所在周。
/// 集数和档期偶有特例，先按出现次数取主档，再用 Bangumi 星期与离本周的
/// 距离打破平票。
fn regular_week_slot<'a>(
    nodes: impl Iterator<Item = &'a WeeklyAiringNode>,
    preferred_weekday: i32,
    week_start: i64,
) -> Option<(i32, i32)> {
    let anchor = week_start.saturating_add(3 * 24 * 60 * 60);
    let mut stats: HashMap<(i32, i32), (usize, i64)> = HashMap::new();
    for node in nodes {
        let Some(clock) = local_clock(node.airing_at) else {
            continue;
        };
        let distance = node.airing_at.saturating_sub(anchor).saturating_abs();
        let entry = stats.entry(clock).or_insert((0, i64::MAX));
        entry.0 += 1;
        entry.1 = entry.1.min(distance);
    }
    stats
        .into_iter()
        .max_by(
            |((left_weekday, _), (left_count, left_distance)),
             ((right_weekday, _), (right_count, right_distance))| {
                left_count
                    .cmp(right_count)
                    .then_with(|| {
                        (*left_weekday == preferred_weekday)
                            .cmp(&(*right_weekday == preferred_weekday))
                    })
                    .then_with(|| right_distance.cmp(left_distance))
            },
        )
        .map(|(clock, _)| clock)
}

fn catalog_week_airtime(
    entry: &BangumiSchedule,
    week_start: i64,
    week_end: i64,
    preferred_weekday: i32,
) -> Option<WeekAirtime> {
    let mut occurrences = Vec::new();
    if entry.period_secs <= 0 {
        if entry.start >= week_start && entry.start < week_end {
            occurrences.push(entry.start);
        }
    } else {
        let mut current = if entry.start >= week_start {
            entry.start
        } else {
            let gap = week_start.saturating_sub(entry.start);
            let steps = gap.saturating_add(entry.period_secs - 1) / entry.period_secs;
            entry
                .start
                .saturating_add(steps.saturating_mul(entry.period_secs))
        };
        while current < week_end && occurrences.len() < 8 {
            if current >= week_start {
                occurrences.push(current);
            }
            let Some(next) = current.checked_add(entry.period_secs) else {
                break;
            };
            if next <= current {
                break;
            }
            current = next;
        }
    }

    let end = entry.end.filter(|end| *end >= entry.start);
    occurrences.retain(|timestamp| {
        entry.begin.is_none_or(|begin| *timestamp >= begin)
            && end.is_none_or(|end| *timestamp <= end)
    });
    let air_at = occurrences
        .iter()
        .copied()
        .find(|timestamp| local_weekday(*timestamp) == preferred_weekday)
        .or_else(|| occurrences.first().copied())?;
    Some(WeekAirtime {
        air_at,
        episode: 0,
        air_this_week: false,
    })
}

/// 将本机星期与分钟数构造为 `week_start` 所在周的 epoch 秒。
fn local_week_slot(week_start: i64, weekday: i32, minute: i32) -> Option<i64> {
    if !(1..=7).contains(&weekday) || !(0..24 * 60).contains(&minute) {
        return None;
    }
    let seconds = week_start as libc::time_t;
    let mut local = unsafe { std::mem::zeroed::<libc::tm>() };
    if unsafe { libc::localtime_r(&seconds, &mut local) }.is_null() {
        return None;
    }
    local.tm_mday += weekday - 1;
    local.tm_hour = minute / 60;
    local.tm_min = minute % 60;
    local.tm_sec = 0;
    local.tm_isdst = -1;
    let timestamp = unsafe { libc::mktime(&mut local) };
    if timestamp == -1 {
        return None;
    }
    let timestamp = timestamp as i64;
    let (week_start, week_end) = local_week_bounds(week_start)?;
    (timestamp >= week_start && timestamp < week_end).then_some(timestamp)
}

fn local_season_key(now: u64) -> String {
    let seconds = now as libc::time_t;
    let mut local: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&seconds, &mut local) }.is_null() {
        return format!("{}-Q1", 1970 + now / (365 * 24 * 60 * 60));
    }
    let month = local.tm_mon + 1;
    format!("{}-Q{}", local.tm_year + 1900, (month - 1) / 3 + 1)
}

#[cfg(test)]
impl AniListClient {
    fn for_test(endpoint: String) -> Self {
        Self::with_endpoint(endpoint)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    use httpmock::prelude::*;

    use super::*;
    use crate::bangumi::ext_linker::{BangumiExtLinker, LinkEntry, LinkSource};
    use crate::bangumi::schedule_catalog::ScheduleSource;

    fn candidate(id: i64, title: &str, year: i32, episodes: i32) -> MediaCandidate {
        MediaCandidate {
            id,
            title: MediaTitle {
                native: Some(title.to_owned()),
                ..MediaTitle::default()
            },
            start_date: FuzzyDate {
                year: Some(year),
                ..FuzzyDate::default()
            },
            episodes: Some(episodes),
            ..MediaCandidate::default()
        }
    }

    fn request(title: &str, year: i32, episodes: i32) -> AirtimeRequest {
        AirtimeRequest {
            subject_id: 1,
            title: title.to_owned(),
            year: Some(year),
            episodes,
        }
    }

    #[test]
    fn title_normalization_ignores_width_case_and_punctuation() {
        assert_eq!(
            normalize_title("ＦＸ戦士 久留美！"),
            normalize_title("fx戦士久留美")
        );
        assert_eq!(
            normalize_title("Ｓｏｕｎｄ！Ｅｕｐｈｏｎｉｕｍ"),
            "soundeuphonium"
        );
    }

    #[test]
    fn title_normalization_unifies_season_markers() {
        assert_eq!(normalize_title("光阴之外 第二季"), "光阴之外2");
        assert_eq!(normalize_title("光阴之外 第2季"), "光阴之外2");
        assert_eq!(normalize_title("光阴之外2"), "光阴之外2");
        assert_eq!(normalize_title("Foo Season 2"), "foo2");
        assert_eq!(normalize_title("Foo 2nd Season"), "foo2");
        assert_eq!(
            season_base_title("光阴之外 第二季").as_deref(),
            Some("光阴之外")
        );
        assert_eq!(season_base_title("Foo Season 2").as_deref(), Some("Foo"));
    }

    #[test]
    fn scoring_uses_title_year_and_episode_count() {
        let wanted = request("胆大党 第三季", 2025, 12);
        let good = candidate(1, "胆大党 第三季", 2025, 12);
        let wrong_year = candidate(2, "胆大党 第三季", 2024, 12);
        assert!(score_candidate(&wanted, &good) >= SCORE_THRESHOLD);
        assert!(score_candidate(&wanted, &wrong_year) < SCORE_THRESHOLD);
    }

    #[test]
    fn pick_candidate_rejects_unrelated_titles() {
        let wanted = request("胆大党 第三季", 2025, 12);
        let candidates = vec![candidate(1, "完全不同的动画", 2025, 12)];
        assert!(pick_candidate(&wanted, &candidates).is_none());
    }

    struct MockSource {
        search_hits: AtomicUsize,
        media_hits: AtomicUsize,
        schedule_hits: AtomicUsize,
        fail_search: Mutex<bool>,
        nodes: Mutex<Vec<AiringNode>>,
    }

    impl MockSource {
        fn new() -> Self {
            Self {
                search_hits: AtomicUsize::new(0),
                media_hits: AtomicUsize::new(0),
                schedule_hits: AtomicUsize::new(0),
                fail_search: Mutex::new(false),
                nodes: Mutex::new(vec![AiringNode {
                    episode: 2,
                    airing_at: 1_800_000_000,
                }]),
            }
        }
    }

    impl AirtimeSource for MockSource {
        fn search(&self, _title: &str) -> Result<Vec<MediaCandidate>, String> {
            self.search_hits.fetch_add(1, Ordering::SeqCst);
            if *self.fail_search.lock().expect("fail flag") {
                return Err("network down".to_owned());
            }
            Ok(vec![candidate(42, "测试番", 2025, 12)])
        }

        fn media(&self, media_id: i64) -> Result<Option<MediaCandidate>, String> {
            self.media_hits.fetch_add(1, Ordering::SeqCst);
            assert_eq!(media_id, 42);
            Ok(Some(candidate(42, "测试番", 2025, 12)))
        }

        fn airing_schedule(&self, media_id: i64) -> Result<Vec<AiringNode>, String> {
            self.schedule_hits.fetch_add(1, Ordering::SeqCst);
            assert_eq!(media_id, 42);
            Ok(self.nodes.lock().expect("nodes").clone())
        }
    }

    struct StaticLinkSource {
        hits: AtomicUsize,
        entries: Vec<LinkEntry>,
    }

    impl LinkSource for StaticLinkSource {
        fn fetch(&self) -> Result<Vec<LinkEntry>, String> {
            self.hits.fetch_add(1, Ordering::SeqCst);
            Ok(self.entries.clone())
        }
    }

    fn resolver(source: Arc<MockSource>) -> (AirtimeResolver, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = Cache::at(dir.path());
        (AirtimeResolver::with_source(cache, source), dir)
    }

    struct WeekSource {
        hits: AtomicUsize,
        nodes: Vec<WeeklyAiringNode>,
    }

    struct StaticScheduleSource {
        entries: BangumiScheduleMap,
    }

    impl ScheduleSource for StaticScheduleSource {
        fn fetch(&self) -> Result<BangumiScheduleMap, String> {
            Ok(self.entries.clone())
        }
    }

    impl AirtimeSource for WeekSource {
        fn search(&self, _title: &str) -> Result<Vec<MediaCandidate>, String> {
            Err("unused".to_owned())
        }

        fn media(&self, _media_id: i64) -> Result<Option<MediaCandidate>, String> {
            Err("unused".to_owned())
        }

        fn airing_schedule(&self, _media_id: i64) -> Result<Vec<AiringNode>, String> {
            Err("unused".to_owned())
        }

        fn airing_schedules(&self, _from: i64, _to: i64) -> Result<Vec<WeeklyAiringNode>, String> {
            self.hits.fetch_add(1, Ordering::SeqCst);
            Ok(self.nodes.clone())
        }
    }

    #[test]
    fn local_week_bounds_start_on_monday_and_end_on_sunday() {
        let (start, end) = local_week_bounds(now_secs() as i64).expect("week bounds");
        assert_eq!(local_weekday(start), 1);
        assert_eq!(local_weekday(end - 1), 7);
        assert!(end - start >= 6 * 24 * 60 * 60);
        assert!(end - start <= 8 * 24 * 60 * 60);
    }

    #[test]
    fn week_schedule_matches_title_and_reuses_cache() {
        let (start, end) = local_week_bounds(now_secs() as i64).expect("week bounds");
        let airing_at = start + 12 * 60 * 60;
        let source = Arc::new(WeekSource {
            hits: AtomicUsize::new(0),
            nodes: vec![WeeklyAiringNode {
                episode: 7,
                airing_at,
                media_id: 42,
                media: candidate(42, "测试番", 2025, 12),
            }],
        });
        let dir = tempfile::tempdir().expect("tempdir");
        let resolver = AirtimeResolver::with_source(
            Cache::at(dir.path()),
            Arc::clone(&source) as Arc<dyn AirtimeSource>,
        );
        let requests = vec![WeekAirtimeRequest {
            request: request("测试番", 2025, 12),
            weekday: 1,
        }];

        let first = resolver.resolve_week(start, end, &requests);
        let second = resolver.resolve_week(start, end, &requests);
        assert_eq!(
            first.get(&1),
            Some(&WeekAirtime {
                air_at: airing_at,
                episode: 7,
                air_this_week: true,
            })
        );
        assert_eq!(first, second);
        assert_eq!(source.hits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn week_schedule_projects_fixed_slot_from_adjacent_weeks() {
        let (start, end) = local_week_bounds(now_secs() as i64).expect("week bounds");
        let slot_minute = 23 * 60 + 30;
        let previous_week = local_week_bounds(start - 1).expect("previous week").0;
        let previous_airing = local_week_slot(previous_week, 3, slot_minute).expect("slot");
        let expected = local_week_slot(start, 3, slot_minute).expect("projected slot");
        let source = Arc::new(WeekSource {
            hits: AtomicUsize::new(0),
            nodes: vec![WeeklyAiringNode {
                episode: 9,
                airing_at: previous_airing,
                media_id: 42,
                media: candidate(42, "测试番", 2025, 12),
            }],
        });
        let dir = tempfile::tempdir().expect("tempdir");
        let resolver = AirtimeResolver::with_source(
            Cache::at(dir.path()),
            Arc::clone(&source) as Arc<dyn AirtimeSource>,
        );
        let requests = vec![WeekAirtimeRequest {
            request: request("测试番", 2025, 12),
            weekday: 3,
        }];

        let resolved = resolver.resolve_week(start, end, &requests);
        assert_eq!(
            resolved.get(&1),
            Some(&WeekAirtime {
                air_at: expected,
                episode: 0,
                air_this_week: false,
            })
        );
    }

    #[test]
    fn week_schedule_ignores_nodes_before_catalog_premiere() {
        let (start, end) = local_week_bounds(now_secs() as i64).expect("week bounds");
        let early_airing = start + 12 * 60 * 60;
        let premiere = end + 24 * 60 * 60;
        let source = Arc::new(WeekSource {
            hits: AtomicUsize::new(0),
            nodes: vec![WeeklyAiringNode {
                episode: 1,
                airing_at: early_airing,
                media_id: 42,
                media: candidate(42, "测试番", 2025, 12),
            }],
        });
        let catalog_source = Arc::new(StaticScheduleSource {
            entries: HashMap::from([(
                1,
                BangumiSchedule {
                    begin: Some(premiere),
                    end: None,
                    start: premiere,
                    period_secs: 7 * 24 * 60 * 60,
                    anilist_id: Some(42),
                    ..BangumiSchedule::default()
                },
            )]),
        });
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = Cache::at(dir.path());
        let resolver = AirtimeResolver::with_source(
            cache.clone(),
            Arc::clone(&source) as Arc<dyn AirtimeSource>,
        )
        .with_schedule_catalog(ScheduleCatalog::with_source(cache, catalog_source));
        let requests = vec![WeekAirtimeRequest {
            request: request("测试番", 2025, 12),
            weekday: 1,
        }];

        let resolved = resolver.resolve_week(start, end, &requests);
        assert!(resolved.is_empty());
    }

    #[test]
    fn week_schedule_does_not_project_next_week_premiere() {
        let (start, end) = local_week_bounds(now_secs() as i64).expect("week bounds");
        let premiere = end + 2 * 24 * 60 * 60;
        let source = Arc::new(WeekSource {
            hits: AtomicUsize::new(0),
            nodes: vec![WeeklyAiringNode {
                episode: 1,
                airing_at: premiere,
                media_id: 42,
                media: candidate(42, "测试番", 2025, 12),
            }],
        });
        let dir = tempfile::tempdir().expect("tempdir");
        let resolver = AirtimeResolver::with_source(
            Cache::at(dir.path()),
            Arc::clone(&source) as Arc<dyn AirtimeSource>,
        );
        let requests = vec![WeekAirtimeRequest {
            request: request("测试番", 2025, 12),
            weekday: 2,
        }];

        let resolved = resolver.resolve_week(start, end, &requests);
        assert!(resolved.is_empty());
    }

    #[test]
    fn bangumi_data_fills_fixed_slot_without_anilist_match() {
        let (start, end) = local_week_bounds(now_secs() as i64).expect("week bounds");
        let airing_at = local_week_slot(start, 3, 23 * 60 + 30).expect("fixed slot");
        let source = Arc::new(WeekSource {
            hits: AtomicUsize::new(0),
            nodes: Vec::new(),
        });
        let catalog_source = Arc::new(StaticScheduleSource {
            entries: HashMap::from([(
                1,
                BangumiSchedule {
                    begin: Some(airing_at),
                    end: None,
                    start: airing_at,
                    period_secs: 7 * 24 * 60 * 60,
                    ..BangumiSchedule::default()
                },
            )]),
        });
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = Cache::at(dir.path());
        let resolver = AirtimeResolver::with_source(
            cache.clone(),
            Arc::clone(&source) as Arc<dyn AirtimeSource>,
        )
        .with_schedule_catalog(ScheduleCatalog::with_source(cache, catalog_source));
        let requests = vec![WeekAirtimeRequest {
            request: request("测试番", 2025, 12),
            weekday: 3,
        }];

        let resolved = resolver.resolve_week(start, end, &requests);
        assert_eq!(
            resolved.get(&1),
            Some(&WeekAirtime {
                air_at: airing_at,
                episode: 0,
                air_this_week: false,
            })
        );
        assert_eq!(source.hits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn bangumi_data_anilist_id_confirms_current_episode() {
        let (start, end) = local_week_bounds(now_secs() as i64).expect("week bounds");
        let slot = local_week_slot(start, 5, 22 * 60).expect("fixed slot");
        let source = Arc::new(WeekSource {
            hits: AtomicUsize::new(0),
            nodes: vec![WeeklyAiringNode {
                episode: 8,
                airing_at: slot,
                media_id: 99,
                media: candidate(99, "别名", 2025, 12),
            }],
        });
        let catalog_source = Arc::new(StaticScheduleSource {
            entries: HashMap::from([(
                1,
                BangumiSchedule {
                    begin: Some(slot),
                    end: None,
                    start: slot,
                    period_secs: 7 * 24 * 60 * 60,
                    anilist_id: Some(99),
                    ..BangumiSchedule::default()
                },
            )]),
        });
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = Cache::at(dir.path());
        let resolver = AirtimeResolver::with_source(
            cache.clone(),
            Arc::clone(&source) as Arc<dyn AirtimeSource>,
        )
        .with_schedule_catalog(ScheduleCatalog::with_source(cache, catalog_source));
        let requests = vec![WeekAirtimeRequest {
            request: request("测试番", 2025, 12),
            weekday: 5,
        }];

        let resolved = resolver.resolve_week(start, end, &requests);
        assert_eq!(
            resolved.get(&1),
            Some(&WeekAirtime {
                air_at: slot,
                episode: 8,
                air_this_week: true,
            })
        );
    }

    #[test]
    fn mapping_and_schedule_are_reused_across_home_refreshes() {
        let source = Arc::new(MockSource::new());
        let (resolver, _dir) = resolver(Arc::clone(&source));
        let wanted = request("测试番", 2025, 12);

        let first = resolver.resolve_many(std::slice::from_ref(&wanted));
        let second = resolver.resolve_many(&[wanted]);
        assert_eq!(source.search_hits.load(Ordering::SeqCst), 1);
        assert_eq!(source.schedule_hits.load(Ordering::SeqCst), 1);
        assert_eq!(first[&1].airing_at(2.0), Some(1_800_000_000));
        assert_eq!(second[&1].airing_at(2.0), Some(1_800_000_000));
    }

    #[test]
    fn direct_bgm_mapping_skips_title_search() {
        let source = Arc::new(MockSource::new());
        let dir = tempfile::tempdir().expect("tempdir");
        let links = Arc::new(StaticLinkSource {
            hits: AtomicUsize::new(0),
            entries: vec![LinkEntry {
                bgm_id: Some(1),
                anilist_id: Some(42),
            }],
        });
        let linker = BangumiExtLinker::with_source(Cache::at(dir.path()), links.clone());
        let resolver = AirtimeResolver::with_linker(
            Cache::at(dir.path()),
            Arc::clone(&source) as Arc<dyn AirtimeSource>,
            linker,
        );
        let wanted = request("测试番", 2025, 12);

        let first = resolver.resolve_many(std::slice::from_ref(&wanted));
        let second = resolver.resolve_many(&[wanted]);
        assert_eq!(source.search_hits.load(Ordering::SeqCst), 0);
        assert_eq!(source.media_hits.load(Ordering::SeqCst), 1);
        assert_eq!(source.schedule_hits.load(Ordering::SeqCst), 1);
        assert_eq!(links.hits.load(Ordering::SeqCst), 1);
        assert_eq!(first[&1].media_id, 42);
        assert_eq!(second[&1].media_id, 42);
    }

    struct WrongSeasonSource {
        media_hits: AtomicUsize,
        search_hits: AtomicUsize,
        schedule_media: Mutex<Vec<i64>>,
    }

    impl AirtimeSource for WrongSeasonSource {
        fn search(&self, _title: &str) -> Result<Vec<MediaCandidate>, String> {
            self.search_hits.fetch_add(1, Ordering::SeqCst);
            Ok(vec![
                candidate(205905, "光阴之外", 2025, 26),
                candidate(213356, "光阴之外2", 2026, 52),
            ])
        }

        fn media(&self, media_id: i64) -> Result<Option<MediaCandidate>, String> {
            self.media_hits.fetch_add(1, Ordering::SeqCst);
            assert_eq!(media_id, 205905);
            Ok(Some(candidate(205905, "光阴之外", 2025, 26)))
        }

        fn airing_schedule(&self, media_id: i64) -> Result<Vec<AiringNode>, String> {
            self.schedule_media
                .lock()
                .expect("schedule media")
                .push(media_id);
            Ok(vec![AiringNode {
                episode: 23,
                airing_at: 1_800_000_000,
            }])
        }
    }

    #[test]
    fn wrong_direct_season_falls_back_to_title_search() {
        let source = Arc::new(WrongSeasonSource {
            media_hits: AtomicUsize::new(0),
            search_hits: AtomicUsize::new(0),
            schedule_media: Mutex::new(Vec::new()),
        });
        let dir = tempfile::tempdir().expect("tempdir");
        let links = Arc::new(StaticLinkSource {
            hits: AtomicUsize::new(0),
            entries: vec![LinkEntry {
                bgm_id: Some(1),
                anilist_id: Some(205905),
            }],
        });
        let linker = BangumiExtLinker::with_source(Cache::at(dir.path()), links);
        let resolver = AirtimeResolver::with_linker(
            Cache::at(dir.path()),
            Arc::clone(&source) as Arc<dyn AirtimeSource>,
            linker,
        );
        let wanted = request("光阴之外 第二季", 2026, 52);

        let first = resolver.resolve_many(std::slice::from_ref(&wanted));
        assert_eq!(first[&1].media_id, 213356);
        assert_eq!(first[&1].airing_at(23.0), Some(1_800_000_000));
        assert_eq!(source.media_hits.load(Ordering::SeqCst), 1);
        assert_eq!(source.search_hits.load(Ordering::SeqCst), 1);
        assert_eq!(
            *source.schedule_media.lock().expect("schedule media"),
            vec![213356]
        );

        let second = resolver.resolve_many(&[wanted]);
        assert_eq!(second[&1].media_id, 213356);
        assert_eq!(source.media_hits.load(Ordering::SeqCst), 1);
        assert_eq!(source.search_hits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn new_episode_refreshes_schedule_without_searching_again() {
        let source = Arc::new(MockSource::new());
        let (resolver, _dir) = resolver(Arc::clone(&source));
        let mut wanted = request("测试番", 2025, 12);
        resolver.resolve_many(std::slice::from_ref(&wanted));

        wanted.episodes = 13;
        *source.nodes.lock().expect("nodes") = vec![
            AiringNode {
                episode: 2,
                airing_at: 1_800_000_000,
            },
            AiringNode {
                episode: 3,
                airing_at: 1_800_600_000,
            },
        ];
        let resolved = resolver.resolve_many(&[wanted]);
        assert_eq!(source.search_hits.load(Ordering::SeqCst), 1);
        assert_eq!(source.schedule_hits.load(Ordering::SeqCst), 2);
        assert_eq!(resolved[&1].airing_at(3.0), Some(1_800_600_000));
    }

    #[test]
    fn schedule_refreshes_after_ttl_even_when_episode_count_is_unchanged() {
        let wanted = request("测试番", 2025, 12);
        let schedule = AiringSchedule {
            media_id: 42,
            episode_count: 12,
            fetched_at: 1_800_000_000,
            ..AiringSchedule::default()
        };
        assert!(!schedule_stale(
            &schedule,
            &wanted,
            schedule.fetched_at + SCHEDULE_TTL.as_secs() - 1
        ));
        assert!(schedule_stale(
            &schedule,
            &wanted,
            schedule.fetched_at + SCHEDULE_TTL.as_secs()
        ));
    }

    #[test]
    fn expired_schedule_is_refetched_without_searching_again() {
        let source = Arc::new(MockSource::new());
        let (resolver, _dir) = resolver(Arc::clone(&source));
        let wanted = request("测试番", 2025, 12);
        resolver.resolve_many(std::slice::from_ref(&wanted));

        let key = schedule_key(42);
        let mut cached = resolver
            .cache
            .load::<AiringSchedule>(&key, Duration::ZERO)
            .expect("cached schedule")
            .data;
        cached.fetched_at = now_secs().saturating_sub(SCHEDULE_TTL.as_secs());
        resolver.cache.store(&key, &cached).expect("store expires");
        *source.nodes.lock().expect("nodes") = vec![AiringNode {
            episode: 2,
            airing_at: 1_800_600_000,
        }];

        let resolved = resolver.resolve_many(&[wanted]);
        assert_eq!(source.search_hits.load(Ordering::SeqCst), 1);
        assert_eq!(source.schedule_hits.load(Ordering::SeqCst), 2);
        assert_eq!(resolved[&1].airing_at(2.0), Some(1_800_600_000));
    }

    #[test]
    fn failed_search_backs_off_before_retrying() {
        let source = Arc::new(MockSource::new());
        *source.fail_search.lock().expect("fail flag") = true;
        let (resolver, _dir) = resolver(Arc::clone(&source));
        let wanted = request("测试番", 2025, 12);

        assert!(resolver
            .resolve_many(std::slice::from_ref(&wanted))
            .is_empty());
        assert!(resolver.resolve_many(&[wanted]).is_empty());
        assert_eq!(source.search_hits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn anilist_client_parses_capitalized_graphql_payloads() {
        let server = MockServer::start();
        let search = server.mock(|when, then| {
            when.method(POST).path("/").body_includes("Page(");
            then.status(200).json_body(serde_json::json!({
                "data": {
                    "Page": {
                        "media": [{
                            "id": 42,
                            "title": {"romaji": "Test", "native": "テスト", "english": null},
                            "startDate": {"year": 2025},
                            "episodes": 12
                        }]
                    }
                }
            }));
        });
        let info_mock = server.mock(|when, then| {
            when.method(POST).path("/").body_includes("Media(id: $id)");
            then.status(200).json_body(serde_json::json!({
                "data": {
                    "Media": {
                        "id": 42,
                        "title": {"romaji": "Test", "native": "テスト", "english": null},
                        "startDate": {"year": 2025},
                        "episodes": 12
                    }
                }
            }));
        });
        let schedule_page_1 = server.mock(|when, then| {
            when.method(POST)
                .path("/")
                .body_includes("airingSchedule")
                .body_includes("\"page\":1");
            then.status(200).json_body(serde_json::json!({
                "data": {
                    "Media": {
                        "id": 42,
                        "airingSchedule": {
                            "pageInfo": {"hasNextPage": true},
                            "nodes": [{"episode": 2, "airingAt": 1800000000}]
                        }
                    }
                }
            }));
        });
        let schedule_page_2 = server.mock(|when, then| {
            when.method(POST)
                .path("/")
                .body_includes("airingSchedule")
                .body_includes("\"page\":2");
            then.status(200).json_body(serde_json::json!({
                "data": {
                    "Media": {
                        "id": 42,
                        "airingSchedule": {
                            "pageInfo": {"hasNextPage": false},
                            "nodes": [{"episode": 3, "airingAt": 1800006000}]
                        }
                    }
                }
            }));
        });
        let client = AniListClient::for_test(server.base_url());
        let media = client.search("テスト").expect("search");
        assert_eq!(media[0].id, 42);
        let media_info = client.media(42).expect("media").expect("some");
        assert_eq!(media_info.title.native.as_deref(), Some("テスト"));
        let nodes = client.airing_schedule(42).expect("schedule");
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].episode, 2);
        assert_eq!(nodes[0].airing_at, 1_800_000_000);
        assert_eq!(nodes[1].episode, 3);
        search.assert();
        info_mock.assert();
        schedule_page_1.assert();
        schedule_page_2.assert();
    }

    #[test]
    fn cached_titles_reuse_mapping_without_network() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = Cache::at(dir.path());
        cache
            .store(
                &mapping_key(42),
                &Mapping {
                    media_id: 7,
                    title: "葬送のフリーレン".to_owned(),
                    titles: vec![
                        "葬送のフリーレン".to_owned(),
                        "Sousou no Frieren".to_owned(),
                        "Sousou no Frieren".to_owned(),
                        "Frieren: Beyond Journey's End".to_owned(),
                    ],
                    year: Some(2023),
                    episodes: 28,
                    score: 100,
                    checked_season: "2023-10".to_owned(),
                },
            )
            .expect("store");

        assert_eq!(
            cached_titles_in(&cache, 42),
            vec![
                "葬送のフリーレン",
                "Sousou no Frieren",
                "Frieren: Beyond Journey's End",
            ]
        );
        assert!(cached_titles_in(&cache, 43).is_empty());
    }
}
