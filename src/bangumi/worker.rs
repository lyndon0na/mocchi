use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::bangumi::airtime::{
    local_week_bounds, local_weekday, AirtimeRequest, AirtimeResolver, MediaCandidate, WeekAirtime,
    WeekAirtimeRequest, WeeklyAiringNode,
};
use crate::bangumi::api::{ApiError, BangumiClient, BrowseQuery};
use crate::bangumi::auth::{AuthError, SessionManager, SessionView};
use crate::bangumi::cache::Cache;
use crate::bangumi::ext_linker::LinkMap;
use crate::bangumi::model::{
    air_ends_on_or_after, air_status_at, local_date_from_unix, today_local_date, CalendarDay,
    CalendarSubject, CollectionCard, CommentItem, Episode, EpisodeItem, Images, Page, Rating,
    ScheduleDay, SubjectCard, SubjectCharacter, SubjectDetail, SubjectRecItem, SubjectRelationItem,
    SubjectSummary, SubjectView, UserCollection, Weekday,
};
use crate::bangumi::on_deck::{
    build_backlog, build_on_deck_at, main_episodes, BacklogItem, OnDeckItem,
};
use crate::bangumi::schedule_catalog::{BangumiSchedule, BangumiScheduleMap};
use crate::bangumi::snapshot::{
    subject_characters_key, subject_recs_key, subject_relations_key, CollectionSnapshot,
    ExploreFeed, ExploreSection, PendingEpisodeWatch, SnapshotStore, EXPLORE_MAX_STALE_SECS,
};
use crate::bangumi::thumbnails::ThumbnailResolver;

const SEARCH_LIMIT: i32 = 24;
const BROWSE_LIMIT: i32 = 24;
const EXPLORE_RECENT_LIMIT: i32 = 40;
const EXPLORE_SECTION_LIMIT: usize = 24;
const EXPLORE_FINISHED_FETCH_LIMIT: i32 = 30;
// 最近约四个月（夏 + 秋两季），既包含当季新番也留住刚完结的话题作。
const EXPLORE_RECENT_DAYS: i64 = 120;
const COLLECTION_LIMIT: i32 = 24;
const EPISODE_LIMIT: i32 = 100;
// 详情元数据变化很慢，放宽到一周；过期时仍先出旧内容再刷新。
const SUBJECT_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const ON_DECK_COLLECTION_LIMIT: i32 = 50;
const EPISODE_TTL: Duration = Duration::from_secs(24 * 60 * 60);
/// 吐槽更新不快，半小时内复用；进详情或切集时不重复拉整页。
const COMMENT_TTL: Duration = Duration::from_secs(30 * 60);
/// 角色 / 关联 / 推荐变化很慢，但角色与关联可能随 wiki 编辑更新，保留一天。
const SUBJECT_EXTRAS_TTL: Duration = Duration::from_secs(24 * 60 * 60);
const ON_DECK_EPISODE_TTL: Duration = Duration::from_secs(60 * 60);
const CALENDAR_CACHE_PREFIX: &str = "calendar-v4";
const CALENDAR_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const API_RETRY_ATTEMPTS: u32 = 3;
const API_RETRY_BASE_DELAY: Duration = Duration::from_millis(800);

/// 网络类错误在后台线程内短暂退避重试，避免一次抖动就落到错误提示。
fn retry_api<T>(mut call: impl FnMut() -> Result<T, ApiError>) -> Result<T, ApiError> {
    let mut attempt = 1;
    loop {
        match call() {
            // 429 交给客户端闸门统一冷却，这里立刻重试只会把限流撞得更久。
            Err(error) if error.status == 429 => return Err(error),
            Err(error) if error.is_transient() && attempt < API_RETRY_ATTEMPTS => {
                let delay = API_RETRY_BASE_DELAY * (1 << (attempt - 1));
                thread::sleep(delay + jitter(delay));
                attempt += 1;
            }
            result => return result,
        }
    }
}

/// 抖动最多半个退避周期，避免多个客户端在同一时刻再次对齐。
fn jitter(base: Duration) -> Duration {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    Duration::from_millis(u64::from(nanos) % (base.as_millis().max(1) as u64 / 2 + 1))
}

fn season_for_date(date: &str) -> Option<(i32, i32)> {
    let year = date.get(0..4)?.parse::<i32>().ok()?;
    let month = date.get(5..7)?.parse::<i32>().ok()?;
    if !(1..=12).contains(&month) {
        return None;
    }
    Some((year, (month - 1) / 3 + 1))
}

fn previous_season(year: i32, season: i32) -> (i32, i32) {
    if season > 1 {
        (year, season - 1)
    } else {
        (year - 1, 4)
    }
}

fn calendar_cache_key() -> String {
    local_today()
        .and_then(|today| season_for_date(&today))
        .map(|(year, season)| format!("{CALENDAR_CACHE_PREFIX}-{year}-{season}"))
        .unwrap_or_else(|| CALENDAR_CACHE_PREFIX.to_owned())
}

pub enum Command {
    RestoreSession,
    LoginToken(String),
    StartOAuth,
    Logout,
    Search {
        keyword: String,
        sort: String,
        offset: i32,
        generation: u64,
    },
    Browse {
        query: BrowseQuery,
        offset: i32,
        generation: u64,
    },
    Explore {
        generation: u64,
        sections: Vec<ExploreSection>,
    },
    Calendar {
        generation: u64,
        force: bool,
    },
    Collections {
        collection_type: i32,
        offset: i32,
        generation: u64,
    },
    Subject {
        id: i32,
        generation: u64,
    },
    Episodes {
        id: i32,
        offset: i32,
        generation: u64,
    },
    EpisodeThumbnails {
        id: i32,
        generation: u64,
    },
    EpisodeComments {
        episode_id: i32,
        generation: u64,
    },
    SubjectExtras {
        id: i32,
        generation: u64,
    },
    OnDeck {
        generation: u64,
    },
    EpisodeStates {
        id: i32,
        generation: u64,
    },
    SetEpisodeWatched {
        id: i32,
        episode_id: i32,
        watched: bool,
        generation: u64,
    },
    /// 播放器自动标记：已收藏就直接写；未收藏时单集条目补成看过，
    /// 多集条目只回本机记录。
    ResolveEpisodeWatch {
        id: i32,
        episode_id: i32,
        episode_type: i32,
    },
    /// 用户刚完成收藏：把之前记在本机的已看批量上传。
    UploadLocalWatches {
        id: i32,
        episode_ids: Vec<i32>,
    },
    SetCollection {
        id: i32,
        collection_type: Option<i32>,
        rate: Option<i32>,
        comment: Option<String>,
        generation: u64,
    },
    /// 首页「已看完」把条目直接移到「看过」。
    MoveToWatched {
        id: i32,
        generation: u64,
    },
    SetEpisodeRange {
        id: i32,
        episode_ids: Vec<i32>,
        generation: u64,
    },
    ReplayEpisodeWatches {
        items: Vec<PendingEpisodeWatch>,
    },
    Shutdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingWatchOutcome {
    Synced,
    Retry,
    Rejected,
    /// 条目未收藏且不是单集：这条进度只保留在本机。
    LocalOnly,
}

#[derive(Debug, Clone)]
pub struct PendingWatchResult {
    pub item: PendingEpisodeWatch,
    pub outcome: PendingWatchOutcome,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchTarget {
    Collected(i32),
    AutoCollected,
    LocalOnly,
}

impl WatchTarget {
    fn collection_type(self) -> i32 {
        match self {
            Self::Collected(collection_type) => collection_type,
            Self::AutoCollected => 2,
            Self::LocalOnly => 0,
        }
    }
}

pub enum Event {
    Session {
        view: Option<SessionView>,
        error: Option<String>,
        expired: bool,
        final_event: bool,
    },
    AuthWaiting,
    AuthError {
        message: String,
        url: Option<String>,
    },
    Search {
        generation: u64,
        offset: i32,
        data: Option<Vec<crate::bangumi::model::SubjectCard>>,
        total: i32,
        error: Option<String>,
        final_event: bool,
    },
    Browse {
        generation: u64,
        offset: i32,
        data: Option<Vec<SubjectCard>>,
        total: i32,
        error: Option<String>,
        final_event: bool,
    },
    Explore {
        generation: u64,
        recent: Vec<SubjectCard>,
        season_top: Vec<SubjectCard>,
        recent_finished: Vec<SubjectCard>,
        error: Option<String>,
        final_event: bool,
    },
    Calendar {
        generation: u64,
        days: Option<Vec<ScheduleDay>>,
        error: Option<String>,
        final_event: bool,
    },
    Collections {
        generation: u64,
        collection_type: i32,
        offset: i32,
        data: Option<Vec<CollectionCard>>,
        total: i32,
        error: Option<String>,
        final_event: bool,
    },
    Subject {
        generation: u64,
        id: i32,
        view: Option<Box<SubjectView>>,
        cached: bool,
        error: Option<String>,
        final_event: bool,
    },
    Episodes {
        generation: u64,
        id: i32,
        offset: i32,
        data: Option<Vec<EpisodeItem>>,
        total: i32,
        cached: bool,
        error: Option<String>,
        final_event: bool,
    },
    SubjectExtras {
        generation: u64,
        id: i32,
        characters: Option<Vec<SubjectCharacter>>,
        characters_total: i32,
        relations: Option<Vec<SubjectRelationItem>>,
        recs: Option<Vec<SubjectRecItem>>,
        final_event: bool,
    },
    EpisodeThumbnails {
        generation: u64,
        id: i32,
        /// 集号 -> 缩略图 URL；没有可靠数据时为空。
        thumbs: Vec<(i32, String)>,
    },
    EpisodeComments {
        generation: u64,
        episode_id: i32,
        data: Option<Vec<CommentItem>>,
        cached: bool,
        error: Option<String>,
        final_event: bool,
    },
    OnDeck {
        generation: u64,
        items: Option<Vec<OnDeckItem>>,
        backlog: Option<Vec<BacklogItem>>,
        updated_at: u64,
        error: Option<String>,
        final_event: bool,
    },
    EpisodeStates {
        generation: u64,
        id: i32,
        states: Option<Vec<(i32, i32)>>,
        collected: bool,
        watched_total: i32,
        collection_type: i32,
        rate: i32,
        comment: String,
        final_event: bool,
    },
    EpisodeWatched {
        id: i32,
        episode_id: i32,
        watched: bool,
        generation: u64,
        error: Option<String>,
        retryable: bool,
        final_event: bool,
    },
    CollectionUpdated {
        id: i32,
        collection_type: Option<i32>,
        rate: Option<i32>,
        comment: Option<String>,
        generation: u64,
        error: Option<String>,
        final_event: bool,
    },
    WatchedMoved {
        id: i32,
        generation: u64,
        error: Option<String>,
        final_event: bool,
    },
    EpisodeRangeMarked {
        id: i32,
        episode_ids: Vec<i32>,
        generation: u64,
        error: Option<String>,
        retryable: bool,
        final_event: bool,
    },
    ResolvedEpisodeWatch {
        id: i32,
        episode_id: i32,
        episode_type: i32,
        /// 本次是否自动新建了收藏（单集条目）。
        collected: bool,
        /// 新建时写入的分类，已收藏时为原分类。
        collection_type: i32,
        /// 未收藏且不是单集：只写本机，不碰服务端。
        local_only: bool,
        error: Option<String>,
        retryable: bool,
        final_event: bool,
    },
    LocalWatchesUploaded {
        id: i32,
        episode_ids: Vec<i32>,
        error: Option<String>,
        retryable: bool,
        final_event: bool,
    },
    PendingWatchesSynced {
        results: Vec<PendingWatchResult>,
        error: Option<String>,
        final_event: bool,
    },
}

pub fn spawn(events: Arc<Mutex<Vec<Event>>>) -> Sender<Command> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || run(receiver, events));
    sender
}

struct Worker {
    api: BangumiClient,
    airtime: AirtimeResolver,
    thumbs: ThumbnailResolver,
    sessions: SessionManager,
    cache: Cache,
    snapshot: SnapshotStore,
    events: Arc<Mutex<Vec<Event>>>,
}

impl Worker {
    fn new(events: Arc<Mutex<Vec<Event>>>) -> Self {
        Self {
            api: BangumiClient::new(),
            airtime: AirtimeResolver::new(),
            thumbs: ThumbnailResolver::new(),
            sessions: SessionManager::with_keyring(),
            cache: Cache::new(),
            snapshot: SnapshotStore::new(),
            events,
        }
    }

    fn emit(&self, event: Event) {
        if let Ok(mut events) = self.events.lock() {
            events.push(event);
        }
    }

    fn emit_session(&self, view: Option<SessionView>, error: Option<String>, expired: bool) {
        self.emit(Event::Session {
            view,
            error,
            expired,
            final_event: true,
        });
    }

    fn restore_stored_session(&mut self) -> Result<Option<SessionView>, AuthError> {
        restore_stored_session_on(&mut self.sessions, &self.snapshot, &self.api)
    }

    fn restore_session(&mut self) {
        match self.restore_stored_session() {
            Ok(Some(view)) => self.emit_session(Some(view), None, false),
            Ok(None) => self.emit_session(None, None, false),
            Err(error) => self.emit_session(None, Some(error.message), error.expired),
        }
    }

    fn login_token(&mut self, token: String) {
        match self.sessions.login_token(&self.api, &token) {
            Ok(view) => {
                self.snapshot.clear_collections();
                self.emit_session(Some(view), None, false);
            }
            Err(error) => self.emit_session(None, Some(error.message), false),
        }
    }

    fn start_oauth(&mut self) {
        self.emit(Event::AuthWaiting);
        match self.sessions.login_oauth(&self.api) {
            Ok(view) => {
                self.snapshot.clear_collections();
                self.emit_session(Some(view), None, false);
            }
            Err(error) => self.emit(Event::AuthError {
                message: error.message,
                url: error.oauth_url,
            }),
        }
    }

    fn logout(&mut self) {
        self.snapshot.clear();
        let error = self.sessions.logout().err().map(|error| error.message);
        self.emit_session(None, error, false);
    }

    fn search(&mut self, keyword: String, sort: String, offset: i32, generation: u64) {
        let keyword = keyword.trim().to_owned();
        if keyword.is_empty() {
            self.emit(Event::Search {
                generation,
                offset,
                data: Some(Vec::new()),
                total: 0,
                error: None,
                final_event: true,
            });
            return;
        }
        let show_nsfw = crate::settings::show_nsfw();
        let token = if show_nsfw {
            self.sessions.access_token(&self.api).ok().flatten()
        } else {
            None
        };
        let result = retry_api(|| {
            self.api.search_subjects(
                &keyword,
                &sort,
                SEARCH_LIMIT,
                offset,
                token.as_deref(),
                show_nsfw,
            )
        });
        self.emit_search(generation, offset, result);
    }

    fn emit_search(
        &self,
        generation: u64,
        offset: i32,
        result: Result<Page<SubjectSummary>, ApiError>,
    ) {
        match result {
            Ok(page) => {
                let data = page
                    .data
                    .iter()
                    .map(crate::bangumi::model::SubjectCard::from)
                    .collect();
                self.emit(Event::Search {
                    generation,
                    offset,
                    data: Some(data),
                    total: page.total,
                    error: None,
                    final_event: true,
                });
            }
            Err(error) => {
                self.emit(Event::Search {
                    generation,
                    offset,
                    data: None,
                    total: 0,
                    error: Some(error.message),
                    final_event: true,
                });
            }
        }
    }

    fn browse(&mut self, query: BrowseQuery, offset: i32, generation: u64) {
        let show_nsfw = crate::settings::show_nsfw();
        let token = if show_nsfw {
            self.sessions.access_token(&self.api).ok().flatten()
        } else {
            None
        };
        let result = retry_api(|| {
            self.api
                .browse_subjects(&query, BROWSE_LIMIT, offset, token.as_deref(), show_nsfw)
        });
        match result {
            Ok(page) => {
                let data = page.data.iter().map(SubjectCard::from).collect();
                self.emit(Event::Browse {
                    generation,
                    offset,
                    data: Some(data),
                    total: page.total,
                    error: None,
                    final_event: true,
                });
            }
            Err(error) => {
                self.emit(Event::Browse {
                    generation,
                    offset,
                    data: None,
                    total: 0,
                    error: Some(error.message),
                    final_event: true,
                });
            }
        }
    }

    /// 只刷新调用方指定、当前可见的分区。每个分区独立缓存，20 分钟内复用；
    /// 过期时先展示旧内容再到后台刷新。部分请求失败就保留对应那一块旧数据。
    fn explore(&mut self, generation: u64, sections: Vec<ExploreSection>) {
        let mut requested = sections;
        requested.sort_unstable();
        requested.dedup();
        if requested.is_empty() {
            return;
        }

        let show_nsfw = crate::settings::show_nsfw();
        let mut feed = self.snapshot.load_explore(show_nsfw);
        let mut to_fetch = Vec::new();
        let mut has_cached = false;
        for &section in &requested {
            match self
                .snapshot
                .load_explore_section(show_nsfw, section)
                .filter(|cached| cached.age_secs <= EXPLORE_MAX_STALE_SECS)
            {
                Some(cached) => {
                    has_cached = true;
                    set_explore_section(&mut feed, section, cached.data);
                    if !cached.fresh {
                        to_fetch.push(section);
                    }
                }
                None => to_fetch.push(section),
            }
        }
        if to_fetch.is_empty() {
            self.emit_explore(generation, feed, None, true);
            return;
        }
        if has_cached {
            self.emit_explore(generation, feed.clone(), None, false);
        }
        let token = if show_nsfw {
            self.sessions.access_token(&self.api).ok().flatten()
        } else {
            None
        };

        let mut errors = Vec::new();
        for section in to_fetch {
            match section {
                ExploreSection::Recent => match local_date_days_ago(EXPLORE_RECENT_DAYS) {
                    None => errors.push("近期注目：无法读取本机日期".to_owned()),
                    Some(since) => {
                        match retry_api(|| {
                            self.api.recent_subjects(
                                &since,
                                EXPLORE_RECENT_LIMIT,
                                0,
                                token.as_deref(),
                                show_nsfw,
                            )
                        }) {
                            Ok(page) => {
                                let items =
                                    page.data.iter().map(SubjectCard::from).collect::<Vec<_>>();
                                let _ = self
                                    .snapshot
                                    .save_explore_section(show_nsfw, section, &items);
                                set_explore_section(&mut feed, section, items);
                            }
                            Err(error) => {
                                errors.push(format!("近期注目：{}", error.message));
                            }
                        }
                    }
                },
                ExploreSection::SeasonTop => {
                    let season = local_today().and_then(|today| season_for_date(&today));
                    let Some((year, quarter)) = season else {
                        errors.push("本季高分：无法读取本机日期".to_owned());
                        continue;
                    };
                    let query = BrowseQuery {
                        region: "日本".to_owned(),
                        kind: "TV".to_owned(),
                        tag: String::new(),
                        year_from: year,
                        year_to: year,
                        season: quarter,
                        sort: "score".to_owned(),
                    };
                    match retry_api(|| {
                        self.api.browse_subjects(
                            &query,
                            EXPLORE_SECTION_LIMIT as i32,
                            0,
                            token.as_deref(),
                            show_nsfw,
                        )
                    }) {
                        Ok(page) => {
                            let items = page.data.iter().map(SubjectCard::from).collect::<Vec<_>>();
                            let _ = self
                                .snapshot
                                .save_explore_section(show_nsfw, section, &items);
                            set_explore_section(&mut feed, section, items);
                        }
                        Err(error) => errors.push(format!("本季高分：{}", error.message)),
                    }
                }
                ExploreSection::RecentFinished => {
                    let season = local_today().and_then(|today| season_for_date(&today));
                    let Some((year, quarter)) = season else {
                        errors.push("最近完结：无法读取本机日期".to_owned());
                        continue;
                    };
                    let (prev_year, prev_quarter) = previous_season(year, quarter);
                    let query = BrowseQuery {
                        region: "日本".to_owned(),
                        kind: "TV".to_owned(),
                        tag: String::new(),
                        year_from: prev_year,
                        year_to: prev_year,
                        season: prev_quarter,
                        sort: "heat".to_owned(),
                    };
                    match retry_api(|| {
                        self.api.browse_subjects(
                            &query,
                            EXPLORE_FINISHED_FETCH_LIMIT,
                            0,
                            token.as_deref(),
                            show_nsfw,
                        )
                    }) {
                        Ok(page) => {
                            let airing = self.calendar_ids();
                            let items = page
                                .data
                                .iter()
                                .filter(|item| {
                                    airing.as_ref().is_none_or(|ids| !ids.contains(&item.id))
                                })
                                .take(EXPLORE_SECTION_LIMIT)
                                .map(SubjectCard::from)
                                .collect::<Vec<_>>();
                            let _ = self
                                .snapshot
                                .save_explore_section(show_nsfw, section, &items);
                            set_explore_section(&mut feed, section, items);
                        }
                        Err(error) => errors.push(format!("最近完结：{}", error.message)),
                    }
                }
            }
        }

        if explore_feed_is_empty(&feed) && !errors.is_empty() {
            let error = Some(errors.join("；"));
            self.emit_explore(generation, feed, error, true);
            return;
        }
        self.emit_explore(generation, feed, None, true);
    }

    fn emit_explore(
        &self,
        generation: u64,
        feed: ExploreFeed,
        error: Option<String>,
        final_event: bool,
    ) {
        self.emit(Event::Explore {
            generation,
            recent: feed.recent,
            season_top: feed.season_top,
            recent_finished: feed.recent_finished,
            error,
            final_event,
        });
    }

    /// 整周新番更新表：6 小时内复用缓存；过期或手动刷新时先展示旧表，
    /// 网络失败保留旧表并附带错误，页面据此区分空态和刷新失败提示。
    fn calendar(&mut self, generation: u64, force: bool) {
        let cache_key = calendar_cache_key();
        let cached = self
            .cache
            .load::<Vec<CalendarDay>>(&cache_key, CALENDAR_TTL);
        if let Some(cached) = &cached {
            if cached.fresh && !force {
                self.emit_calendar(generation, Some(cached.data.as_slice()), None, true);
                return;
            }
            self.emit_calendar(generation, Some(cached.data.as_slice()), None, false);
        }
        match retry_api(|| self.api.calendar()) {
            Ok(days) if !days.is_empty() => {
                let _ = self.cache.store(&cache_key, &days);
                self.emit_calendar(generation, Some(days.as_slice()), None, true);
            }
            Ok(days) => {
                if cached.is_none() {
                    self.emit_calendar(generation, Some(days.as_slice()), None, true);
                } else {
                    self.emit(Event::Calendar {
                        generation,
                        days: None,
                        error: None,
                        final_event: true,
                    });
                }
            }
            Err(error) => {
                let fallback_days = cached
                    .as_ref()
                    .map(|cached| cached.data.as_slice())
                    .unwrap_or(&[]);
                let schedule = self.schedule_days_with_airtimes(fallback_days, true);
                let has_schedule = schedule.iter().any(|day| !day.items.is_empty());
                self.emit(Event::Calendar {
                    generation,
                    days: has_schedule.then_some(schedule),
                    error: Some(error.message),
                    final_event: true,
                });
            }
        }
    }

    fn emit_calendar(
        &self,
        generation: u64,
        days: Option<&[CalendarDay]>,
        error: Option<String>,
        final_event: bool,
    ) {
        let schedule = days.map(|days| self.schedule_days_with_airtimes(days, final_event));
        self.emit(Event::Calendar {
            generation,
            days: schedule,
            error,
            final_event,
        });
    }

    fn schedule_days_with_airtimes(
        &self,
        days: &[CalendarDay],
        allow_network: bool,
    ) -> Vec<ScheduleDay> {
        let Some((week_start, week_end)) = local_week_bounds(now_secs() as i64) else {
            return schedule_days(&filter_active_calendar_days(days), &HashMap::new());
        };
        let nodes = self.airtime.week_nodes(week_start, week_end, allow_network);
        let catalog = self.airtime.schedule_catalog(allow_network);
        let links = self.airtime.link_snapshot(allow_network);
        let schedule_source = discover_week_days(
            days,
            &nodes,
            &catalog,
            links.as_deref(),
            week_start,
            week_end,
        );
        let requests = calendar_airtime_requests(&schedule_source);
        let airtimes = if allow_network {
            self.airtime.resolve_week(week_start, week_end, &requests)
        } else {
            self.airtime.cached_week(week_start, week_end, &requests)
        };
        schedule_days(&schedule_source, &airtimes)
    }

    fn collections(&mut self, collection_type: i32, offset: i32, generation: u64) {
        let username = self
            .sessions
            .view()
            .map(|view| view.username)
            .unwrap_or_default();
        if username.is_empty() {
            self.emit(Event::Collections {
                generation,
                collection_type,
                offset,
                data: None,
                total: 0,
                error: Some("请先登录 Bangumi".to_owned()),
                final_event: true,
            });
            return;
        }

        let result = self.with_auth(|api, token| {
            api.collections(collection_type, COLLECTION_LIMIT, offset, token)
        });
        match result {
            Ok(page) => self.emit_collections(generation, collection_type, offset, page, None),
            Err(error) => {
                if error.expired {
                    self.snapshot.clear();
                    self.emit(Event::Session {
                        view: None,
                        error: Some(error.message.clone()),
                        expired: true,
                        final_event: false,
                    });
                }
                self.emit(Event::Collections {
                    generation,
                    collection_type,
                    offset,
                    data: None,
                    total: 0,
                    error: Some(error.message),
                    final_event: true,
                });
            }
        }
    }

    fn emit_collections(
        &self,
        generation: u64,
        collection_type: i32,
        offset: i32,
        page: Page<UserCollection>,
        error: Option<String>,
    ) {
        let data = page
            .data
            .iter()
            .filter_map(|item| CollectionCard::try_from(item).ok())
            .collect::<Vec<_>>();
        if offset == 0 && self.sessions.view().is_some() {
            let snapshot = CollectionSnapshot {
                collection_type,
                collections_json: serde_json::to_string(&data).unwrap_or_else(|_| "[]".to_owned()),
                collections_total: page.total,
            };
            let _ = self.snapshot.save_collections(&snapshot);
        }
        self.emit(Event::Collections {
            generation,
            collection_type,
            offset,
            data: Some(data),
            total: page.total,
            error,
            final_event: true,
        });
    }

    fn on_deck_collections(&mut self) -> Result<Vec<CollectionCard>, AuthError> {
        let items = self.with_auth(|api, token| {
            let mut items = Vec::new();
            let mut offset = 0;
            loop {
                let page = api.collections(3, ON_DECK_COLLECTION_LIMIT, offset, token)?;
                let count = page.data.len();
                items.extend(page.data);
                offset += count as i32;
                if count == 0 || offset >= page.total {
                    break;
                }
            }
            Ok(items)
        })?;
        Ok(items
            .iter()
            .filter_map(|item| CollectionCard::try_from(item).ok())
            .collect())
    }

    fn calendar_ids(&mut self) -> Option<HashSet<i32>> {
        let cache_key = calendar_cache_key();
        let cached = self
            .cache
            .load::<Vec<CalendarDay>>(&cache_key, CALENDAR_TTL);
        if let Some(cached) = &cached {
            if cached.fresh {
                return calendar_id_set(&cached.data);
            }
        }
        match retry_api(|| self.api.calendar()) {
            Ok(days) if !days.is_empty() => {
                let _ = self.cache.store(&cache_key, &days);
                calendar_id_set(&days)
            }
            Ok(_) => cached.and_then(|cached| calendar_id_set(&cached.data)),
            Err(_) => cached.and_then(|cached| calendar_id_set(&cached.data)),
        }
    }

    fn on_deck_episodes(&mut self, id: i32) -> Option<Vec<Episode>> {
        let key = format!("episodes-{id}-0");
        let cached = self.cache.load::<Page<Episode>>(&key, ON_DECK_EPISODE_TTL);
        if let Some(cached) = &cached {
            if cached.fresh && cached.data.data.len() as i32 >= cached.data.total {
                return Some(cached.data.data.clone());
            }
        }
        match self.with_optional_auth(|api, token| {
            let mut data = Vec::new();
            let mut offset = 0;
            let total = loop {
                let page = api.episodes(id, EPISODE_LIMIT, offset, token)?;
                let count = page.data.len();
                data.extend(page.data);
                offset += count as i32;
                if count == 0 || offset >= page.total {
                    break page.total;
                }
            };
            Ok(Page {
                total,
                limit: data.len() as i32,
                offset: 0,
                data,
            })
        }) {
            Ok(page) => {
                let _ = self.cache.store(&key, &page);
                Some(page.data)
            }
            Err(_) => cached.map(|cached| cached.data.data),
        }
    }

    fn emit_on_deck_error(&self, generation: u64, message: String) {
        self.emit(Event::OnDeck {
            generation,
            items: None,
            backlog: None,
            updated_at: 0,
            error: Some(message),
            final_event: true,
        });
    }

    fn on_deck(&mut self, generation: u64) {
        if self.sessions.view().is_none() {
            self.emit_on_deck_error(generation, "请先登录 Bangumi".to_owned());
            return;
        }
        let collections = match self.on_deck_collections() {
            Ok(collections) => collections,
            Err(error) => {
                if error.expired {
                    self.emit(Event::Session {
                        view: None,
                        error: Some(error.message.clone()),
                        expired: true,
                        final_event: false,
                    });
                }
                self.emit_on_deck_error(generation, error.message);
                return;
            }
        };
        if collections.is_empty() {
            let _ = self.snapshot.save_on_deck("[]");
            let _ = self.snapshot.save_backlog("[]");
            self.emit(Event::OnDeck {
                generation,
                items: Some(Vec::new()),
                backlog: Some(Vec::new()),
                updated_at: now_secs(),
                error: None,
                final_event: true,
            });
            return;
        }

        let Some(today) = local_today() else {
            self.emit_on_deck_error(generation, "无法读取本地日期".to_owned());
            return;
        };
        let recent_cutoff = local_date_days_ago(14);
        let calendar = self.calendar_ids();
        let candidate_ids = collections
            .iter()
            .map(|collection| collection.subject.id)
            .filter(|id| {
                let collection = collections
                    .iter()
                    .find(|collection| collection.subject.id == *id);
                calendar
                    .as_ref()
                    .is_none_or(|calendar| calendar.contains(id))
                    || collection.is_some_and(|collection| {
                        recent_cutoff
                            .as_deref()
                            .is_some_and(|cutoff| updated_recently(&collection.updated_at, cutoff))
                    })
            })
            .collect::<Vec<_>>();
        let mut episodes = HashMap::new();
        for id in &candidate_ids {
            if let Some(list) = self.on_deck_episodes(*id) {
                episodes.insert(*id, list);
            }
        }
        if episodes.is_empty() && !candidate_ids.is_empty() {
            self.emit_on_deck_error(generation, "读取剧集失败".to_owned());
            return;
        }

        let mut airtime_requests = Vec::new();
        for id in &candidate_ids {
            let Some(list) = episodes.get(id) else {
                continue;
            };
            let Some(collection) = collections
                .iter()
                .find(|collection| collection.subject.id == *id)
            else {
                continue;
            };
            let main = main_episodes(list);
            let watched = collection.ep_status.max(0) as usize;
            let Some(next) = main.get(watched) else {
                continue;
            };
            let next_airdate = next.airdate.as_deref().unwrap_or("");
            let in_calendar = calendar
                .as_ref()
                .is_some_and(|calendar| calendar.contains(id));
            // 待看番的当前集可能已经播过，但时间轴还要显示再下一集；
            // 只要还有未来集或仍在放送表里就需要精确时刻。
            let upcoming_airdate = main
                .iter()
                .skip(watched)
                .filter_map(|episode| episode.airdate.as_deref())
                .find(|airdate| !airdate.is_empty() && *airdate >= today.as_str())
                .unwrap_or("");
            if next_airdate < today.as_str() && upcoming_airdate.is_empty() && !in_calendar {
                continue;
            }
            let year = collection
                .subject
                .date
                .get(0..4)
                .and_then(|value| value.parse::<i32>().ok());
            let title = if collection.subject.name.trim().is_empty() {
                collection.subject.title.clone()
            } else {
                collection.subject.name.clone()
            };
            airtime_requests.push(AirtimeRequest {
                subject_id: *id,
                title,
                year,
                episodes: main.len() as i32,
            });
        }
        let airtimes = self.airtime.resolve_many(&airtime_requests);
        let now = now_secs() as i64;
        let items = build_on_deck_at(
            &collections,
            &episodes,
            calendar.as_ref(),
            &today,
            recent_cutoff.as_deref(),
            &airtimes,
            now,
        );
        let backlog = build_backlog(&collections, &items);
        let json = serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_owned());
        let _ = self.snapshot.save_on_deck(&json);
        let backlog_json = serde_json::to_string(&backlog).unwrap_or_else(|_| "[]".to_owned());
        let _ = self.snapshot.save_backlog(&backlog_json);
        self.emit(Event::OnDeck {
            generation,
            items: Some(items),
            backlog: Some(backlog),
            updated_at: now_secs(),
            error: None,
            final_event: true,
        });
    }

    fn subject(&mut self, id: i32, generation: u64) {
        let key = format!("subject-{id}");
        let cached = self.cache.load::<SubjectDetail>(&key, SUBJECT_TTL);
        if let Some(cached) = cached {
            // 旧缓存没有 rating.count 时分布全是 0，即使未过 TTL 也要重取。
            let fresh = cached.fresh && !cached.data.needs_rating_refresh();
            let view = SubjectView::from(&cached.data);
            self.emit(Event::Subject {
                generation,
                id,
                view: Some(Box::new(view)),
                cached: true,
                error: None,
                final_event: fresh,
            });
            if fresh {
                return;
            }
        }

        match self.with_optional_auth(|api, token| api.subject(id, token)) {
            Ok(detail) => {
                let _ = self.cache.store(&key, &detail);
                self.emit(Event::Subject {
                    generation,
                    id,
                    view: Some(Box::new(SubjectView::from(&detail))),
                    cached: false,
                    error: None,
                    final_event: true,
                });
            }
            Err(error) => {
                self.emit(Event::Subject {
                    generation,
                    id,
                    view: None,
                    cached: false,
                    error: Some(error.message),
                    final_event: true,
                });
            }
        }
    }

    /// 详情页扩展模块（角色 / 关联 / 推荐）：需要登录，失败或未登录时
    /// 静默返回空数据，不写入错误也不打断主详情。
    fn subject_extras(&mut self, id: i32, generation: u64) {
        if id <= 0 {
            self.emit(Event::SubjectExtras {
                generation,
                id,
                characters: Some(Vec::new()),
                characters_total: 0,
                relations: Some(Vec::new()),
                recs: Some(Vec::new()),
                final_event: true,
            });
            return;
        }

        // v3 缓存：角色改用竖版 small 小图并保存 total，关联 / 推荐已过滤为非动画。
        let characters_key = subject_characters_key(id);
        let relations_key = subject_relations_key(id);
        let recs_key = subject_recs_key(id);
        let cached_characters = self
            .cache
            .load::<Page<SubjectCharacter>>(&characters_key, SUBJECT_EXTRAS_TTL);
        let cached_relations = self
            .cache
            .load::<Vec<SubjectRelationItem>>(&relations_key, SUBJECT_EXTRAS_TTL);
        let cached_recs = self
            .cache
            .load::<Vec<SubjectRecItem>>(&recs_key, SUBJECT_EXTRAS_TTL);
        let all_fresh = cached_characters
            .as_ref()
            .is_some_and(|cached| cached.fresh)
            && cached_relations.as_ref().is_some_and(|cached| cached.fresh)
            && cached_recs.as_ref().is_some_and(|cached| cached.fresh);
        let has_cached =
            cached_characters.is_some() || cached_relations.is_some() || cached_recs.is_some();
        if has_cached {
            self.emit(Event::SubjectExtras {
                generation,
                id,
                characters: cached_characters
                    .as_ref()
                    .map(|cached| cached.data.data.clone()),
                characters_total: cached_characters
                    .as_ref()
                    .map(|cached| cached.data.total)
                    .unwrap_or(0),
                relations: cached_relations.as_ref().map(|cached| cached.data.clone()),
                recs: cached_recs.as_ref().map(|cached| cached.data.clone()),
                final_event: all_fresh,
            });
            if all_fresh {
                return;
            }
        }

        if self.sessions.view().is_none() {
            self.emit(Event::SubjectExtras {
                generation,
                id,
                characters: None,
                characters_total: 0,
                relations: None,
                recs: None,
                final_event: true,
            });
            return;
        }

        let need_characters = cached_characters.is_none_or(|cached| !cached.fresh);
        let need_relations = cached_relations.is_none_or(|cached| !cached.fresh);
        let need_recs = cached_recs.is_none_or(|cached| !cached.fresh);

        let mut characters = None;
        let mut characters_total = 0;
        if need_characters {
            if let Ok(page) = self.with_auth(|api, token| api.subject_characters(id, token)) {
                characters_total = page.total;
                let _ = self.cache.store(&characters_key, &page);
                characters = Some(page.data);
            }
        }
        let mut relations = None;
        if need_relations {
            if let Ok(items) = self.with_auth(|api, token| api.subject_relations(id, token)) {
                let _ = self.cache.store(&relations_key, &items);
                relations = Some(items);
            }
        }
        let mut recs = None;
        if need_recs {
            if let Ok(items) = self.with_auth(|api, token| api.subject_recs(id, token)) {
                let _ = self.cache.store(&recs_key, &items);
                recs = Some(items);
            }
        }
        self.emit(Event::SubjectExtras {
            generation,
            id,
            characters,
            characters_total,
            relations,
            recs,
            final_event: true,
        });
    }

    fn episodes(&mut self, id: i32, offset: i32, generation: u64) {
        let key = format!("episodes-{id}-{offset}");
        let cached = self.cache.load::<Page<Episode>>(&key, EPISODE_TTL);
        if let Some(cached) = cached {
            self.emit(Event::Episodes {
                generation,
                id,
                offset,
                data: Some(cached.data.data.iter().map(EpisodeItem::from).collect()),
                total: cached.data.total,
                cached: true,
                error: None,
                final_event: cached.fresh,
            });
            if cached.fresh {
                return;
            }
        }

        match self.with_optional_auth(|api, token| api.episodes(id, EPISODE_LIMIT, offset, token)) {
            Ok(page) => {
                let _ = self.cache.store(&key, &page);
                self.emit(Event::Episodes {
                    generation,
                    id,
                    offset,
                    data: Some(page.data.iter().map(EpisodeItem::from).collect()),
                    total: page.total,
                    cached: false,
                    error: None,
                    final_event: true,
                });
            }
            Err(error) => {
                self.emit(Event::Episodes {
                    generation,
                    id,
                    offset,
                    data: None,
                    total: 0,
                    cached: false,
                    error: Some(error.message),
                    final_event: true,
                });
            }
        }
    }

    /// AniList 分集缩略图。条目映射复用放送时刻的缓存；没有匹配时返回
    /// 空表，界面继续用占位图。
    fn episode_thumbnails(&mut self, id: i32, generation: u64) {
        let request = self
            .cache
            .load::<SubjectDetail>(&format!("subject-{id}"), Duration::ZERO)
            .map(|cached| cached.data)
            .map(|subject| AirtimeRequest {
                subject_id: id,
                title: if subject.name.trim().is_empty() {
                    subject.title().to_owned()
                } else {
                    subject.name
                },
                year: subject
                    .date
                    .as_deref()
                    .and_then(|date| date.get(0..4))
                    .and_then(|year| year.parse::<i32>().ok()),
                episodes: if subject.total_episodes > 0 {
                    subject.total_episodes
                } else {
                    subject.eps
                },
            });
        let thumbs = request
            .and_then(|request| self.airtime.media_id(&request))
            .and_then(|media_id| self.thumbs.resolve(media_id))
            .map(|map| map.by_episode.into_iter().collect::<Vec<_>>())
            .unwrap_or_default();
        self.emit(Event::EpisodeThumbnails {
            generation,
            id,
            thumbs,
        });
    }

    /// 章节吐槽：先出 30 分钟内的缓存，再补一次网络刷新。
    fn episode_comments(&mut self, episode_id: i32, generation: u64) {
        if episode_id <= 0 {
            self.emit(Event::EpisodeComments {
                generation,
                episode_id,
                data: Some(Vec::new()),
                cached: false,
                error: None,
                final_event: true,
            });
            return;
        }

        let key = format!("episode-comments-{episode_id}");
        if let Some(cached) = self.cache.load::<Vec<CommentItem>>(&key, COMMENT_TTL) {
            self.emit(Event::EpisodeComments {
                generation,
                episode_id,
                data: Some(cached.data),
                cached: true,
                error: None,
                final_event: cached.fresh,
            });
            if cached.fresh {
                return;
            }
        }

        match self.with_optional_auth(|api, token| api.episode_comments(episode_id, token)) {
            Ok(list) => {
                let items = list.iter().map(CommentItem::from).collect::<Vec<_>>();
                let _ = self.cache.store(&key, &items);
                self.emit(Event::EpisodeComments {
                    generation,
                    episode_id,
                    data: Some(items),
                    cached: false,
                    error: None,
                    final_event: true,
                });
            }
            Err(error) => self.emit(Event::EpisodeComments {
                generation,
                episode_id,
                data: None,
                cached: false,
                error: Some(error.message),
                final_event: true,
            }),
        }
    }

    fn episode_states(&mut self, id: i32, generation: u64) {
        if self.sessions.view().is_none() {
            self.emit(Event::EpisodeStates {
                generation,
                id,
                states: None,
                collected: false,
                watched_total: 0,
                collection_type: 0,
                rate: 0,
                comment: String::new(),
                final_event: true,
            });
            return;
        }

        let collection = self.with_auth(|api, token| api.user_collection(id, token));
        match collection {
            Ok(None) => {
                self.emit(Event::EpisodeStates {
                    generation,
                    id,
                    states: Some(Vec::new()),
                    collected: false,
                    watched_total: 0,
                    collection_type: 0,
                    rate: 0,
                    comment: String::new(),
                    final_event: true,
                });
            }
            Ok(Some(collection)) => {
                let watched_total = collection.ep_status;
                let collection_type = collection.collection_type;
                let rate = collection.rate;
                let comment = collection.comment.unwrap_or_default();
                let states = self.with_auth(|api, token| {
                    let mut states = Vec::new();
                    let mut offset = 0;
                    loop {
                        let page = api.episodes(id, 1000, offset, token)?;
                        let count = page.data.len();
                        states.extend(
                            page.data
                                .into_iter()
                                .filter(|episode| episode.collection_status != 0)
                                .map(|episode| (episode.id, episode.collection_status)),
                        );
                        offset += count as i32;
                        if count == 0 || offset >= page.total {
                            break;
                        }
                    }
                    Ok(states)
                });
                match states {
                    Ok(states) => self.emit(Event::EpisodeStates {
                        generation,
                        id,
                        states: Some(states),
                        collected: true,
                        watched_total,
                        collection_type,
                        rate,
                        comment: comment.clone(),
                        final_event: true,
                    }),
                    Err(error) => {
                        if error.expired {
                            self.emit(Event::Session {
                                view: None,
                                error: Some(error.message),
                                expired: true,
                                final_event: false,
                            });
                        }
                        self.emit(Event::EpisodeStates {
                            generation,
                            id,
                            states: None,
                            collected: true,
                            watched_total,
                            collection_type,
                            rate,
                            comment,
                            final_event: true,
                        });
                    }
                }
            }
            Err(error) => {
                if error.expired {
                    self.emit(Event::Session {
                        view: None,
                        error: Some(error.message),
                        expired: true,
                        final_event: false,
                    });
                }
                self.emit(Event::EpisodeStates {
                    generation,
                    id,
                    states: None,
                    collected: false,
                    watched_total: 0,
                    collection_type: 0,
                    rate: 0,
                    comment: String::new(),
                    final_event: true,
                });
            }
        }
    }

    fn set_episode_watched(&mut self, id: i32, episode_id: i32, watched: bool, generation: u64) {
        let state = if watched { 2 } else { 0 };
        let result =
            self.with_auth(|api, token| api.set_episode_collections(&[episode_id], state, token));
        let (error, retryable) = match result {
            Ok(()) => (None, false),
            Err(error) => {
                if error.expired {
                    self.emit(Event::Session {
                        view: None,
                        error: Some(error.message.clone()),
                        expired: true,
                        final_event: false,
                    });
                }
                (Some(error.message), error.retryable || error.expired)
            }
        };
        self.emit(Event::EpisodeWatched {
            id,
            episode_id,
            watched,
            generation,
            error,
            retryable,
            final_event: true,
        });
    }

    fn resolve_episode_watch(&mut self, id: i32, episode_id: i32, episode_type: i32) {
        if id <= 0 || episode_id <= 0 {
            return;
        }
        let target = match self.resolve_subject_collection(id, episode_type, true) {
            Ok(target) => target,
            Err(error) => {
                return self.fail_resolved_watch(id, episode_id, episode_type, false, 0, error)
            }
        };
        if target == WatchTarget::LocalOnly {
            self.emit(Event::ResolvedEpisodeWatch {
                id,
                episode_id,
                episode_type,
                collected: false,
                collection_type: 0,
                local_only: true,
                error: None,
                retryable: false,
                final_event: true,
            });
            return;
        }
        let collected = target == WatchTarget::AutoCollected;
        let collection_type = target.collection_type();
        match self.with_auth(|api, token| api.set_episode_collections(&[episode_id], 2, token)) {
            Ok(()) => self.emit(Event::ResolvedEpisodeWatch {
                id,
                episode_id,
                episode_type,
                collected,
                collection_type,
                local_only: false,
                error: None,
                retryable: false,
                final_event: true,
            }),
            Err(error) => self.fail_resolved_watch(
                id,
                episode_id,
                episode_type,
                collected,
                collection_type,
                error,
            ),
        }
    }

    /// 查一次收藏状态，决定这次观看应该写服务端还是只留本机。
    /// 未收藏的单集条目（电影、单集 OVA）直接补成看过，多集条目交给本机记录。
    fn resolve_subject_collection(
        &mut self,
        subject_id: i32,
        episode_type: i32,
        retry: bool,
    ) -> Result<WatchTarget, AuthError> {
        if self.sessions.view().is_none() {
            return Err(AuthError::transient("请先登录 Bangumi"));
        }
        let collection = with_auth_on(&mut self.sessions, &self.api, retry, |api, token| {
            api.user_collection(subject_id, token)
        })?;
        if let Some(collection) = collection {
            return Ok(WatchTarget::Collected(collection.collection_type));
        }
        if episode_type != 0 {
            return Ok(WatchTarget::LocalOnly);
        }
        let subject = with_auth_on(&mut self.sessions, &self.api, retry, |api, token| {
            api.subject(subject_id, token)
        })?;
        if !is_single_episode(&subject) {
            return Ok(WatchTarget::LocalOnly);
        }
        with_auth_on(&mut self.sessions, &self.api, retry, |api, token| {
            api.update_collection(subject_id, Some(2), None, None, token)
        })?;
        Ok(WatchTarget::AutoCollected)
    }

    fn fail_resolved_watch(
        &mut self,
        id: i32,
        episode_id: i32,
        episode_type: i32,
        collected: bool,
        collection_type: i32,
        error: AuthError,
    ) {
        if error.expired {
            self.emit(Event::Session {
                view: None,
                error: Some(error.message.clone()),
                expired: true,
                final_event: false,
            });
        }
        self.emit(Event::ResolvedEpisodeWatch {
            id,
            episode_id,
            episode_type,
            collected,
            collection_type,
            local_only: false,
            error: Some(error.message),
            retryable: error.retryable || error.expired,
            final_event: true,
        });
    }

    fn upload_local_watches(&mut self, id: i32, episode_ids: Vec<i32>) {
        if id <= 0 || episode_ids.is_empty() {
            return;
        }
        let result =
            self.with_auth(|api, token| api.set_episode_collections(&episode_ids, 2, token));
        let (error, retryable) = match result {
            Ok(()) => (None, false),
            Err(error) => {
                if error.expired {
                    self.emit(Event::Session {
                        view: None,
                        error: Some(error.message.clone()),
                        expired: true,
                        final_event: false,
                    });
                }
                (Some(error.message), error.retryable || error.expired)
            }
        };
        self.emit(Event::LocalWatchesUploaded {
            id,
            episode_ids,
            error,
            retryable,
            final_event: true,
        });
    }

    fn set_collection(
        &mut self,
        id: i32,
        collection_type: Option<i32>,
        rate: Option<i32>,
        comment: Option<String>,
        generation: u64,
    ) {
        let result = self.with_auth(|api, token| {
            api.update_collection(id, collection_type, rate, comment.as_deref(), token)
        });
        let error = match result {
            Ok(()) => None,
            Err(error) => {
                if error.expired {
                    self.emit(Event::Session {
                        view: None,
                        error: Some(error.message.clone()),
                        expired: true,
                        final_event: false,
                    });
                }
                Some(error.message)
            }
        };
        self.emit(Event::CollectionUpdated {
            id,
            collection_type,
            rate,
            comment,
            generation,
            error,
            final_event: true,
        });
    }

    fn move_to_watched(&mut self, id: i32, generation: u64) {
        let result =
            self.with_auth(|api, token| api.update_collection(id, Some(2), None, None, token));
        let error = match result {
            Ok(()) => None,
            Err(error) => {
                if error.expired {
                    self.emit(Event::Session {
                        view: None,
                        error: Some(error.message.clone()),
                        expired: true,
                        final_event: false,
                    });
                }
                Some(error.message)
            }
        };
        self.emit(Event::WatchedMoved {
            id,
            generation,
            error,
            final_event: true,
        });
    }

    fn set_episode_range(&mut self, id: i32, episode_ids: Vec<i32>, generation: u64) {
        let result = if episode_ids.is_empty() {
            Ok(())
        } else {
            self.with_auth(|api, token| api.set_episode_collections(&episode_ids, 2, token))
        };
        let (error, retryable) = match result {
            Ok(()) => (None, false),
            Err(error) => {
                if error.expired {
                    self.emit(Event::Session {
                        view: None,
                        error: Some(error.message.clone()),
                        expired: true,
                        final_event: false,
                    });
                }
                (Some(error.message), error.retryable || error.expired)
            }
        };
        self.emit(Event::EpisodeRangeMarked {
            id,
            episode_ids,
            generation,
            error,
            retryable,
            final_event: true,
        });
    }

    /// 重放断网期间排队的已看状态。按 (条目, 目标状态) 顺序写入各章节，
    /// 遇到可重试错误就停下，剩下的留到下一轮，避免离线时反复打接口。
    fn replay_episode_watches(&mut self, items: Vec<PendingEpisodeWatch>) {
        if items.is_empty() {
            self.emit(Event::PendingWatchesSynced {
                results: Vec::new(),
                error: None,
                final_event: true,
            });
            return;
        }
        let sync_api = self.api.for_background_sync();
        if self.sessions.view().is_none() {
            match restore_stored_session_on(&mut self.sessions, &self.snapshot, &sync_api) {
                Ok(Some(view)) => self.emit(Event::Session {
                    view: Some(view),
                    error: None,
                    expired: false,
                    final_event: false,
                }),
                Ok(None) => {
                    self.emit(Event::Session {
                        view: None,
                        error: None,
                        expired: false,
                        final_event: false,
                    });
                    let results = items
                        .into_iter()
                        .map(|item| PendingWatchResult {
                            item,
                            outcome: PendingWatchOutcome::Retry,
                            error: None,
                        })
                        .collect();
                    self.emit(Event::PendingWatchesSynced {
                        results,
                        error: None,
                        final_event: true,
                    });
                    return;
                }
                Err(error) => {
                    if error.expired {
                        self.emit(Event::Session {
                            view: None,
                            error: Some(error.message),
                            expired: true,
                            final_event: false,
                        });
                    }
                    let results = items
                        .into_iter()
                        .map(|item| PendingWatchResult {
                            item,
                            outcome: PendingWatchOutcome::Retry,
                            error: None,
                        })
                        .collect();
                    self.emit(Event::PendingWatchesSynced {
                        results,
                        error: None,
                        final_event: true,
                    });
                    return;
                }
            }
        }

        let groups = group_pending_watches(&items);
        let mut outcomes: Vec<Option<(PendingWatchOutcome, Option<String>)>> =
            vec![None; items.len()];
        let mut last_error = None;
        let mut stopped = false;
        for ((subject_id, watched), indices) in groups {
            if stopped {
                for index in indices {
                    outcomes[index] = Some((PendingWatchOutcome::Retry, last_error.clone()));
                }
                continue;
            }
            let needs_collect = indices.iter().any(|index| items[*index].ensure_collection);
            if needs_collect {
                let episode_type = items[indices[0]].episode_type;
                match self.resolve_subject_collection(subject_id, episode_type, false) {
                    Ok(WatchTarget::LocalOnly) => {
                        for index in &indices {
                            outcomes[*index] = Some((PendingWatchOutcome::LocalOnly, None));
                        }
                        continue;
                    }
                    Ok(_) => {}
                    Err(error) => {
                        if error.expired {
                            self.emit(Event::Session {
                                view: None,
                                error: Some(error.message.clone()),
                                expired: true,
                                final_event: false,
                            });
                        }
                        let retry = error.retryable || error.expired;
                        let outcome = if retry {
                            PendingWatchOutcome::Retry
                        } else {
                            PendingWatchOutcome::Rejected
                        };
                        last_error = Some(error.message.clone());
                        for index in indices {
                            outcomes[index] = Some((outcome, Some(error.message.clone())));
                        }
                        if retry {
                            stopped = true;
                        }
                        continue;
                    }
                }
            }
            let episode_ids = indices
                .iter()
                .map(|index| items[*index].episode_id)
                .collect::<Vec<_>>();
            let state = if watched { 2 } else { 0 };
            let result = with_auth_on(&mut self.sessions, &sync_api, false, |api, token| {
                api.set_episode_collections(&episode_ids, state, token)
            });
            match result {
                Ok(()) => {
                    for index in indices {
                        outcomes[index] = Some((PendingWatchOutcome::Synced, None));
                    }
                }
                Err(error) => {
                    if error.expired {
                        self.emit(Event::Session {
                            view: None,
                            error: Some(error.message.clone()),
                            expired: true,
                            final_event: false,
                        });
                    }
                    let retry = error.retryable || error.expired;
                    let outcome = if retry {
                        PendingWatchOutcome::Retry
                    } else {
                        PendingWatchOutcome::Rejected
                    };
                    last_error = Some(error.message.clone());
                    for index in indices {
                        outcomes[index] = Some((outcome, Some(error.message.clone())));
                    }
                    if retry {
                        stopped = true;
                    }
                }
            }
        }

        let results = items
            .into_iter()
            .zip(outcomes)
            .map(|(item, outcome)| {
                let (outcome, error) =
                    outcome.unwrap_or((PendingWatchOutcome::Retry, last_error.clone()));
                PendingWatchResult {
                    item,
                    outcome,
                    error,
                }
            })
            .collect();
        self.emit(Event::PendingWatchesSynced {
            results,
            error: last_error,
            final_event: true,
        });
    }

    fn with_auth<T>(
        &mut self,
        call: impl Fn(&BangumiClient, Option<&str>) -> Result<T, ApiError>,
    ) -> Result<T, AuthError> {
        with_auth_on(&mut self.sessions, &self.api, true, call)
    }

    /// 详情和剧集接口在登录后才能返回 NSFW 条目；未登录或令牌失效时退回匿名请求，
    /// 保证普通条目仍能打开，不让可选登录态影响 SFW 浏览。
    fn with_optional_auth<T>(
        &mut self,
        call: impl Fn(&BangumiClient, Option<&str>) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        let token = self.sessions.access_token(&self.api).ok().flatten();
        let Some(token) = token else {
            return retry_api(|| call(&self.api, None));
        };
        match retry_api(|| call(&self.api, Some(&token))) {
            Err(error) if error.is_unauthorized() => {
                if self.sessions.refresh_now(&self.api).is_ok() {
                    if let Ok(Some(token)) = self.sessions.access_token(&self.api) {
                        if let Ok(value) = retry_api(|| call(&self.api, Some(&token))) {
                            return Ok(value);
                        }
                    }
                }
                retry_api(|| call(&self.api, None))
            }
            result => result,
        }
    }
}

fn restore_stored_session_on(
    sessions: &mut SessionManager,
    snapshot: &SnapshotStore,
    api: &BangumiClient,
) -> Result<Option<SessionView>, AuthError> {
    match sessions.restore(api) {
        Ok(Some(view)) => {
            if snapshot
                .load()
                .is_some_and(|cached| cached.username != view.username)
            {
                snapshot.clear_collections();
            }
            Ok(Some(view))
        }
        Ok(None) => {
            snapshot.clear();
            Ok(None)
        }
        Err(error) => {
            if error.expired {
                snapshot.clear();
            }
            Err(error)
        }
    }
}

/// 单集条目（电影、单集 OVA）播完可以直接记成看过。
fn is_single_episode(subject: &SubjectDetail) -> bool {
    let episodes = if subject.total_episodes > 0 {
        subject.total_episodes
    } else {
        subject.eps
    };
    episodes == 1
}

fn with_auth_on<T>(
    sessions: &mut SessionManager,
    api: &BangumiClient,
    retry: bool,
    call: impl Fn(&BangumiClient, Option<&str>) -> Result<T, ApiError>,
) -> Result<T, AuthError> {
    let token = sessions
        .access_token(api)?
        .ok_or_else(|| AuthError::transient("请先登录 Bangumi"))?;
    let run = |token: &str| {
        if retry {
            retry_api(|| call(api, Some(token)))
        } else {
            call(api, Some(token))
        }
    };
    match run(&token) {
        Ok(value) => Ok(value),
        Err(error) if error.is_unauthorized() => {
            sessions.refresh_now(api)?;
            let token = sessions
                .access_token(api)?
                .ok_or_else(|| AuthError::expired("登录已失效，请重新登录"))?;
            run(&token).map_err(AuthError::from)
        }
        Err(error) => Err(error.into()),
    }
}

fn run(receiver: Receiver<Command>, events: Arc<Mutex<Vec<Event>>>) {
    let mut worker = Worker::new(events);
    for command in receiver {
        match command {
            Command::RestoreSession => worker.restore_session(),
            Command::LoginToken(token) => worker.login_token(token),
            Command::StartOAuth => worker.start_oauth(),
            Command::Logout => worker.logout(),
            Command::Search {
                keyword,
                sort,
                offset,
                generation,
            } => worker.search(keyword, sort, offset, generation),
            Command::Browse {
                query,
                offset,
                generation,
            } => worker.browse(query, offset, generation),
            Command::Explore {
                generation,
                sections,
            } => worker.explore(generation, sections),
            Command::Calendar { generation, force } => worker.calendar(generation, force),
            Command::Collections {
                collection_type,
                offset,
                generation,
            } => worker.collections(collection_type, offset, generation),
            Command::Subject { id, generation } => worker.subject(id, generation),
            Command::Episodes {
                id,
                offset,
                generation,
            } => worker.episodes(id, offset, generation),
            Command::EpisodeThumbnails { id, generation } => {
                worker.episode_thumbnails(id, generation)
            }
            Command::SubjectExtras { id, generation } => worker.subject_extras(id, generation),
            Command::EpisodeComments {
                episode_id,
                generation,
            } => worker.episode_comments(episode_id, generation),
            Command::OnDeck { generation } => worker.on_deck(generation),
            Command::EpisodeStates { id, generation } => worker.episode_states(id, generation),
            Command::SetEpisodeWatched {
                id,
                episode_id,
                watched,
                generation,
            } => worker.set_episode_watched(id, episode_id, watched, generation),
            Command::ResolveEpisodeWatch {
                id,
                episode_id,
                episode_type,
            } => worker.resolve_episode_watch(id, episode_id, episode_type),
            Command::UploadLocalWatches { id, episode_ids } => {
                worker.upload_local_watches(id, episode_ids)
            }
            Command::SetCollection {
                id,
                collection_type,
                rate,
                comment,
                generation,
            } => worker.set_collection(id, collection_type, rate, comment, generation),
            Command::MoveToWatched { id, generation } => worker.move_to_watched(id, generation),
            Command::SetEpisodeRange {
                id,
                episode_ids,
                generation,
            } => worker.set_episode_range(id, episode_ids, generation),
            Command::ReplayEpisodeWatches { items } => worker.replay_episode_watches(items),
            Command::Shutdown => break,
        }
    }
}

fn group_pending_watches(items: &[PendingEpisodeWatch]) -> Vec<((i32, bool), Vec<usize>)> {
    let mut groups: Vec<((i32, bool), Vec<usize>)> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        if let Some((_, indices)) = groups.iter_mut().find(|((subject_id, watched), _)| {
            *subject_id == item.subject_id && *watched == item.watched
        }) {
            indices.push(index);
        } else {
            groups.push(((item.subject_id, item.watched), vec![index]));
        }
    }
    groups
}

fn calendar_id_set(days: &[CalendarDay]) -> Option<HashSet<i32>> {
    let ids = days
        .iter()
        .flat_map(|day| day.items.iter())
        .map(|subject| subject.id)
        .collect::<HashSet<_>>();
    (!ids.is_empty()).then_some(ids)
}

fn calendar_subject_is_active(subject: &CalendarSubject, today: &str) -> bool {
    match air_status_at(&subject.air_date, subject.eps, today) {
        "airing" => true,
        "upcoming" => {
            let date = subject.air_date.as_str();
            date.len() == 10
                && date.as_bytes()[4] == b'-'
                && date.as_bytes()[7] == b'-'
                && date >= today
        }
        _ => false,
    }
}

fn filter_active_calendar_days(days: &[CalendarDay]) -> Vec<CalendarDay> {
    let today = today_local_date();
    days.iter()
        .map(|day| CalendarDay {
            weekday: day.weekday.clone(),
            items: day
                .items
                .iter()
                .filter(|item| calendar_subject_is_active(item, &today))
                .cloned()
                .collect(),
        })
        .collect()
}

fn discover_week_days(
    days: &[CalendarDay],
    nodes: &[WeeklyAiringNode],
    catalog: &BangumiScheduleMap,
    links: Option<&LinkMap>,
    week_start: i64,
    week_end: i64,
) -> Vec<CalendarDay> {
    let metadata = days
        .iter()
        .flat_map(|day| day.items.iter())
        .filter(|item| item.id > 0)
        .map(|item| (item.id, item.clone()))
        .collect::<HashMap<_, _>>();
    let mut groups = (1..=7)
        .map(|id| CalendarDay {
            weekday: Weekday {
                id,
                cn: String::new(),
            },
            items: Vec::new(),
        })
        .collect::<Vec<_>>();
    let mut catalog_ids = catalog.keys().copied().collect::<Vec<_>>();
    catalog_ids.sort_unstable();
    let mut reverse = HashMap::<i64, i32>::new();
    for &subject_id in &catalog_ids {
        if subject_id <= 0 {
            continue;
        }
        if let Some(entry) = catalog.get(&subject_id) {
            if let Some(media_id) = entry.anilist_id.filter(|id| *id > 0) {
                reverse.entry(media_id).or_insert(subject_id);
            }
        }
    }

    let linked_subject_id = |media_id: i64| {
        reverse
            .get(&media_id)
            .copied()
            .or_else(|| links.and_then(|links| links.unique_bgm_id(media_id)))
    };

    let mut selected = HashMap::<i64, &WeeklyAiringNode>::new();
    for node in nodes {
        let media_id = if node.media_id > 0 {
            node.media_id
        } else {
            node.media.id
        };
        if media_id <= 0
            || node.episode <= 0
            || node.airing_at < week_start
            || node.airing_at >= week_end
            || !is_weekly_media(node.media.format.as_deref())
        {
            continue;
        }
        let subject_id = linked_subject_id(media_id);
        // AniList 有时会在正式首播前挂出先行 / 特别篇节点；bangumi-data
        // 给出的首播时间更稳妥，不能把这些节点当成本周更新。
        if let Some(entry) = subject_id.and_then(|subject_id| catalog.get(&subject_id)) {
            if entry.begin.is_some_and(|begin| node.airing_at < begin) {
                continue;
            }
        }
        let replace = match selected.get(&media_id) {
            None => true,
            Some(current) => (node.airing_at, node.episode) < (current.airing_at, current.episode),
        };
        if replace {
            selected.insert(media_id, node);
        }
    }

    let mut ordered = selected.into_values().collect::<Vec<_>>();
    ordered.sort_by_key(|node| (node.airing_at, node.media_id));
    let mut seen = HashSet::new();
    for node in ordered {
        let media_id = if node.media_id > 0 {
            node.media_id
        } else {
            node.media.id
        };
        let Some(subject_id) =
            linked_subject_id(media_id).or_else(|| anilist_only_subject_id(media_id))
        else {
            continue;
        };
        if !seen.insert(subject_id) {
            continue;
        }
        let title_zh = catalog
            .get(&subject_id)
            .map(|entry| entry.title_zh.as_str())
            .unwrap_or("");
        let subject = metadata
            .get(&subject_id)
            .cloned()
            .unwrap_or_else(|| calendar_subject_from_anilist(subject_id, &node.media, title_zh));
        push_calendar_item(&mut groups, local_weekday(node.airing_at), subject);
    }

    for &subject_id in &catalog_ids {
        if subject_id <= 0 || seen.contains(&subject_id) {
            continue;
        }
        let Some(entry) = catalog.get(&subject_id) else {
            continue;
        };
        if !is_weekly_kind(&entry.kind) {
            continue;
        }
        let Some(begin) = entry
            .begin
            .or_else(|| (entry.start > 0).then_some(entry.start))
        else {
            continue;
        };
        if begin < week_start || begin >= week_end || entry.end.is_some_and(|end| end < week_start)
        {
            continue;
        }
        let weekday = local_weekday(if entry.start > 0 { entry.start } else { begin });
        let subject = metadata
            .get(&subject_id)
            .cloned()
            .unwrap_or_else(|| calendar_subject_from_catalog(subject_id, entry));
        push_calendar_item(&mut groups, weekday, subject);
        seen.insert(subject_id);
    }

    let today = today_local_date();
    let week_first_date = local_date_from_unix(week_start);
    let week_last_date = local_date_from_unix(week_end.saturating_sub(1));
    for day in days {
        if !(1..=7).contains(&day.weekday.id) {
            continue;
        }
        for subject in &day.items {
            if subject.id <= 0
                || seen.contains(&subject.id)
                || !calendar_subject_is_active_in_week(
                    subject,
                    &today,
                    &week_first_date,
                    &week_last_date,
                )
            {
                continue;
            }
            push_calendar_item(&mut groups, day.weekday.id, subject.clone());
            seen.insert(subject.id);
        }
    }
    groups
}

fn calendar_subject_is_active_in_week(
    subject: &CalendarSubject,
    today: &str,
    week_first_date: &str,
    week_last_date: &str,
) -> bool {
    match air_status_at(&subject.air_date, subject.eps, today) {
        "airing" => true,
        "finished" => air_ends_on_or_after(&subject.air_date, subject.eps, week_first_date),
        "upcoming" => {
            let date = subject.air_date.as_str();
            date.len() == 10
                && date.as_bytes()[4] == b'-'
                && date.as_bytes()[7] == b'-'
                && date >= today
                && date <= week_last_date
        }
        _ => false,
    }
}

fn push_calendar_item(days: &mut [CalendarDay], weekday: i32, subject: CalendarSubject) {
    if !(1..=7).contains(&weekday) {
        return;
    }
    days[(weekday - 1) as usize].items.push(subject);
}

fn is_weekly_media(format: Option<&str>) -> bool {
    match format {
        None => true,
        Some(value) => matches!(value, "TV" | "TV_SHORT" | "ONA" | "OVA"),
    }
}

fn is_weekly_kind(kind: &str) -> bool {
    matches!(kind, "" | "tv" | "web" | "ova")
}

/// 没有 Bangumi 对应条目时用负的 AniList media ID 占位，仍然展示本周
/// 放送记录；QML 遇到负 ID 时改为搜索作品名，不进入 Bangumi 详情页。
fn anilist_only_subject_id(media_id: i64) -> Option<i32> {
    let id = i32::try_from(media_id).ok()?;
    (id > 0).then_some(-id)
}

fn media_platform(format: Option<&str>) -> &'static str {
    match format {
        Some("TV" | "TV_SHORT") => "TV",
        Some("ONA") => "WEB",
        Some("OVA") => "OVA",
        Some("MOVIE") => "剧场版",
        Some("MUSIC") => "音乐",
        _ => "",
    }
}

fn catalog_platform(kind: &str) -> &'static str {
    match kind {
        "tv" => "TV",
        "web" => "WEB",
        "ova" => "OVA",
        _ => "",
    }
}

fn calendar_subject_from_anilist(
    subject_id: i32,
    media: &MediaCandidate,
    title_zh: &str,
) -> CalendarSubject {
    let preferred = media.preferred_title().trim();
    let translated = title_zh.trim();
    let title = if translated.is_empty() {
        preferred
    } else {
        translated
    };
    let original = if preferred.is_empty() {
        title
    } else {
        preferred
    };
    let (large, medium) = media.cover_urls();
    CalendarSubject {
        id: subject_id,
        subject_type: 2,
        name: original.to_owned(),
        name_cn: title.to_owned(),
        air_date: media.start_date.date_text(),
        eps: media.episodes.unwrap_or(0),
        platform: media_platform(media.format.as_deref()).to_owned(),
        images: Images {
            large,
            common: medium.clone(),
            medium,
            ..Images::default()
        },
        rating: Rating {
            score: f64::from(media.average_score.unwrap_or_default()) / 10.0,
            ..Rating::default()
        },
        nsfw: media.is_adult.unwrap_or(false),
    }
}

fn calendar_subject_from_catalog(subject_id: i32, entry: &BangumiSchedule) -> CalendarSubject {
    let original = entry.title.trim();
    let translated = entry.title_zh.trim();
    let title = if !translated.is_empty() {
        translated
    } else {
        original
    };
    let anchor = entry
        .begin
        .or_else(|| (entry.start > 0).then_some(entry.start))
        .unwrap_or_default();
    CalendarSubject {
        id: subject_id,
        subject_type: 2,
        name: if original.is_empty() {
            title.to_owned()
        } else {
            original.to_owned()
        },
        name_cn: title.to_owned(),
        air_date: local_date_from_unix(anchor),
        eps: 0,
        platform: catalog_platform(&entry.kind).to_owned(),
        images: Images::default(),
        rating: Rating::default(),
        nsfw: false,
    }
}

fn calendar_airtime_requests(days: &[CalendarDay]) -> Vec<WeekAirtimeRequest> {
    let mut requests = Vec::new();
    for day in days {
        for item in &day.items {
            if item.name.trim().is_empty() {
                continue;
            }
            let year = item
                .air_date
                .get(0..4)
                .and_then(|value| value.parse::<i32>().ok());
            requests.push(WeekAirtimeRequest {
                weekday: day.weekday.id,
                request: AirtimeRequest {
                    subject_id: item.id,
                    title: item.name.clone(),
                    year,
                    episodes: item.eps,
                },
            });
        }
    }
    requests
}

fn schedule_days(days: &[CalendarDay], airtimes: &HashMap<i32, WeekAirtime>) -> Vec<ScheduleDay> {
    let mut days = days.iter().collect::<Vec<_>>();
    days.sort_by_key(|day| day.weekday.id);
    days.into_iter()
        .map(|day| {
            let mut items = day.items.iter().map(SubjectCard::from).collect::<Vec<_>>();
            for item in &mut items {
                if let Some(airtime) = airtimes.get(&item.id) {
                    item.air_at = Some(airtime.air_at);
                    item.air_episode = airtime.episode;
                    item.air_this_week = airtime.air_this_week;
                }
            }
            ScheduleDay {
                weekday: day.weekday.clone(),
                items,
            }
        })
        .collect()
}

fn set_explore_section(feed: &mut ExploreFeed, section: ExploreSection, items: Vec<SubjectCard>) {
    match section {
        ExploreSection::Recent => feed.recent = items,
        ExploreSection::SeasonTop => feed.season_top = items,
        ExploreSection::RecentFinished => feed.recent_finished = items,
    }
}

fn explore_feed_is_empty(feed: &ExploreFeed) -> bool {
    feed.recent.is_empty() && feed.season_top.is_empty() && feed.recent_finished.is_empty()
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn local_today() -> Option<String> {
    local_date_days_ago(0)
}

fn local_date_days_ago(days: i64) -> Option<String> {
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    let shifted = now - days * 24 * 60 * 60;
    let mut value = std::mem::MaybeUninit::<libc::tm>::uninit();
    let result = unsafe { libc::localtime_r(&shifted, value.as_mut_ptr()) };
    if result.is_null() {
        return None;
    }
    let value = unsafe { value.assume_init() };
    Some(format!(
        "{:04}-{:02}-{:02}",
        value.tm_year + 1900,
        value.tm_mon + 1,
        value.tm_mday
    ))
}

fn updated_recently(updated_at: &str, cutoff: &str) -> bool {
    updated_at
        .get(0..10)
        .is_some_and(|date| !date.is_empty() && date >= cutoff)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::{SystemTime, UNIX_EPOCH};

    use httpmock::prelude::*;

    use super::{group_pending_watches, local_date_days_ago, Event, PendingWatchOutcome, Worker};
    use crate::bangumi::api::{BangumiClient, BrowseQuery};
    use crate::bangumi::auth::{SessionManager, StoredSession};
    use crate::bangumi::cache::Cache;
    use crate::bangumi::model::{today_local_date, CalendarDay, CalendarSubject, Weekday};
    use crate::bangumi::schedule_catalog::BangumiSchedule;
    use crate::bangumi::snapshot::{ExploreSection, PendingEpisodeWatch, SnapshotStore};
    use crate::bangumi::thumbnails::ThumbnailResolver;
    use crate::secret::MemoryStore;

    #[test]
    fn local_date_days_ago_formats_iso_date() {
        let today = local_date_days_ago(0).expect("today");
        assert_eq!(today.len(), 10);
        assert_eq!(today.as_bytes()[4], b'-');
        assert_eq!(today.as_bytes()[7], b'-');
        assert!(local_date_days_ago(120).expect("past") < today);
    }

    #[test]
    fn season_helpers_map_months_and_previous_quarter() {
        assert_eq!(super::season_for_date("2026-12-19"), Some((2026, 4)));
        assert_eq!(super::season_for_date("2026-01-05"), Some((2026, 1)));
        assert_eq!(super::season_for_date("2026-04-01"), Some((2026, 2)));
        assert_eq!(super::season_for_date("bad"), None);
        assert_eq!(super::previous_season(2026, 1), (2025, 4));
        assert_eq!(super::previous_season(2026, 4), (2026, 3));
    }

    #[test]
    fn discover_week_days_keeps_only_active_calendar_fallbacks() {
        let today = today_local_date();
        let old_date = local_date_days_ago(60).expect("old date");
        let days = vec![CalendarDay {
            weekday: Weekday {
                id: 2,
                ..Weekday::default()
            },
            items: vec![
                CalendarSubject {
                    id: 101,
                    name: "仍在播".to_owned(),
                    air_date: today,
                    eps: 12,
                    ..CalendarSubject::default()
                },
                CalendarSubject {
                    id: 102,
                    name: "已完结".to_owned(),
                    air_date: old_date.clone(),
                    eps: 1,
                    ..CalendarSubject::default()
                },
                CalendarSubject {
                    id: 103,
                    name: "话数未知的旧条目".to_owned(),
                    air_date: old_date,
                    eps: 0,
                    ..CalendarSubject::default()
                },
            ],
        }];

        let discovered = super::discover_week_days(
            &days,
            &[],
            &std::collections::HashMap::new(),
            None,
            0,
            7 * 24 * 60 * 60,
        );
        let ids = discovered
            .iter()
            .flat_map(|day| day.items.iter())
            .map(|item| item.id)
            .collect::<Vec<_>>();

        assert_eq!(ids, vec![101]);
        assert_eq!(discovered[1].weekday.id, 2);
    }

    #[test]
    fn discover_week_days_keeps_catalog_premiere_within_week() {
        let week_start = 1_800_000_000_i64;
        let week_end = week_start + 7 * 24 * 60 * 60;
        let start = week_start + 2 * 24 * 60 * 60;
        let catalog = std::collections::HashMap::from([(
            201,
            BangumiSchedule {
                begin: Some(start),
                start,
                period_secs: 7 * 24 * 60 * 60,
                kind: "tv".to_owned(),
                title: "本周新番".to_owned(),
                ..BangumiSchedule::default()
            },
        )]);

        let discovered = super::discover_week_days(&[], &[], &catalog, None, week_start, week_end);
        let ids = discovered
            .iter()
            .flat_map(|day| day.items.iter())
            .map(|item| item.id)
            .collect::<Vec<_>>();

        assert_eq!(ids, vec![201]);
    }

    #[test]
    fn discover_week_days_skips_next_week_premieres() {
        let week_start = 1_800_000_000_i64;
        let week_end = week_start + 7 * 24 * 60 * 60;
        let start = week_end + 2 * 24 * 60 * 60;
        let catalog = std::collections::HashMap::from([(
            201,
            BangumiSchedule {
                begin: Some(start),
                start,
                period_secs: 7 * 24 * 60 * 60,
                kind: "tv".to_owned(),
                title: "下周新番".to_owned(),
                ..BangumiSchedule::default()
            },
        )]);

        let discovered = super::discover_week_days(&[], &[], &catalog, None, week_start, week_end);
        let ids = discovered
            .iter()
            .flat_map(|day| day.items.iter())
            .map(|item| item.id)
            .collect::<Vec<_>>();

        assert!(ids.is_empty());
    }

    #[test]
    fn discover_week_days_ignores_nodes_before_catalog_premiere() {
        let week_start = 1_800_000_000_i64;
        let week_end = week_start + 7 * 24 * 60 * 60;
        let premiere = week_start + 2 * 24 * 60 * 60;
        let catalog = std::collections::HashMap::from([(
            201,
            BangumiSchedule {
                begin: Some(premiere),
                start: premiere,
                period_secs: 7 * 24 * 60 * 60,
                anilist_id: Some(42),
                kind: "tv".to_owned(),
                title: "提前节点".to_owned(),
                ..BangumiSchedule::default()
            },
        )]);
        let nodes = vec![super::WeeklyAiringNode {
            episode: 1,
            airing_at: week_start + 12 * 60 * 60,
            media_id: 42,
            media: super::MediaCandidate {
                id: 42,
                format: Some("TV".to_owned()),
                ..super::MediaCandidate::default()
            },
        }];

        let discovered =
            super::discover_week_days(&[], &nodes, &catalog, None, week_start, week_end);
        let items = discovered
            .iter()
            .flat_map(|day| day.items.iter())
            .collect::<Vec<_>>();

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, 201);
        let premiere_day = crate::bangumi::airtime::local_weekday(premiere);
        let day = discovered
            .iter()
            .find(|day| day.weekday.id == premiere_day)
            .expect("premiere day");
        assert_eq!(day.items.len(), 1);
        assert_eq!(day.items[0].id, 201);
    }

    #[test]
    fn discover_week_days_includes_anilist_only_media() {
        let week_start = 1_800_000_000_i64;
        let week_end = week_start + 7 * 24 * 60 * 60;
        let airing_at = week_start + 36 * 60 * 60;
        let nodes = vec![super::WeeklyAiringNode {
            episode: 5,
            airing_at,
            media_id: 42,
            media: super::MediaCandidate {
                id: 42,
                title: crate::bangumi::airtime::MediaTitle {
                    native: Some("AniList 限定番".to_owned()),
                    ..Default::default()
                },
                episodes: Some(12),
                format: Some("ONA".to_owned()),
                ..super::MediaCandidate::default()
            },
        }];

        let discovered = super::discover_week_days(
            &[],
            &nodes,
            &std::collections::HashMap::new(),
            None,
            week_start,
            week_end,
        );
        let items = discovered
            .iter()
            .flat_map(|day| day.items.iter())
            .collect::<Vec<_>>();

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, -42);
        assert_eq!(items[0].name, "AniList 限定番");
        assert_eq!(items[0].name_cn, "AniList 限定番");
        assert_eq!(items[0].eps, 12);
        assert_eq!(items[0].platform, "WEB");
    }

    #[test]
    fn calendar_fallback_keeps_finale_from_earlier_this_week() {
        let subject = CalendarSubject {
            id: 301,
            name: "本周完结".to_owned(),
            air_date: "2026-10-07".to_owned(),
            eps: 13,
            ..CalendarSubject::default()
        };

        assert!(super::calendar_subject_is_active_in_week(
            &subject,
            "2027-01-01",
            "2026-12-28",
            "2027-01-03",
        ));
        assert!(!super::calendar_subject_is_active_in_week(
            &subject,
            "2027-01-01",
            "2027-01-04",
            "2027-01-10",
        ));
    }

    #[test]
    fn explore_reuses_fresh_cache_without_new_requests() {
        let server = MockServer::start();
        let trending = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/trending/subjects")
                .query_param("limit", "40");
            then.status(200).json_body(serde_json::json!({
                "total": 0,
                "data": []
            }));
        });
        let season_top = server.mock(|when, then| {
            when.method(POST)
                .path("/v0/search/subjects")
                .query_param("limit", "24")
                .json_body_includes(r#"{"sort":"score"}"#);
            then.status(200).json_body(serde_json::json!({
                "total": 0,
                "data": []
            }));
        });
        let recent_finished = server.mock(|when, then| {
            when.method(POST)
                .path("/v0/search/subjects")
                .query_param("limit", "30")
                .json_body_includes(r#"{"sort":"heat"}"#);
            then.status(200).json_body(serde_json::json!({
                "total": 0,
                "data": []
            }));
        });
        let calendar = server.mock(|when, then| {
            when.method(GET).path("/p1/calendar");
            then.status(200).json_body(serde_json::json!({}));
        });
        let (mut worker, events) = replay_worker(&server);

        worker.explore(1, vec![ExploreSection::Recent]);
        assert_eq!(trending.calls(), 1);
        assert_eq!(season_top.calls(), 0);
        assert_eq!(recent_finished.calls(), 0);
        assert_eq!(calendar.calls(), 0);
        assert_eq!(events.lock().expect("events").len(), 1);

        worker.explore(2, vec![ExploreSection::Recent]);
        assert_eq!(trending.calls(), 1);
        assert_eq!(events.lock().expect("events").len(), 2);

        worker.explore(3, vec![ExploreSection::SeasonTop]);
        assert_eq!(season_top.calls(), 1);
        assert_eq!(recent_finished.calls(), 0);
        assert_eq!(calendar.calls(), 0);
        assert_eq!(events.lock().expect("events").len(), 3);

        worker.explore(4, vec![ExploreSection::SeasonTop]);
        assert_eq!(season_top.calls(), 1);
        assert_eq!(events.lock().expect("events").len(), 4);

        worker.explore(5, vec![ExploreSection::RecentFinished]);
        assert_eq!(recent_finished.calls(), 1);
        assert_eq!(calendar.calls(), 1);
        assert_eq!(events.lock().expect("events").len(), 5);

        worker.explore(6, vec![ExploreSection::RecentFinished]);
        assert_eq!(recent_finished.calls(), 1);
        assert_eq!(calendar.calls(), 1);
        assert_eq!(events.lock().expect("events").len(), 6);
    }

    #[test]
    fn explore_builds_recent_and_section_feeds() {
        let server = MockServer::start();
        let today = local_date_days_ago(0).expect("today");
        let recent_info = format!(
            "12话 / {}年{}月{}日 / 作者",
            &today[..4],
            &today[5..7],
            &today[8..]
        );
        let trending = server.mock(|when, then| {
            when.method(GET).path("/p1/trending/subjects");
            then.status(200).json_body(serde_json::json!({
                "total": 1,
                "data": [{
                    "subject": {
                        "id": 100,
                        "type": 2,
                        "name": "Recent",
                        "nameCN": "近期热门",
                        "info": recent_info
                    },
                    "count": 100
                }]
            }));
        });
        let season_top = server.mock(|when, then| {
            when.method(POST)
                .path("/v0/search/subjects")
                .query_param("limit", "24")
                .json_body_includes(r#"{"sort":"score"}"#);
            then.status(200).json_body(serde_json::json!({
                "total": 1,
                "data": [{
                    "id": 300,
                    "type": 2,
                    "name": "Season Top",
                    "name_cn": "本季高分",
                    "date": "2026-10-05",
                    "platform": "TV",
                    "eps": 12,
                    "images": {"common": "https://example.invalid/season.jpg"},
                    "rating": {"score": 8.6, "rank": 100, "total": 1000}
                }]
            }));
        });
        let recent_finished = server.mock(|when, then| {
            when.method(POST)
                .path("/v0/search/subjects")
                .query_param("limit", "30")
                .json_body_includes(r#"{"sort":"heat"}"#);
            then.status(200).json_body(serde_json::json!({
                "total": 2,
                "data": [
                    {
                        "id": 400,
                        "type": 2,
                        "name": "Still Airing",
                        "name_cn": "仍在放送",
                        "date": "2026-07-05",
                        "platform": "TV",
                        "eps": 24
                    },
                    {
                        "id": 401,
                        "type": 2,
                        "name": "Finished",
                        "name_cn": "最近完结",
                        "date": "2026-07-08",
                        "platform": "TV",
                        "eps": 12
                    }
                ]
            }));
        });
        let calendar = server.mock(|when, then| {
            when.method(GET).path("/p1/calendar");
            then.status(200).json_body(serde_json::json!({
                "1": [{
                    "subject": {
                        "id": 400,
                        "type": 2,
                        "name": "Still Airing",
                        "nameCN": "仍在放送",
                        "info": "24话 / 2026年7月5日"
                    }
                }]
            }));
        });
        let (mut worker, events) = replay_worker(&server);

        worker.explore(
            1,
            vec![
                ExploreSection::Recent,
                ExploreSection::SeasonTop,
                ExploreSection::RecentFinished,
            ],
        );

        trending.assert();
        season_top.assert();
        recent_finished.assert();
        calendar.assert();
        let mut events = events.lock().expect("events");
        assert_eq!(events.len(), 1);
        match events.pop().expect("explore event") {
            Event::Explore {
                recent,
                season_top,
                recent_finished,
                error,
                ..
            } => {
                assert_eq!(error, None);
                assert_eq!(recent.len(), 1);
                assert_eq!(recent[0].id, 100);
                assert_eq!(season_top.len(), 1);
                assert_eq!(season_top[0].id, 300);
                assert_eq!(season_top[0].platform, "TV");
                assert_eq!(recent_finished.len(), 1);
                assert_eq!(recent_finished[0].id, 401);
            }
            _ => panic!("unexpected event"),
        }
    }

    #[test]
    fn calendar_emits_week_cards_and_reuses_cache() {
        let server = MockServer::start();
        let info = format!("12话 / {} / 作者", today_local_date());
        let body = serde_json::json!({
            "5": [{
                "subject": {
                    "id": 400,
                    "type": 2,
                    "name": "例のアニメ",
                    "nameCN": "示例动画",
                    "info": info,
                    "platform": {"type": "TV"},
                    "images": {"common": "https://example.invalid/cal.jpg"},
                    "rating": {"total": 42, "score": 7.8, "rank": 30}
                }
            }]
        });
        let calendar = server.mock(move |when, then| {
            when.method(GET).path("/p1/calendar");
            then.status(200).json_body(body);
        });
        let (mut worker, events) = replay_worker(&server);

        worker.calendar(1, false);
        assert_eq!(calendar.calls(), 1);
        let mut list = events.lock().expect("events");
        let first = list.pop().expect("calendar event");
        assert!(list.is_empty());
        drop(list);
        match first {
            Event::Calendar {
                generation,
                days,
                error,
                final_event,
            } => {
                assert_eq!(generation, 1);
                assert_eq!(error, None);
                assert!(final_event);
                let days = days.expect("days");
                assert_eq!(days.len(), 7);
                let day = days.iter().find(|day| day.weekday.id == 5).expect("friday");
                let item = &day.items[0];
                assert_eq!(item.id, 400);
                assert_eq!(item.title, "示例动画");
                assert_eq!(item.eps, 12);
                assert_eq!(item.platform, "TV");
                assert_eq!(item.score, 7.8);
                assert_eq!(item.rank, 30);
            }
            _ => panic!("unexpected event"),
        }

        worker.calendar(2, false);
        assert_eq!(calendar.calls(), 1);
        let list = events.lock().expect("events");
        assert_eq!(list.len(), 1);
        match &list[0] {
            Event::Calendar {
                generation,
                days,
                final_event,
                ..
            } => {
                assert_eq!(*generation, 2);
                assert!(*final_event);
                let days = days.as_ref().expect("days");
                assert_eq!(days.len(), 7);
                assert!(days
                    .iter()
                    .any(|day| day.weekday.id == 5 && !day.items.is_empty()));
            }
            _ => panic!("unexpected event"),
        }
        drop(list);
        events.lock().expect("events").clear();

        worker.calendar(3, true);
        assert_eq!(calendar.calls(), 2);
        let list = events.lock().expect("events");
        assert_eq!(list.len(), 2);
        assert!(list.iter().any(|event| matches!(
            event,
            Event::Calendar {
                generation: 3,
                final_event: false,
                ..
            }
        )));
        match list.last().expect("calendar final event") {
            Event::Calendar {
                generation,
                days,
                error,
                final_event,
            } => {
                assert_eq!(*generation, 3);
                assert!(error.is_none());
                assert!(*final_event);
                let days = days.as_ref().expect("days");
                assert_eq!(days.len(), 7);
                assert!(days
                    .iter()
                    .any(|day| day.weekday.id == 5 && !day.items.is_empty()));
            }
            _ => panic!("unexpected event"),
        }
    }

    #[test]
    fn calendar_reports_error_when_unavailable_without_cache() {
        let server = MockServer::start();
        let calendar = server.mock(|when, then| {
            when.method(GET).path("/p1/calendar");
            then.status(429)
                .json_body(serde_json::json!({"title": "Too Many Requests"}));
        });
        let (mut worker, events) = replay_worker(&server);

        worker.calendar(1, false);

        calendar.assert();
        let list = events.lock().expect("events");
        assert_eq!(list.len(), 1);
        match &list[0] {
            Event::Calendar {
                generation,
                days,
                error,
                final_event,
            } => {
                assert_eq!(*generation, 1);
                assert!(days.is_none());
                assert!(error.is_some());
                assert!(*final_event);
            }
            _ => panic!("unexpected event"),
        }
    }

    #[test]
    fn browse_emits_filtered_page() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(POST)
                .path("/v0/search/subjects")
                .query_param("limit", "24")
                .query_param("offset", "24")
                .json_body(serde_json::json!({
                    "keyword": "",
                    "sort": "heat",
                    "filter": {
                        "type": [2],
                        "meta_tags": ["日本", "TV"],
                        "tag": ["科幻"],
                        "air_date": [">=2026-10-01", "<2027-01-01"]
                    }
                }));
            then.status(200).json_body(serde_json::json!({
                "total": 77,
                "limit": 24,
                "offset": 24,
                "data": [{
                    "id": 390200,
                    "type": 2,
                    "name": "例のアニメ",
                    "name_cn": "示例动画",
                    "summary": "简介",
                    "date": "2026-10-05",
                    "images": {"common": "https://example.invalid/cover.jpg"},
                    "eps": 12,
                    "rating": {"rank": 210, "total": 10052, "score": 8.0}
                }]
            }));
        });
        let (mut worker, events) = replay_worker(&server);

        worker.browse(
            BrowseQuery {
                region: "日本".to_owned(),
                kind: "TV".to_owned(),
                tag: "科幻".to_owned(),
                year_from: 2026,
                year_to: 2026,
                season: 4,
                sort: "heat".to_owned(),
            },
            24,
            1,
        );

        mock.assert();
        let mut events = events.lock().expect("events");
        assert_eq!(events.len(), 1);
        match events.pop().expect("browse event") {
            Event::Browse {
                offset,
                data,
                total,
                error,
                ..
            } => {
                assert_eq!(offset, 24);
                assert_eq!(total, 77);
                assert_eq!(error, None);
                let data = data.expect("browse data");
                assert_eq!(data.len(), 1);
                assert_eq!(data[0].id, 390200);
                assert_eq!(data[0].title, "示例动画");
            }
            _ => panic!("unexpected event"),
        }
    }

    fn pending(subject_id: i32, episode_id: i32, watched: bool) -> PendingEpisodeWatch {
        PendingEpisodeWatch {
            username: "tester".to_owned(),
            subject_id,
            episode_id,
            watched,
            previous: 0,
            is_main: true,
            episode_type: 0,
            ensure_collection: false,
        }
    }

    #[test]
    fn pending_watches_group_by_subject_and_target_state() {
        let items = vec![
            pending(42, 1, true),
            pending(42, 2, true),
            pending(42, 3, false),
            pending(43, 1, true),
        ];
        let groups = group_pending_watches(&items);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].0, (42, true));
        assert_eq!(groups[0].1, vec![0, 1]);
        assert_eq!(groups[1].0, (42, false));
        assert_eq!(groups[1].1, vec![2]);
        assert_eq!(groups[2].0, (43, true));
        assert_eq!(groups[2].1, vec![3]);
    }

    fn stored_session() -> String {
        let expires_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_secs() as i64
            + 3600;
        serde_json::to_string(&StoredSession {
            version: 1,
            kind: "token".to_owned(),
            access_token: "token".to_owned(),
            refresh_token: None,
            expires_at: Some(expires_at),
            user_id: Some(1),
            username: "tester".to_owned(),
            nickname: "Tester".to_owned(),
            avatar: String::new(),
        })
        .expect("session json")
    }

    fn replay_worker(server: &MockServer) -> (Worker, Arc<Mutex<Vec<Event>>>) {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = Cache::at(dir.path());
        let events = Arc::new(Mutex::new(Vec::new()));
        let worker = Worker {
            api: BangumiClient::for_test(server.base_url()),
            airtime: crate::bangumi::airtime::AirtimeResolver::disabled(),
            thumbs: ThumbnailResolver::disabled(),
            sessions: SessionManager::with_store(Box::new(MemoryStore::with_secret(
                &stored_session(),
            ))),
            cache: Cache::at(dir.path()),
            snapshot: SnapshotStore::at(cache),
            events: Arc::clone(&events),
        };
        (worker, events)
    }

    fn mock_me(server: &MockServer) -> httpmock::Mock<'_> {
        server.mock(|when, then| {
            when.method(GET).path("/p1/me");
            then.status(200).json_body(serde_json::json!({
                "id": 1,
                "username": "tester",
                "nickname": "Tester",
                "avatar": {},
                "sign": ""
            }));
        })
    }

    #[test]
    fn subject_extras_uses_auth_and_failure_stays_silent() {
        let server = MockServer::start();
        let me = mock_me(&server);
        let characters = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/subjects/12/characters")
                .query_param("limit", "100")
                .query_param("offset", "0")
                .header("authorization", "Bearer token");
            then.status(200).json_body(serde_json::json!({
                "total": 1,
                "data": [{
                    "character": {
                        "id": 7,
                        "name": "Alice",
                        "nameCN": "爱丽丝",
                        "role": 1,
                        "images": {"medium": "https://example.invalid/alice.jpg"}
                    },
                    "casts": [{"relation": 0, "person": {"name": "Aoi", "nameCN": "葵"}}],
                    "type": 1,
                    "order": 0
                }]
            }));
        });
        let relations = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/subjects/12/relations")
                .query_param("limit", "50")
                .query_param("type", "2")
                .header("authorization", "Bearer token");
            then.status(403)
                .json_body(serde_json::json!({"error": "forbidden"}));
        });
        let recs = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/subjects/12/recs")
                .query_param("limit", "10")
                .header("authorization", "Bearer token");
            then.status(200).json_body(serde_json::json!({
                "total": 1,
                "data": [{
                    "subject": {
                        "id": 10,
                        "type": 2,
                        "name": "Similar",
                        "nameCN": "相似",
                        "images": {"common": "https://example.invalid/sim.jpg"},
                        "info": "12话 / 2023-04-02",
                        "rating": {"score": 7.5, "rank": 10, "total": 100}
                    },
                    "sim": 9,
                    "count": 0
                }]
            }));
        });
        let (mut worker, events) = replay_worker(&server);
        worker.restore_session();
        me.assert();
        events.lock().expect("events").clear();

        worker.subject_extras(12, 7);
        characters.assert();
        relations.assert();
        recs.assert();

        let events = events.lock().expect("events");
        assert_eq!(events.len(), 1);
        match &events[0] {
            Event::SubjectExtras {
                generation,
                id,
                characters,
                characters_total,
                relations,
                recs,
                final_event,
            } => {
                assert_eq!(*generation, 7);
                assert_eq!(*id, 12);
                assert_eq!(characters.as_ref().map(Vec::len), Some(1));
                assert_eq!(*characters_total, 1);
                assert!(relations.is_none());
                assert_eq!(recs.as_ref().map(Vec::len), Some(1));
                assert_eq!(recs.as_ref().map(|items| items[0].sim), Some(90));
                assert!(*final_event);
            }
            _ => panic!("expected SubjectExtras event"),
        }
    }

    #[test]
    fn subject_extras_skips_network_without_session() {
        let server = MockServer::start();
        let characters = server.mock(|when, then| {
            when.method(GET).path("/p1/subjects/12/characters");
            then.status(200).json_body(serde_json::json!({}));
        });
        let (mut worker, events) = replay_worker(&server);
        worker.subject_extras(12, 3);
        assert_eq!(characters.calls(), 0);
        let events = events.lock().expect("events");
        assert_eq!(events.len(), 1);
        match &events[0] {
            Event::SubjectExtras {
                generation,
                id,
                characters,
                characters_total,
                relations,
                recs,
                final_event,
            } => {
                assert_eq!(*generation, 3);
                assert_eq!(*id, 12);
                assert!(characters.is_none());
                assert_eq!(*characters_total, 0);
                assert!(relations.is_none());
                assert!(recs.is_none());
                assert!(*final_event);
            }
            _ => panic!("expected SubjectExtras event"),
        }
    }

    #[test]
    #[allow(clippy::approx_constant)]
    fn subject_refetches_cached_detail_when_rating_counts_missing() {
        let server = MockServer::start();
        let fresh = server.mock(|when, then| {
            when.method(GET).path("/p1/subjects/630160");
            then.status(200).json_body(serde_json::json!({
                "id": 630160,
                "type": 2,
                "name": "ダークサモナーとデキている",
                "nameCN": "黑暗召唤师在地下恋爱中",
                "rating": {
                    "rank": 6369,
                    "total": 620,
                    "score": 6.28,
                    "count": [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
                }
            }));
        });
        let dir = tempfile::tempdir().expect("tempdir");
        let old = serde_json::json!({
            "version": 1,
            "cached_at": crate::store::now_secs(),
            "data": {
                "id": 630160,
                "type": 2,
                "name": "ダークサモナーとデキている",
                "name_cn": "黑暗召唤师在地下恋爱中",
                "rating": {"rank": 6369, "total": 620, "score": 6.28}
            }
        });
        std::fs::write(
            dir.path().join("subject-630160.json"),
            serde_json::to_vec(&old).expect("old cache json"),
        )
        .expect("seed old cache");
        let cache = Cache::at(dir.path());
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut worker = Worker {
            api: BangumiClient::for_test(server.base_url()),
            airtime: crate::bangumi::airtime::AirtimeResolver::disabled(),
            thumbs: ThumbnailResolver::disabled(),
            sessions: SessionManager::with_store(Box::new(MemoryStore::with_secret(
                &stored_session(),
            ))),
            cache: Cache::at(dir.path()),
            snapshot: SnapshotStore::at(cache),
            events: Arc::clone(&events),
        };

        worker.subject(630160, 9);
        fresh.assert();
        assert_eq!(fresh.calls(), 1);
        {
            let events = events.lock().expect("events");
            assert_eq!(events.len(), 2);
            match &events[0] {
                Event::Subject {
                    cached,
                    final_event,
                    view,
                    ..
                } => {
                    assert!(*cached);
                    assert!(!*final_event);
                    let view = view.as_ref().expect("cached view");
                    assert_eq!(view.rating_counts.iter().sum::<i32>(), 0);
                }
                _ => panic!("expected cached subject event"),
            }
            match &events[1] {
                Event::Subject {
                    cached,
                    final_event,
                    view,
                    ..
                } => {
                    assert!(!*cached);
                    assert!(*final_event);
                    let view = view.as_ref().expect("fresh view");
                    assert_eq!(view.rating_counts, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
                }
                _ => panic!("expected fresh subject event"),
            }
        }

        // 新写入的缓存带回 count 后，下一次应直接命中新鲜缓存而不再请求。
        worker.subject(630160, 10);
        assert_eq!(fresh.calls(), 1);
        let events = events.lock().expect("events");
        assert_eq!(events.len(), 3);
        match &events[2] {
            Event::Subject {
                cached,
                final_event,
                view,
                ..
            } => {
                assert!(*cached);
                assert!(*final_event);
                let view = view.as_ref().expect("refreshed cache view");
                assert_eq!(view.rating_counts, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
            }
            _ => panic!("expected cached subject event"),
        }
    }

    #[test]
    fn replay_writes_grouped_episodes_in_sequence() {
        let server = MockServer::start();
        let me = mock_me(&server);
        let first = server.mock(|when, then| {
            when.method(PATCH)
                .path("/p1/collections/episodes/1")
                .header("authorization", "Bearer token")
                .json_body(serde_json::json!({"type": 2}));
            then.status(204);
        });
        let second = server.mock(|when, then| {
            when.method(PATCH)
                .path("/p1/collections/episodes/2")
                .header("authorization", "Bearer token")
                .json_body(serde_json::json!({"type": 2}));
            then.status(204);
        });
        let (mut worker, events) = replay_worker(&server);

        worker.replay_episode_watches(vec![pending(42, 1, true), pending(42, 2, true)]);

        me.assert();
        first.assert();
        second.assert();
        let events = events.lock().expect("events");
        let synced = events
            .iter()
            .find_map(|event| match event {
                Event::PendingWatchesSynced { results, .. } => Some(results),
                _ => None,
            })
            .expect("replay event");
        assert_eq!(synced.len(), 2);
        assert!(synced
            .iter()
            .all(|result| result.outcome == PendingWatchOutcome::Synced));
    }

    #[test]
    fn replay_rejects_missing_episode_without_retrying() {
        let server = MockServer::start();
        let me = mock_me(&server);
        let patch = server.mock(|when, then| {
            when.method(PATCH).path("/p1/collections/episodes/1");
            then.status(404)
                .json_body(serde_json::json!({"title": "Not Found"}));
        });
        let (mut worker, events) = replay_worker(&server);

        worker.replay_episode_watches(vec![pending(42, 1, true)]);

        me.assert();
        assert_eq!(patch.calls(), 1);
        let events = events.lock().expect("events");
        let synced = events
            .iter()
            .find_map(|event| match event {
                Event::PendingWatchesSynced { results, .. } => Some(results),
                _ => None,
            })
            .expect("replay event");
        assert_eq!(synced[0].outcome, PendingWatchOutcome::Rejected);
    }

    #[test]
    fn replay_leaves_transient_retries_to_the_queue_backoff() {
        let server = MockServer::start();
        let me = mock_me(&server);
        let patch = server.mock(|when, then| {
            when.method(PATCH).path("/p1/collections/episodes/1");
            then.status(503);
        });
        let (mut worker, events) = replay_worker(&server);

        worker.replay_episode_watches(vec![pending(42, 1, true)]);

        me.assert();
        assert_eq!(patch.calls(), 1);
        let events = events.lock().expect("events");
        let synced = events
            .iter()
            .find_map(|event| match event {
                Event::PendingWatchesSynced { results, .. } => Some(results),
                _ => None,
            })
            .expect("replay event");
        assert_eq!(synced[0].outcome, PendingWatchOutcome::Retry);
    }

    fn resolved_event(events: &Arc<Mutex<Vec<Event>>>) -> (bool, i32, bool, Option<String>) {
        let events = events.lock().expect("events");
        events
            .iter()
            .find_map(|event| match event {
                Event::ResolvedEpisodeWatch {
                    collected,
                    collection_type,
                    local_only,
                    error,
                    ..
                } => Some((*collected, *collection_type, *local_only, error.clone())),
                _ => None,
            })
            .expect("resolve event")
    }

    fn mock_subject(
        server: &MockServer,
        total_episodes: i32,
        collection_type: i32,
    ) -> httpmock::Mock<'_> {
        let interest = (collection_type > 0)
            .then(|| serde_json::json!({"type": collection_type, "epStatus": 3}));
        server.mock(|when, then| {
            when.method(GET)
                .path("/p1/subjects/42")
                .header("authorization", "Bearer token");
            then.status(200).json_body(serde_json::json!({
                "id": 42,
                "type": 2,
                "name": "Test",
                "nameCN": "",
                "summary": "",
                "eps": total_episodes,
                "interest": interest
            }));
        })
    }

    #[test]
    fn episode_states_reads_private_interest_and_episode_pages() {
        let server = MockServer::start();
        let me = mock_me(&server);
        let subject = mock_subject(&server, 12, 3);
        let first = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/subjects/42/episodes")
                .query_param("limit", "1000")
                .query_param("offset", "0");
            then.status(200).json_body(serde_json::json!({
                "total": 3,
                "data": [
                    {"id": 101, "subjectID": 42, "sort": 1, "collection": {"status": 2}},
                    {"id": 102, "subjectID": 42, "sort": 2, "collection": {"status": 0}}
                ]
            }));
        });
        let second = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/subjects/42/episodes")
                .query_param("limit", "1000")
                .query_param("offset", "2");
            then.status(200).json_body(serde_json::json!({
                "total": 3,
                "data": [
                    {"id": 103, "subjectID": 42, "sort": 3, "collection": {"status": 1}}
                ]
            }));
        });
        let (mut worker, events) = replay_worker(&server);

        worker.restore_session();
        worker.episode_states(42, 7);

        me.assert();
        subject.assert();
        first.assert();
        second.assert();
        let events = events.lock().expect("events");
        let state = events
            .iter()
            .find_map(|event| match event {
                Event::EpisodeStates {
                    states,
                    collected,
                    watched_total,
                    collection_type,
                    ..
                } => Some((states.clone(), *collected, *watched_total, *collection_type)),
                _ => None,
            })
            .expect("episode states");
        assert_eq!(state, (Some(vec![(101, 2), (103, 1)]), true, 3, 3));
    }

    #[test]
    fn resolve_leaves_uncollected_multi_episode_on_device() {
        let server = MockServer::start();
        let me = mock_me(&server);
        let subject = mock_subject(&server, 12, 0);
        let create = server.mock(|when, then| {
            when.method(PUT).path("/p1/collections/subjects/42");
            then.status(204);
        });
        let patch = server.mock(|when, then| {
            when.method(PATCH).path("/p1/collections/episodes/7");
            then.status(204);
        });
        let (mut worker, events) = replay_worker(&server);

        worker.restore_session();
        worker.resolve_episode_watch(42, 7, 0);

        me.assert();
        assert_eq!(subject.calls(), 2);
        assert_eq!(create.calls(), 0);
        assert_eq!(patch.calls(), 0);
        let (collected, collection_type, local_only, error) = resolved_event(&events);
        assert!(!collected);
        assert_eq!(collection_type, 0);
        assert!(local_only);
        assert!(error.is_none());
    }

    #[test]
    fn resolve_marks_uncollected_movie_as_watched() {
        let server = MockServer::start();
        let me = mock_me(&server);
        let subject = mock_subject(&server, 1, 0);
        let create = server.mock(|when, then| {
            when.method(PUT)
                .path("/p1/collections/subjects/42")
                .json_body(serde_json::json!({"type": 2}));
            then.status(204);
        });
        let patch = server.mock(|when, then| {
            when.method(PATCH)
                .path("/p1/collections/episodes/7")
                .json_body(serde_json::json!({"type": 2}));
            then.status(204);
        });
        let (mut worker, events) = replay_worker(&server);

        worker.restore_session();
        worker.resolve_episode_watch(42, 7, 0);

        me.assert();
        assert_eq!(subject.calls(), 2);
        create.assert();
        patch.assert();
        let (collected, collection_type, local_only, error) = resolved_event(&events);
        assert!(collected);
        assert_eq!(collection_type, 2);
        assert!(!local_only);
        assert!(error.is_none());
    }

    #[test]
    fn resolve_keeps_existing_collection_type() {
        let server = MockServer::start();
        let me = mock_me(&server);
        let collection = mock_subject(&server, 12, 5);
        let create = server.mock(|when, then| {
            when.method(PUT).path("/p1/collections/subjects/42");
            then.status(204);
        });
        let patch = server.mock(|when, then| {
            when.method(PATCH).path("/p1/collections/episodes/7");
            then.status(204);
        });
        let (mut worker, events) = replay_worker(&server);

        worker.restore_session();
        worker.resolve_episode_watch(42, 7, 0);

        me.assert();
        collection.assert();
        assert_eq!(create.calls(), 0);
        patch.assert();
        let (collected, collection_type, local_only, error) = resolved_event(&events);
        assert!(!collected);
        assert_eq!(collection_type, 5);
        assert!(!local_only);
        assert!(error.is_none());
    }

    #[test]
    fn resolve_keeps_special_episode_local() {
        let server = MockServer::start();
        let me = mock_me(&server);
        let subject = mock_subject(&server, 12, 0);
        let patch = server.mock(|when, then| {
            when.method(PATCH).path("/p1/collections/episodes/1");
            then.status(204);
        });
        let (mut worker, events) = replay_worker(&server);

        worker.restore_session();
        worker.resolve_episode_watch(42, 7, 1);

        me.assert();
        subject.assert();
        assert_eq!(patch.calls(), 0);
        let (_, _, local_only, error) = resolved_event(&events);
        assert!(local_only);
        assert!(error.is_none());
    }

    #[test]
    fn replay_moves_uncollected_multi_episode_to_local() {
        let server = MockServer::start();
        let me = mock_me(&server);
        let subject = mock_subject(&server, 12, 0);
        let create = server.mock(|when, then| {
            when.method(PUT).path("/p1/collections/subjects/42");
            then.status(204);
        });
        let patch = server.mock(|when, then| {
            when.method(PATCH).path("/p1/collections/episodes/1");
            then.status(204);
        });
        let (mut worker, events) = replay_worker(&server);
        let mut item = pending(42, 1, true);
        item.ensure_collection = true;

        worker.replay_episode_watches(vec![item]);

        me.assert();
        assert_eq!(subject.calls(), 2);
        assert_eq!(create.calls(), 0);
        assert_eq!(patch.calls(), 0);
        let events = events.lock().expect("events");
        let results = events
            .iter()
            .find_map(|event| match event {
                Event::PendingWatchesSynced { results, .. } => Some(results),
                _ => None,
            })
            .expect("replay event");
        assert_eq!(results[0].outcome, PendingWatchOutcome::LocalOnly);
    }

    #[test]
    fn replay_marks_uncollected_movie_as_watched() {
        let server = MockServer::start();
        let me = mock_me(&server);
        let subject = mock_subject(&server, 1, 0);
        let create = server.mock(|when, then| {
            when.method(PUT)
                .path("/p1/collections/subjects/42")
                .json_body(serde_json::json!({"type": 2}));
            then.status(204);
        });
        let patch = server.mock(|when, then| {
            when.method(PATCH).path("/p1/collections/episodes/1");
            then.status(204);
        });
        let (mut worker, events) = replay_worker(&server);
        let mut item = pending(42, 1, true);
        item.ensure_collection = true;

        worker.replay_episode_watches(vec![item]);

        me.assert();
        assert_eq!(subject.calls(), 2);
        create.assert();
        patch.assert();
        let events = events.lock().expect("events");
        let results = events
            .iter()
            .find_map(|event| match event {
                Event::PendingWatchesSynced { results, .. } => Some(results),
                _ => None,
            })
            .expect("replay event");
        assert_eq!(results[0].outcome, PendingWatchOutcome::Synced);
    }

    #[test]
    fn replay_retries_when_collection_cannot_be_checked() {
        let server = MockServer::start();
        let me = mock_me(&server);
        let collection = server.mock(|when, then| {
            when.method(GET).path("/p1/subjects/42");
            then.status(503);
        });
        let create = server.mock(|when, then| {
            when.method(PUT).path("/p1/collections/subjects/42");
            then.status(204);
        });
        let patch = server.mock(|when, then| {
            when.method(PATCH).path("/p1/collections/episodes/1");
            then.status(204);
        });
        let (mut worker, events) = replay_worker(&server);
        let mut item = pending(42, 1, true);
        item.ensure_collection = true;

        worker.replay_episode_watches(vec![item]);

        me.assert();
        collection.assert();
        assert_eq!(create.calls(), 0);
        assert_eq!(patch.calls(), 0);
        let events = events.lock().expect("events");
        let synced = events
            .iter()
            .find_map(|event| match event {
                Event::PendingWatchesSynced { results, .. } => Some(results),
                _ => None,
            })
            .expect("replay event");
        assert_eq!(synced[0].outcome, PendingWatchOutcome::Retry);
    }

    #[test]
    fn upload_local_watches_writes_each_episode() {
        let server = MockServer::start();
        let me = mock_me(&server);
        let first = server.mock(|when, then| {
            when.method(PATCH)
                .path("/p1/collections/episodes/1")
                .header("authorization", "Bearer token")
                .json_body(serde_json::json!({"type": 2}));
            then.status(204);
        });
        let second = server.mock(|when, then| {
            when.method(PATCH)
                .path("/p1/collections/episodes/2")
                .header("authorization", "Bearer token")
                .json_body(serde_json::json!({"type": 2}));
            then.status(204);
        });
        let (mut worker, events) = replay_worker(&server);

        worker.restore_session();
        worker.upload_local_watches(42, vec![1, 2]);

        me.assert();
        first.assert();
        second.assert();
        let events = events.lock().expect("events");
        let uploaded = events
            .iter()
            .find_map(|event| match event {
                Event::LocalWatchesUploaded {
                    episode_ids, error, ..
                } => Some((episode_ids.clone(), error.clone())),
                _ => None,
            })
            .expect("upload event");
        assert_eq!(uploaded.0, vec![1, 2]);
        assert!(uploaded.1.is_none());
    }
}
