use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::bangumi::model::{
    local_date_from_unix, CalendarDay, CalendarSubject, CollectionCounts, Episode, EpisodeComment,
    Images, InfoboxEntry, InfoboxItem, InfoboxValue, Page, Rating, SubjectCard, SubjectCharacter,
    SubjectDetail, SubjectRecItem, SubjectRelationItem, SubjectSummary, Tag, User, UserCollection,
    Weekday,
};

const DEFAULT_PRIVATE_API_BASE: &str = "https://next.bgm.tv";
const DEFAULT_PUBLIC_API_BASE: &str = "https://api.bgm.tv";
const DEFAULT_OAUTH_BASE: &str = "https://bgm.tv";
/// 两次请求之间的最小间隔。Bangumi 没有公开配额，宁可慢一点也不要连发。
const DEFAULT_MIN_INTERVAL: Duration = Duration::from_millis(250);
const RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(10);
const RATE_LIMIT_COOLDOWN_MIN: Duration = Duration::from_secs(5);
const RATE_LIMIT_COOLDOWN_MAX: Duration = Duration::from_secs(60);
/// 私有接口角色列表单页上限是 100，按 offset 翻页直到 total。
const CHARACTER_PAGE_LIMIT: i32 = 100;

#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: u16,
    pub message: String,
}

impl ApiError {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    pub fn is_unauthorized(&self) -> bool {
        self.status == 401
    }

    /// 网络中断、超时、限流或服务端 5xx 都属于可以稍后重试的错误。
    pub fn is_transient(&self) -> bool {
        self.status == 0
            || self.status == 408
            || self.status == 429
            || (500..600).contains(&self.status)
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ApiError {}

/// 进程内所有 Bangumi 请求共用的闸门：限制最小间隔，并在收到 429（或带
/// `Retry-After` 的 503）后进入冷却。冷却期内请求直接失败，让界面先显示
/// 缓存，而不是继续排队叠加压力。
pub struct RequestGate {
    min_interval: Duration,
    state: Mutex<GateState>,
}

#[derive(Default)]
struct GateState {
    next_slot: Option<Instant>,
    cooldown_until: Option<Instant>,
}

impl RequestGate {
    pub fn new() -> Self {
        Self::with_interval(DEFAULT_MIN_INTERVAL)
    }

    fn with_interval(min_interval: Duration) -> Self {
        Self {
            min_interval,
            state: Mutex::new(GateState::default()),
        }
    }

    #[cfg(test)]
    pub fn disabled() -> Self {
        Self::with_interval(Duration::ZERO)
    }

    fn wait(&self) -> Result<(), ApiError> {
        let now = Instant::now();
        let start = {
            let mut state = self.lock();
            if let Some(until) = state.cooldown_until {
                if until > now {
                    let seconds = (until - now).as_secs().max(1);
                    return Err(ApiError::new(
                        429,
                        format!("请求太频繁，请 {seconds} 秒后再试"),
                    ));
                }
                state.cooldown_until = None;
            }
            let start = state.next_slot.map_or(now, |slot| slot.max(now));
            if !self.min_interval.is_zero() {
                state.next_slot = Some(start + self.min_interval);
            }
            start
        };
        if start > now {
            thread::sleep(start - now);
        }
        Ok(())
    }

    fn note(&self, status: u16, retry_after: Option<Duration>) {
        let cooldown = match status {
            429 => retry_after.unwrap_or(RATE_LIMIT_COOLDOWN),
            503 if retry_after.is_some() => retry_after.unwrap_or(RATE_LIMIT_COOLDOWN),
            _ => return,
        }
        .clamp(RATE_LIMIT_COOLDOWN_MIN, RATE_LIMIT_COOLDOWN_MAX);

        let mut state = self.lock();
        let until = Instant::now() + cooldown;
        state.cooldown_until = Some(state.cooldown_until.map_or(until, |old| old.max(until)));
    }

    fn lock(&self) -> MutexGuard<'_, GateState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct TokenResponse {
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub expires_in: i64,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub user_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
struct SearchBody<'a> {
    keyword: &'a str,
    sort: &'a str,
    filter: SearchFilter,
}

#[derive(Debug, Clone, Serialize)]
struct SearchFilter {
    #[serde(rename = "type")]
    subject_types: Vec<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    nsfw: Option<bool>,
}

/// 探索页筛选条件：公开 v0 搜索按 meta_tags / tag / air_date 过滤，
/// 私有 p1 搜索会忽略这些字段，所以筛选单独走公开接口。
#[derive(Debug, Clone, Default)]
pub struct BrowseQuery {
    pub region: String,
    pub kind: String,
    pub tag: String,
    pub year_from: i32,
    pub year_to: i32,
    pub season: i32,
    pub sort: String,
}

#[derive(Debug, Clone, Serialize)]
struct BrowseBody<'a> {
    keyword: &'a str,
    sort: &'a str,
    filter: BrowseFilter,
}

#[derive(Debug, Clone, Serialize)]
struct BrowseFilter {
    #[serde(rename = "type")]
    subject_types: Vec<i32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    meta_tags: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tag: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    air_date: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    nsfw: Option<bool>,
}

impl BrowseQuery {
    fn sort_key(&self) -> &'static str {
        match self.sort.as_str() {
            "score" => "score",
            "rank" => "rank",
            _ => "heat",
        }
    }

    fn filter(&self, show_nsfw: bool) -> BrowseFilter {
        let meta_tags = [self.region.trim(), self.kind.trim()]
            .into_iter()
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let tag = self.tag.trim();
        BrowseFilter {
            subject_types: vec![2],
            meta_tags,
            tag: if tag.is_empty() {
                Vec::new()
            } else {
                vec![tag.to_owned()]
            },
            air_date: air_date_filter(self.year_from, self.year_to, self.season),
            // Bangumi 搜索的 nsfw=true 表示“只看 R18”，不是“包含 R18”；
            // 需要同时显示普通与 R18 条目时应省略该字段。
            nsfw: (!show_nsfw).then_some(false),
        }
    }
}

fn air_date_filter(year_from: i32, year_to: i32, season: i32) -> Vec<String> {
    if year_from < 1000 || year_to < year_from || year_to > 9998 {
        return Vec::new();
    }
    if year_from == year_to && (1..=4).contains(&season) {
        let start_month = (season - 1) * 3 + 1;
        let end_month = start_month + 3;
        let start = format!("{year_from:04}-{start_month:02}-01");
        let end = if end_month > 12 {
            format!("{:04}-01-01", year_from + 1)
        } else {
            format!("{year_from:04}-{end_month:02}-01")
        };
        return vec![format!(">={start}"), format!("<{end}")];
    }
    vec![
        format!(">={year_from:04}-01-01"),
        format!("<{:04}-01-01", year_to + 1),
    ]
}

fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Default, Deserialize)]
struct PublicSubject {
    #[serde(default, deserialize_with = "null_as_default")]
    id: i32,
    #[serde(default, rename = "type", deserialize_with = "null_as_default")]
    subject_type: i32,
    #[serde(default, deserialize_with = "null_as_default")]
    name: String,
    #[serde(default, rename = "name_cn", deserialize_with = "null_as_default")]
    name_cn: String,
    #[serde(default, deserialize_with = "null_as_default")]
    summary: String,
    #[serde(default, deserialize_with = "null_as_default")]
    date: String,
    #[serde(default, deserialize_with = "null_as_default")]
    platform: String,
    #[serde(default, deserialize_with = "null_as_default")]
    images: Images,
    #[serde(default, deserialize_with = "null_as_default")]
    eps: i32,
    #[serde(default, deserialize_with = "null_as_default")]
    volumes: i32,
    #[serde(default, deserialize_with = "null_as_default")]
    rating: Rating,
    #[serde(default, deserialize_with = "null_as_default")]
    collection: CollectionCounts,
    #[serde(default, deserialize_with = "null_as_default")]
    tags: Vec<Tag>,
    #[serde(default, deserialize_with = "null_as_default")]
    nsfw: bool,
}

impl PublicSubject {
    fn into_summary(self) -> SubjectSummary {
        let collection = &self.collection;
        SubjectSummary {
            id: self.id,
            subject_type: self.subject_type,
            name: self.name,
            name_cn: self.name_cn,
            short_summary: self.summary,
            date: (!self.date.is_empty()).then_some(self.date),
            platform: self.platform,
            images: self.images,
            eps: self.eps,
            volumes: self.volumes,
            collection_total: collection.wish
                + collection.collect
                + collection.doing
                + collection.on_hold
                + collection.dropped,
            score: self.rating.score,
            rank: self.rating.rank,
            tags: self.tags,
            rating: Some(self.rating),
            nsfw: self.nsfw,
        }
    }
}

#[derive(Deserialize)]
struct PrivatePage<T> {
    #[serde(default)]
    total: i32,
    #[serde(default)]
    data: Vec<T>,
}

impl<T> PrivatePage<T> {
    fn into_page<U>(self, limit: i32, offset: i32, map: impl FnMut(T) -> U) -> Page<U> {
        Page {
            total: self.total,
            limit,
            offset,
            data: self.data.into_iter().map(map).collect(),
        }
    }
}

#[derive(Default, Deserialize)]
struct PrivateInterest {
    #[serde(default)]
    rate: i32,
    #[serde(default, rename = "type")]
    collection_type: i32,
    #[serde(default)]
    comment: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default, rename = "epStatus")]
    ep_status: i32,
    #[serde(default, rename = "volStatus")]
    vol_status: i32,
    #[serde(default)]
    private: bool,
    #[serde(default, rename = "updatedAt")]
    updated_at: i64,
}

#[derive(Default, Deserialize)]
struct PrivateSlimSubject {
    #[serde(default)]
    id: i32,
    #[serde(default, rename = "type")]
    subject_type: i32,
    #[serde(default)]
    name: String,
    #[serde(default, rename = "nameCN")]
    name_cn: String,
    #[serde(default)]
    images: Images,
    #[serde(default)]
    info: String,
    #[serde(default)]
    platform: Option<PrivatePlatform>,
    #[serde(default, rename = "metaTags")]
    meta_tags: Vec<String>,
    #[serde(default)]
    rating: Rating,
    #[serde(default)]
    nsfw: bool,
}

#[derive(Default, Deserialize)]
struct PrivateTrendingSubject {
    #[serde(default)]
    subject: PrivateSlimSubject,
}

impl PrivateSlimSubject {
    fn into_summary(self) -> SubjectSummary {
        SubjectSummary {
            id: self.id,
            subject_type: self.subject_type,
            name: self.name,
            name_cn: self.name_cn,
            short_summary: self.info.clone(),
            date: date_from_info(&self.info),
            platform: self
                .platform
                .map(|platform| platform.platform_type)
                .unwrap_or_default(),
            images: self.images,
            eps: episode_count_from_info(&self.info),
            volumes: 0,
            collection_total: self.rating.total,
            score: self.rating.score,
            rank: self.rating.rank,
            tags: self
                .meta_tags
                .iter()
                .map(|name| Tag {
                    name: name.clone(),
                    ..Tag::default()
                })
                .collect(),
            rating: Some(self.rating),
            nsfw: self.nsfw,
        }
    }
}

#[derive(Default, Deserialize)]
struct PrivateSlimCharacter {
    #[serde(default)]
    id: i32,
    #[serde(default)]
    name: String,
    #[serde(default, rename = "nameCN")]
    name_cn: String,
    #[serde(default)]
    role: i32,
    #[serde(default)]
    images: Images,
}

#[derive(Default, Deserialize)]
struct PrivateSlimPerson {
    #[serde(default)]
    name: String,
    #[serde(default, rename = "nameCN")]
    name_cn: String,
}

#[derive(Default, Deserialize)]
struct PrivateCharacterCast {
    #[serde(default)]
    person: PrivateSlimPerson,
    #[serde(default)]
    relation: i32,
}

#[derive(Default, Deserialize)]
struct PrivateSubjectCharacter {
    #[serde(default)]
    character: PrivateSlimCharacter,
    #[serde(default)]
    casts: Vec<PrivateCharacterCast>,
    /// 条目中的角色定位：1 主角、2 配角、4 其他；内层 character.role 恒为 1。
    #[serde(default, rename = "type")]
    role: i32,
}

fn person_name(person: &PrivateSlimPerson) -> Option<String> {
    let name = if person.name_cn.trim().is_empty() {
        person.name.trim()
    } else {
        person.name_cn.trim()
    };
    (!name.is_empty()).then(|| name.to_owned())
}

impl PrivateSubjectCharacter {
    fn into_character(self) -> SubjectCharacter {
        let cv = self
            .casts
            .iter()
            .filter(|cast| cast.relation == 0)
            .filter_map(|cast| person_name(&cast.person))
            .collect::<Vec<_>>();
        let casts = if cv.is_empty() {
            self.casts
                .iter()
                .filter_map(|cast| person_name(&cast.person))
                .collect()
        } else {
            cv
        };
        SubjectCharacter {
            id: self.character.id,
            name: self.character.name,
            name_cn: self.character.name_cn,
            role: if self.role > 0 {
                self.role
            } else {
                self.character.role
            },
            avatar: self.character.images.avatar().to_owned(),
            casts,
        }
    }
}

#[derive(Default, Deserialize)]
struct PrivateRelationType {
    #[serde(default)]
    en: String,
    #[serde(default)]
    cn: String,
}

#[derive(Default, Deserialize)]
struct PrivateSubjectRelation {
    #[serde(default)]
    subject: PrivateSlimSubject,
    #[serde(default)]
    relation: PrivateRelationType,
}

impl PrivateSubjectRelation {
    fn into_item(self) -> SubjectRelationItem {
        let relation = if self.relation.cn.trim().is_empty() {
            self.relation.en
        } else {
            self.relation.cn
        };
        let summary = self.subject.into_summary();
        SubjectRelationItem {
            subject: SubjectCard::from(&summary),
            relation,
        }
    }
}

#[derive(Default, Deserialize)]
struct PrivateSubjectRec {
    #[serde(default)]
    subject: PrivateSlimSubject,
    #[serde(default)]
    sim: f64,
    #[serde(default)]
    count: i32,
}

/// 私有接口的 recs.sim 可能是 0..1 小数、0..10 的整数档位或 0..100 百分比，
/// 统一归一化到百分比，避免不同版本语义变化直接显示错误数字。
fn similarity_percent(sim: f64) -> i32 {
    if !sim.is_finite() || sim <= 0.0 {
        return 0;
    }
    if sim < 1.0 {
        (sim * 100.0).round() as i32
    } else if sim <= 10.0 {
        (sim * 10.0).round() as i32
    } else {
        sim.round().clamp(0.0, 100.0) as i32
    }
}

impl PrivateSubjectRec {
    fn into_item(self) -> SubjectRecItem {
        let summary = self.subject.into_summary();
        SubjectRecItem {
            subject: SubjectCard::from(&summary),
            sim: similarity_percent(self.sim),
            count: self.count,
        }
    }
}

#[derive(Default, Deserialize)]
struct PrivateAirtime {
    #[serde(default)]
    date: String,
}

#[derive(Clone, Default, Deserialize)]
struct PrivatePlatform {
    #[serde(default, rename = "type")]
    platform_type: String,
}

#[derive(Default, Deserialize)]
struct PrivateInfoboxItem {
    #[serde(default)]
    key: String,
    #[serde(default)]
    values: Vec<InfoboxEntry>,
}

#[derive(Default, Deserialize)]
struct PrivateSubject {
    #[serde(default)]
    id: i32,
    #[serde(default, rename = "type")]
    subject_type: i32,
    #[serde(default)]
    name: String,
    #[serde(default, rename = "nameCN")]
    name_cn: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    airtime: PrivateAirtime,
    #[serde(default)]
    platform: Option<PrivatePlatform>,
    #[serde(default)]
    images: Images,
    #[serde(default)]
    eps: i32,
    #[serde(default)]
    rating: Rating,
    #[serde(default)]
    collection: BTreeMap<i32, i32>,
    #[serde(default)]
    tags: Vec<Tag>,
    #[serde(default, rename = "metaTags")]
    meta_tags: Vec<String>,
    #[serde(default)]
    infobox: Vec<PrivateInfoboxItem>,
    #[serde(default)]
    interest: Option<PrivateInterest>,
    #[serde(default)]
    nsfw: bool,
}

impl From<&PrivateSubject> for PrivateSlimSubject {
    fn from(subject: &PrivateSubject) -> Self {
        Self {
            id: subject.id,
            subject_type: subject.subject_type,
            name: subject.name.clone(),
            name_cn: subject.name_cn.clone(),
            images: subject.images.clone(),
            info: format!("{}话 / {}", subject.eps, subject.airtime.date),
            platform: subject.platform.as_ref().map(|platform| PrivatePlatform {
                platform_type: platform.platform_type.clone(),
            }),
            meta_tags: subject.meta_tags.clone(),
            rating: subject.rating.clone(),
            nsfw: subject.nsfw,
        }
    }
}

impl PrivateSubject {
    fn collection(&self) -> Option<UserCollection> {
        let interest = self.interest.as_ref()?;
        let subject = PrivateSlimSubject::from(self).into_summary();
        Some(UserCollection {
            subject_id: subject.id,
            subject_type: subject.subject_type,
            rate: interest.rate,
            comment: (!interest.comment.is_empty()).then_some(interest.comment.clone()),
            collection_type: interest.collection_type,
            tags: interest.tags.clone(),
            ep_status: interest.ep_status,
            vol_status: interest.vol_status,
            updated_at: Some(local_date_from_unix(interest.updated_at)),
            private: interest.private,
            subject: Some(subject),
        })
    }

    fn into_collection(self) -> UserCollection {
        let mut collection = self.collection().unwrap_or_default();
        collection.subject = Some(PrivateSlimSubject::from(&self).into_summary());
        collection
    }

    fn into_detail(self) -> SubjectDetail {
        let collection = CollectionCounts {
            wish: self.collection.get(&1).copied().unwrap_or_default(),
            collect: self.collection.get(&2).copied().unwrap_or_default(),
            doing: self.collection.get(&3).copied().unwrap_or_default(),
            on_hold: self.collection.get(&4).copied().unwrap_or_default(),
            dropped: self.collection.get(&5).copied().unwrap_or_default(),
        };
        SubjectDetail {
            id: self.id,
            subject_type: self.subject_type,
            name: self.name,
            name_cn: self.name_cn,
            summary: self.summary,
            date: (!self.airtime.date.is_empty()).then_some(self.airtime.date),
            platform: self.platform.map(|platform| platform.platform_type),
            images: self.images,
            eps: self.eps,
            total_episodes: self.eps,
            rating: self.rating,
            collection,
            tags: self.tags,
            meta_tags: self.meta_tags,
            infobox: self
                .infobox
                .into_iter()
                .map(|item| InfoboxItem {
                    key: item.key,
                    value: InfoboxValue::Entries(item.values),
                })
                .collect(),
            nsfw: self.nsfw,
        }
    }
}

#[derive(Default, Deserialize)]
struct PrivateEpisodeCollection {
    #[serde(default)]
    status: i32,
}

#[derive(Default, Deserialize)]
struct PrivateEpisode {
    #[serde(default)]
    id: i32,
    #[serde(default, rename = "subjectID")]
    subject_id: i32,
    #[serde(default, rename = "type")]
    ep_type: i32,
    #[serde(default)]
    name: String,
    #[serde(default, rename = "nameCN")]
    name_cn: String,
    #[serde(default)]
    sort: f64,
    #[serde(default)]
    airdate: String,
    #[serde(default)]
    duration: String,
    #[serde(default)]
    desc: String,
    #[serde(default)]
    collection: Option<PrivateEpisodeCollection>,
}

impl PrivateEpisode {
    fn into_episode(self) -> Episode {
        Episode {
            id: self.id,
            subject_id: self.subject_id,
            ep_type: self.ep_type,
            name: self.name,
            name_cn: self.name_cn,
            sort: self.sort,
            ep: self.sort,
            airdate: (!self.airdate.is_empty()).then_some(self.airdate),
            duration: (!self.duration.is_empty()).then_some(self.duration),
            desc: (!self.desc.is_empty()).then_some(self.desc),
            collection_status: self
                .collection
                .map(|collection| collection.status)
                .unwrap_or_default(),
            ..Episode::default()
        }
    }
}

#[derive(Deserialize)]
struct PrivateCalendarItem {
    subject: PrivateSlimSubject,
}

fn date_from_info(info: &str) -> Option<String> {
    for (year_end, character) in info.char_indices() {
        if character != '年' {
            continue;
        }
        let prefix = &info[..year_end];
        let year_text = prefix
            .rsplit_once(|value: char| !value.is_ascii_digit())
            .map_or(prefix, |(_, year)| year);
        if year_text.len() != 4 {
            continue;
        }
        let after_year = year_end + character.len_utf8();
        let Some(month_offset) = info[after_year..].find('月') else {
            continue;
        };
        let month_start = after_year + month_offset;
        let after_month = month_start + "月".len();
        let Some(day_offset) = info[after_month..].find('日') else {
            continue;
        };
        let day_start = after_month + day_offset;
        if let (Ok(year), Ok(month), Ok(day)) = (
            year_text.parse::<i32>(),
            info[after_year..month_start].parse::<i32>(),
            info[after_month..day_start].parse::<i32>(),
        ) {
            return Some(format!("{year:04}-{month:02}-{day:02}"));
        }
    }
    // 收藏等私有接口的 info 可能是 "12话 / 2026-01-02" 这种 ISO 日期。
    let bytes = info.as_bytes();
    for start in 0..bytes.len().saturating_sub(9) {
        let candidate = &bytes[start..start + 10];
        let is_date = candidate.iter().enumerate().all(|(index, byte)| {
            if index == 4 || index == 7 {
                *byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        });
        if is_date {
            return Some(info[start..start + 10].to_owned());
        }
    }
    None
}

fn episode_count_from_info(info: &str) -> i32 {
    info.split(" / ")
        .next()
        .and_then(|value| value.strip_suffix("话"))
        .and_then(|value| value.parse().ok())
        .unwrap_or_default()
}

fn weekday_label(id: i32) -> &'static str {
    match id {
        1 => "星期一",
        2 => "星期二",
        3 => "星期三",
        4 => "星期四",
        5 => "星期五",
        6 => "星期六",
        7 => "星期日",
        _ => "",
    }
}

pub struct BangumiClient {
    agent: ureq::Agent,
    gate: Arc<RequestGate>,
    private_base: String,
    public_base: String,
    pub oauth_base: String,
    client_id: Option<String>,
    client_secret: Option<String>,
    user_agent: String,
}

impl BangumiClient {
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .timeout_connect(Some(Duration::from_secs(10)))
            .http_status_as_error(false)
            .build();

        let private_base = std::env::var("MOCHI_BANGUMI_PRIVATE_API")
            .unwrap_or_else(|_| DEFAULT_PRIVATE_API_BASE.to_owned())
            .trim_end_matches('/')
            .to_owned();
        let public_base = std::env::var("MOCHI_BANGUMI_PUBLIC_API")
            .unwrap_or_else(|_| DEFAULT_PUBLIC_API_BASE.to_owned())
            .trim_end_matches('/')
            .to_owned();
        let oauth_base = std::env::var("MOCHI_BANGUMI_OAUTH")
            .unwrap_or_else(|_| DEFAULT_OAUTH_BASE.to_owned())
            .trim_end_matches('/')
            .to_owned();
        let client_id = non_empty_env("MOCHI_BANGUMI_CLIENT_ID");
        let client_secret = non_empty_env("MOCHI_BANGUMI_CLIENT_SECRET");
        let user_agent = std::env::var("MOCHI_BANGUMI_UA")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| {
                format!(
                    "lyndon0na/mocchi/{} (https://github.com/lyndon0na/mocchi)",
                    env!("CARGO_PKG_VERSION")
                )
            });

        Self {
            agent: ureq::Agent::new_with_config(config),
            gate: Arc::new(RequestGate::new()),
            private_base,
            public_base,
            oauth_base,
            client_id,
            client_secret,
            user_agent,
        }
    }

    pub fn oauth_available(&self) -> bool {
        self.client_id.is_some() && self.client_secret.is_some()
    }

    /// 后台补同步用的快速失败客户端：超时更短，避免离线时长时间占住 worker。
    pub fn for_background_sync(&self) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(8)))
            .timeout_connect(Some(Duration::from_secs(4)))
            .http_status_as_error(false)
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
            gate: Arc::clone(&self.gate),
            private_base: self.private_base.clone(),
            public_base: self.public_base.clone(),
            oauth_base: self.oauth_base.clone(),
            client_id: self.client_id.clone(),
            client_secret: self.client_secret.clone(),
            user_agent: self.user_agent.clone(),
        }
    }

    pub fn search_subjects(
        &self,
        keyword: &str,
        sort: &str,
        limit: i32,
        offset: i32,
        token: Option<&str>,
        show_nsfw: bool,
    ) -> Result<Page<SubjectSummary>, ApiError> {
        let body = SearchBody {
            keyword,
            sort,
            filter: SearchFilter {
                subject_types: vec![2],
                nsfw: (!show_nsfw).then_some(false),
            },
        };
        let url = format!(
            "{}/p1/search/subjects?limit={}&offset={}",
            self.private_base, limit, offset
        );
        decode_private_page(
            decode_api(self.send_json(&url, self.agent.post(&url), token, &body)),
            limit,
            offset,
            PrivateSlimSubject::into_summary,
        )
    }

    /// 探索页筛选浏览：公开 v0 搜索支持 meta_tags / tag / air_date 过滤，
    /// 空关键词按热度或评分浏览全部动画条目。
    pub fn browse_subjects(
        &self,
        query: &BrowseQuery,
        limit: i32,
        offset: i32,
        token: Option<&str>,
        show_nsfw: bool,
    ) -> Result<Page<SubjectSummary>, ApiError> {
        let body = BrowseBody {
            keyword: "",
            sort: query.sort_key(),
            filter: query.filter(show_nsfw),
        };
        let url = format!(
            "{}/v0/search/subjects?limit={limit}&offset={offset}",
            self.public_base
        );
        let page: Page<PublicSubject> =
            decode_api(self.send_json(&url, self.agent.post(&url), token, &body))?;
        Ok(Page {
            total: page.total,
            limit,
            offset,
            data: page
                .data
                .into_iter()
                .map(PublicSubject::into_summary)
                .collect(),
        })
    }

    /// 每日放送，返回一周七天；探索页只取本机当天那一组。
    pub fn calendar(&self) -> Result<Vec<CalendarDay>, ApiError> {
        let url = format!("{}/p1/calendar", self.private_base);
        let days: BTreeMap<String, Vec<PrivateCalendarItem>> = self.get(&url, None)?;
        Ok(days
            .into_iter()
            .filter_map(|(weekday, items)| {
                let id = weekday.parse::<i32>().ok()?;
                Some(CalendarDay {
                    weekday: Weekday {
                        id,
                        cn: weekday_label(id).to_owned(),
                    },
                    items: items
                        .into_iter()
                        .map(|item| {
                            let subject = item.subject.into_summary();
                            CalendarSubject {
                                id: subject.id,
                                subject_type: subject.subject_type,
                                name: subject.name,
                                name_cn: subject.name_cn,
                                air_date: subject.date.unwrap_or_default(),
                                eps: subject.eps,
                                platform: subject.platform,
                                images: subject.images,
                                rating: subject.rating.unwrap_or_default(),
                                nsfw: subject.nsfw,
                            }
                        })
                        .collect(),
                })
            })
            .collect())
    }

    /// 近期热门：Private API 的搜索日期过滤当前恒为空，改用热门条目并在本地
    /// 保留 `since` 之后首播的动画；关闭 NSFW 时再排除 R18 条目。
    pub fn recent_subjects(
        &self,
        since: &str,
        limit: i32,
        offset: i32,
        token: Option<&str>,
        show_nsfw: bool,
    ) -> Result<Page<SubjectSummary>, ApiError> {
        let url = format!(
            "{}/p1/trending/subjects?type=2&limit={limit}&offset={offset}",
            self.private_base,
        );
        let mut page: PrivatePage<PrivateTrendingSubject> = self.get(&url, token)?;
        page.data.retain(|item| {
            (show_nsfw || !item.subject.nsfw)
                && date_from_info(&item.subject.info)
                    .as_deref()
                    .is_some_and(|date| date >= since)
        });
        Ok(page.into_page(limit, offset, |item| item.subject.into_summary()))
    }

    pub fn subject(&self, id: i32, token: Option<&str>) -> Result<SubjectDetail, ApiError> {
        let url = format!("{}/p1/subjects/{id}", self.private_base);
        self.get(&url, token).map(PrivateSubject::into_detail)
    }

    pub fn subject_characters(
        &self,
        id: i32,
        token: Option<&str>,
    ) -> Result<Page<SubjectCharacter>, ApiError> {
        let mut data = Vec::new();
        let mut offset = 0;
        let total = loop {
            let url = format!(
                "{}/p1/subjects/{id}/characters?limit={CHARACTER_PAGE_LIMIT}&offset={offset}",
                self.private_base
            );
            let page: PrivatePage<PrivateSubjectCharacter> = self.get(&url, token)?;
            let count = page.data.len() as i32;
            data.extend(
                page.data
                    .into_iter()
                    .map(PrivateSubjectCharacter::into_character),
            );
            offset += count;
            if count == 0 || offset >= page.total {
                break page.total.max(offset);
            }
        };
        let total_loaded = data.len() as i32;
        Ok(Page {
            total,
            limit: total_loaded,
            offset: 0,
            data,
        })
    }

    pub fn subject_relations(
        &self,
        id: i32,
        token: Option<&str>,
    ) -> Result<Vec<SubjectRelationItem>, ApiError> {
        // 关联作品只保留动画；服务端已支持 type 过滤，客户端再兜底一次。
        let url = format!(
            "{}/p1/subjects/{id}/relations?limit=50&type=2",
            self.private_base
        );
        let page: PrivatePage<PrivateSubjectRelation> = self.get(&url, token)?;
        Ok(page
            .data
            .into_iter()
            .filter(|item| item.subject.subject_type == 2)
            .map(PrivateSubjectRelation::into_item)
            .collect())
    }

    pub fn subject_recs(
        &self,
        id: i32,
        token: Option<&str>,
    ) -> Result<Vec<SubjectRecItem>, ApiError> {
        let url = format!("{}/p1/subjects/{id}/recs?limit=10", self.private_base);
        let page: PrivatePage<PrivateSubjectRec> = self.get(&url, token)?;
        Ok(page
            .data
            .into_iter()
            .filter(|item| item.subject.subject_type == 2)
            .map(PrivateSubjectRec::into_item)
            .collect())
    }

    pub fn episodes(
        &self,
        subject_id: i32,
        limit: i32,
        offset: i32,
        token: Option<&str>,
    ) -> Result<Page<Episode>, ApiError> {
        let url = format!(
            "{}/p1/subjects/{subject_id}/episodes?limit={limit}&offset={offset}",
            self.private_base,
        );
        decode_private_page(
            self.get(&url, token),
            limit,
            offset,
            PrivateEpisode::into_episode,
        )
    }

    /// 章节吐槽箱。走新站私有接口，免登录，一次返回全部吐槽和回复。
    pub fn episode_comments(
        &self,
        episode_id: i32,
        token: Option<&str>,
    ) -> Result<Vec<EpisodeComment>, ApiError> {
        let url = format!("{}/p1/episodes/{episode_id}/comments", self.private_base);
        self.get(&url, token)
    }

    pub fn collections(
        &self,
        collection_type: i32,
        limit: i32,
        offset: i32,
        token: Option<&str>,
    ) -> Result<Page<UserCollection>, ApiError> {
        let mut url = url::Url::parse(&format!("{}/p1/collections/subjects", self.private_base))
            .map_err(|error| ApiError::new(0, format!("收藏地址无效：{error}")))?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("subjectType", "2");
            if collection_type > 0 {
                query.append_pair("type", &collection_type.to_string());
            }
            query.append_pair("limit", &limit.to_string());
            query.append_pair("offset", &offset.to_string());
        }
        decode_private_page(
            self.get(url.as_str(), token),
            limit,
            offset,
            PrivateSubject::into_collection,
        )
    }

    pub fn user_collection(
        &self,
        subject_id: i32,
        token: Option<&str>,
    ) -> Result<Option<UserCollection>, ApiError> {
        let url = format!("{}/p1/subjects/{subject_id}", self.private_base);
        self.get(&url, token)
            .map(|subject: PrivateSubject| subject.collection())
    }

    pub fn set_episode_collections(
        &self,
        episode_ids: &[i32],
        state: i32,
        token: Option<&str>,
    ) -> Result<(), ApiError> {
        #[derive(Serialize)]
        struct Body {
            #[serde(rename = "type")]
            state: i32,
        }

        let body = Body { state };
        for episode_id in episode_ids {
            let url = format!("{}/p1/collections/episodes/{episode_id}", self.private_base);
            expect_empty_api(self.send_json(&url, self.agent.patch(&url), token, &body))?;
        }
        Ok(())
    }

    pub fn update_collection(
        &self,
        subject_id: i32,
        collection_type: Option<i32>,
        rate: Option<i32>,
        comment: Option<&str>,
        token: Option<&str>,
    ) -> Result<(), ApiError> {
        #[derive(Serialize)]
        struct Body {
            #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
            collection_type: Option<i32>,
            #[serde(skip_serializing_if = "Option::is_none")]
            rate: Option<i32>,
            #[serde(skip_serializing_if = "Option::is_none")]
            comment: Option<String>,
        }

        let url = format!("{}/p1/collections/subjects/{subject_id}", self.private_base);
        let body = Body {
            collection_type,
            rate,
            comment: comment.map(str::to_owned),
        };
        expect_empty_api(self.send_json(&url, self.agent.put(&url), token, &body))
    }

    pub fn me(&self, token: &str) -> Result<User, ApiError> {
        let url = format!("{}/p1/me", self.private_base);
        match self.get(&url, Some(token)) {
            // 2026-11-30 的私有接口更新后，带 Bearer 令牌访问 /p1/me 会返回 500；
            // 会话校验先退回公开接口，避免整个账号相关界面都无法刷新。
            Err(error) if (500..600).contains(&error.status) => {
                let fallback = format!("{}/v0/me", self.public_base);
                self.get(&fallback, Some(token))
            }
            result => result,
        }
    }

    pub fn authorize_url(&self, redirect_uri: &str, state: &str) -> Result<String, ApiError> {
        let client_id = self
            .client_id
            .as_deref()
            .ok_or_else(|| ApiError::new(0, "未配置 Bangumi OAuth client_id"))?;
        let mut url = url::Url::parse(&format!("{}/oauth/authorize", self.oauth_base))
            .map_err(|error| ApiError::new(0, format!("授权地址无效：{error}")))?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("client_id", client_id);
            query.append_pair("response_type", "code");
            query.append_pair("redirect_uri", redirect_uri);
            query.append_pair("state", state);
        }
        Ok(url.into())
    }

    pub fn exchange_code(&self, code: &str, redirect_uri: &str) -> Result<TokenResponse, ApiError> {
        let client_id = self
            .client_id
            .as_deref()
            .ok_or_else(|| ApiError::new(0, "未配置 Bangumi OAuth client_id"))?;
        let client_secret = self
            .client_secret
            .as_deref()
            .ok_or_else(|| ApiError::new(0, "未配置 Bangumi OAuth client_secret"))?;
        let url = format!("{}/oauth/access_token", self.oauth_base);
        let form = [
            ("grant_type", "authorization_code"),
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("code", code),
            ("redirect_uri", redirect_uri),
        ];
        let response = self.run(&url, || {
            self.request(self.agent.post(&url), None).send_form(form)
        })?;
        decode(response)
    }

    pub fn refresh_token(&self, refresh_token: &str) -> Result<TokenResponse, ApiError> {
        let client_id = self
            .client_id
            .as_deref()
            .ok_or_else(|| ApiError::new(0, "未配置 Bangumi OAuth client_id"))?;
        let client_secret = self
            .client_secret
            .as_deref()
            .ok_or_else(|| ApiError::new(0, "未配置 Bangumi OAuth client_secret"))?;
        let url = format!("{}/oauth/access_token", self.oauth_base);
        let form = [
            ("grant_type", "refresh_token"),
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("refresh_token", refresh_token),
        ];
        let response = self.run(&url, || {
            self.request(self.agent.post(&url), None).send_form(form)
        })?;
        decode(response)
    }

    fn request<B>(
        &self,
        request: ureq::RequestBuilder<B>,
        token: Option<&str>,
    ) -> ureq::RequestBuilder<B> {
        let mut request = request
            .header("User-Agent", &self.user_agent)
            .header("Accept", "application/json");
        if let Some(token) = token.filter(|token| !token.trim().is_empty()) {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        request
    }

    fn get<T: DeserializeOwned>(&self, url: &str, token: Option<&str>) -> Result<T, ApiError> {
        let response = self.run(url, || self.request(self.agent.get(url), token).call())?;
        decode(response)
    }

    /// 所有请求的统一入口：先过闸门，再发请求，最后记录状态与耗时。
    fn run(
        &self,
        url: &str,
        call: impl FnOnce() -> Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<ureq::http::Response<ureq::Body>, ApiError> {
        self.gate.wait()?;
        let started = Instant::now();
        match call() {
            Ok(response) => {
                let status = response.status().as_u16();
                self.gate.note(status, retry_after(&response));
                if debug_enabled() {
                    eprintln!(
                        "[bangumi] {url} -> {status} {}ms",
                        started.elapsed().as_millis()
                    );
                }
                Ok(response)
            }
            Err(error) => {
                let message = network_error_message(&error);
                if debug_enabled() {
                    eprintln!(
                        "[bangumi] {url} -> 失败 {}ms：{message}",
                        started.elapsed().as_millis()
                    );
                }
                Err(ApiError::new(0, format!("网络请求失败：{message}")))
            }
        }
    }

    /// Bangumi 的写接口只认严格等于 `application/json` 的 Content-Type，
    /// 带 charset 的会直接 415，所以这里自己序列化并显式设置请求头。
    fn send_json<T: Serialize>(
        &self,
        url: &str,
        request: ureq::RequestBuilder<ureq::typestate::WithBody>,
        token: Option<&str>,
        body: &T,
    ) -> Result<ureq::http::Response<ureq::Body>, ApiError> {
        let text = serde_json::to_string(body)
            .map_err(|error| ApiError::new(0, format!("请求体序列化失败：{error}")))?;
        self.run(url, || {
            self.request(request, token)
                .header("Content-Type", "application/json")
                .send(text.as_str())
        })
    }
}

impl Default for BangumiClient {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
impl BangumiClient {
    pub fn for_test(base: String) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(5)))
            .http_status_as_error(false)
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
            gate: Arc::new(RequestGate::disabled()),
            private_base: base.clone(),
            public_base: base.clone(),
            oauth_base: base,
            client_id: Some("client".to_owned()),
            client_secret: Some("secret".to_owned()),
            user_agent: "mocchi-test".to_owned(),
        }
    }
}

fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn decode<T: DeserializeOwned>(
    mut response: ureq::http::Response<ureq::Body>,
) -> Result<T, ApiError> {
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        let body = response.body_mut().read_to_string().unwrap_or_default();
        if debug_enabled() {
            let preview = body.chars().take(500).collect::<String>();
            eprintln!("[bangumi] HTTP {status} 响应：{preview}");
        }
        return Err(api_error_from_body(status, &body));
    }
    response
        .body_mut()
        .read_json::<T>()
        .map_err(|error| ApiError::new(status, format!("响应解析失败：{error}")))
}

fn decode_api<T: DeserializeOwned>(
    result: Result<ureq::http::Response<ureq::Body>, ApiError>,
) -> Result<T, ApiError> {
    result.and_then(decode)
}

fn decode_private_page<T, U>(
    result: Result<PrivatePage<T>, ApiError>,
    limit: i32,
    offset: i32,
    map: impl FnMut(T) -> U,
) -> Result<Page<U>, ApiError> {
    result.map(|page| page.into_page(limit, offset, map))
}

fn expect_empty_api(
    result: Result<ureq::http::Response<ureq::Body>, ApiError>,
) -> Result<(), ApiError> {
    result.and_then(expect_empty)
}

fn expect_empty(mut response: ureq::http::Response<ureq::Body>) -> Result<(), ApiError> {
    let status = response.status().as_u16();
    if (200..300).contains(&status) {
        return Ok(());
    }
    let body = response.body_mut().read_to_string().unwrap_or_default();
    Err(api_error_from_body(status, &body))
}

fn api_error_from_body(status: u16, body: &str) -> ApiError {
    #[derive(Deserialize)]
    struct ErrorBody {
        #[serde(default)]
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        message: String,
    }

    if let Ok(error) = serde_json::from_str::<ErrorBody>(body) {
        let message = [error.title, error.description, error.message]
            .into_iter()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>()
            .join("：");
        if !message.is_empty() {
            return ApiError::new(status, message);
        }
    }

    let message = if status == 401 {
        "登录已失效，请重新登录".to_owned()
    } else if status == 403 {
        "没有权限修改 Bangumi 收藏，请重新登录并授予 write:collection 权限".to_owned()
    } else if status == 404 {
        "没有找到对应的条目".to_owned()
    } else if status == 429 {
        "请求太频繁，请稍后再试".to_owned()
    } else {
        format!("Bangumi 返回 HTTP {status}")
    };
    ApiError::new(status, message)
}

fn retry_after(response: &ureq::http::Response<ureq::Body>) -> Option<Duration> {
    let value = response.headers().get("retry-after")?.to_str().ok()?;
    value.trim().parse::<u64>().ok().map(Duration::from_secs)
}

fn debug_enabled() -> bool {
    matches!(
        std::env::var("MOCHI_BANGUMI_DEBUG").as_deref(),
        Ok("1") | Ok("true") | Ok("yes")
    )
}

fn network_error_message(error: &ureq::Error) -> String {
    match error {
        ureq::Error::Timeout(_) => "请求超时".to_owned(),
        ureq::Error::HostNotFound => "无法解析服务器地址".to_owned(),
        ureq::Error::ConnectionFailed => "无法连接到 Bangumi".to_owned(),
        ureq::Error::StatusCode(status) => format!("HTTP {status}"),
        _ => "网络连接失败".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use httpmock::prelude::*;

    #[test]
    fn transient_errors_cover_network_rate_limit_and_server_failures() {
        assert!(ApiError::new(0, "网络请求失败").is_transient());
        assert!(ApiError::new(429, "请求太频繁").is_transient());
        assert!(ApiError::new(503, "服务不可用").is_transient());
        assert!(!ApiError::new(401, "登录失效").is_transient());
        assert!(!ApiError::new(404, "没有找到").is_transient());
    }

    #[test]
    fn request_gate_spaces_requests() {
        let gate = RequestGate::with_interval(Duration::from_millis(60));
        let started = Instant::now();
        gate.wait().expect("first");
        gate.wait().expect("second");
        assert!(started.elapsed() >= Duration::from_millis(50));
    }

    #[test]
    fn request_gate_rejects_during_rate_limit_cooldown() {
        let gate = RequestGate::with_interval(Duration::ZERO);
        gate.note(429, Some(Duration::from_secs(30)));
        let error = gate.wait().expect_err("cooldown");
        assert_eq!(error.status, 429);
        assert!(error.message.contains("秒后再试"));
    }

    #[test]
    fn rate_limit_cooldown_skips_follow_up_requests() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET).path("/p1/calendar");
            then.status(429).header("retry-after", "30").body("{}");
        });
        let client = client_with_gate(&server, RequestGate::disabled());
        assert_eq!(client.calendar().expect_err("limited").status, 429);
        assert_eq!(client.calendar().expect_err("cooldown").status, 429);
        assert_eq!(mock.calls(), 1);
    }

    fn client(server: &MockServer) -> BangumiClient {
        client_with_gate(server, RequestGate::disabled())
    }

    fn client_with_gate(server: &MockServer, gate: RequestGate) -> BangumiClient {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(5)))
            .http_status_as_error(false)
            .build();
        BangumiClient {
            agent: ureq::Agent::new_with_config(config),
            gate: Arc::new(gate),
            private_base: server.base_url(),
            public_base: server.base_url(),
            oauth_base: server.base_url(),
            client_id: Some("client".to_owned()),
            client_secret: Some("secret".to_owned()),
            user_agent: "mocchi-test".to_owned(),
        }
    }

    #[test]
    fn episode_comments_decode_private_api_payload() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/episodes/1128641/comments")
                .header("user-agent", "mocchi-test");
            then.status(200).json_body(serde_json::json!([{
                "id": 1171862,
                "mainID": 1128641,
                "creatorID": 695549,
                "relatedID": 0,
                "createdAt": 1664904592,
                "content": "第一集整体观感不错",
                "state": 0,
                "user": {
                    "id": 695549,
                    "nickname": "Earendil_C",
                    "avatar": {
                        "small": "https://example.invalid/avatar.jpg",
                        "medium": "https://example.invalid/avatar_m.jpg"
                    }
                },
                "reactions": [{"value": 54, "users": []}],
                "replies": [{
                    "id": 1174526,
                    "relatedID": 1171862,
                    "createdAt": 1665242912,
                    "content": "太可爱了",
                    "user": {"nickname": "甲"},
                    "reactions": []
                }]
            }]));
        });

        let comments = client(&server)
            .episode_comments(1128641, None)
            .expect("comments");
        mock.assert();
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].user.nickname, "Earendil_C");
        assert_eq!(comments[0].reactions[0].value, 54);
        assert_eq!(comments[0].replies[0].content, "太可爱了");
    }

    #[test]
    fn search_sends_anime_filter_and_decodes_private_page() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(POST)
                .path("/p1/search/subjects")
                .query_param("limit", "24")
                .query_param("offset", "0")
                .header("user-agent", "mocchi-test")
                .json_body(serde_json::json!({
                    "keyword": "孤独摇滚",
                    "sort": "match",
                    "filter": {"type": [2], "nsfw": false}
                }));
            then.status(200).json_body(serde_json::json!({
                "total": 1,
                "data": [{
                    "id": 328609,
                    "type": 2,
                    "name": "ぼっち・ざ・ろっく！",
                    "nameCN": "孤独摇滚！",
                    "images": {"common": "https://example.invalid/cover.jpg"},
                    "info": "12话 / 2022年10月8日 / 斎藤圭一郎",
                    "metaTags": ["TV", "音乐"],
                    "rating": {"score": 8.6, "rank": 73, "total": 41795}
                }]
            }));
        });

        let page = client(&server)
            .search_subjects("孤独摇滚", "match", 24, 0, None, false)
            .expect("search");
        mock.assert();
        assert_eq!(page.total, 1);
        assert_eq!(page.limit, 24);
        assert_eq!(page.data[0].id, 328609);
        assert_eq!(page.data[0].title(), "孤独摇滚！");
        assert_eq!(page.data[0].eps, 12);
        assert_eq!(page.data[0].date.as_deref(), Some("2022-10-08"));
        assert_eq!(page.data[0].collection_total, 41795);
    }

    #[test]
    fn search_omits_nsfw_filter_and_sends_token_when_enabled() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(POST)
                .path("/p1/search/subjects")
                .header("authorization", "Bearer token")
                .json_body(serde_json::json!({
                    "keyword": "nsfw",
                    "sort": "match",
                    "filter": {"type": [2]}
                }));
            then.status(200).json_body(serde_json::json!({
                "total": 1,
                "data": [{
                    "id": 500001,
                    "type": 2,
                    "name": "R18",
                    "nameCN": "测试条目",
                    "info": "1话 / 2026年10月5日",
                    "nsfw": true
                }]
            }));
        });

        let page = client(&server)
            .search_subjects("nsfw", "match", 24, 0, Some("token"), true)
            .expect("search with nsfw");
        mock.assert();
        assert_eq!(page.data[0].id, 500001);
        assert!(page.data[0].nsfw);
    }

    #[test]
    fn browse_sends_filters_to_public_search_and_decodes_subject() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(POST)
                .path("/v0/search/subjects")
                .query_param("limit", "24")
                .query_param("offset", "0")
                .header("user-agent", "mocchi-test")
                .json_body(serde_json::json!({
                    "keyword": "",
                    "sort": "score",
                    "filter": {
                        "type": [2],
                        "meta_tags": ["日本", "TV"],
                        "tag": ["科幻"],
                        "air_date": [">=2026-10-01", "<2027-01-01"],
                        "nsfw": false
                    }
                }));
            then.status(200).json_body(serde_json::json!({
                "total": 77,
                "limit": 24,
                "offset": 0,
                "data": [{
                    "id": 390200,
                    "type": 2,
                    "name": "例のアニメ",
                    "name_cn": "示例动画",
                    "summary": "简介",
                    "date": "2026-10-05",
                    "images": {"common": "https://example.invalid/cover.jpg"},
                    "eps": 12,
                    "volumes": 0,
                    "platform": "TV",
                    "rating": {"rank": 210, "total": 10052, "score": 8.0, "count": {}},
                    "collection": {
                        "wish": 1, "collect": 2, "doing": 3,
                        "on_hold": 4, "dropped": 5
                    },
                    "tags": [{"name": "科幻", "count": 10, "total_count": 20}]
                }]
            }));
        });

        let query = BrowseQuery {
            region: "日本".to_owned(),
            kind: "TV".to_owned(),
            tag: "科幻".to_owned(),
            year_from: 2026,
            year_to: 2026,
            season: 4,
            sort: "score".to_owned(),
        };
        let page = client(&server)
            .browse_subjects(&query, 24, 0, None, false)
            .expect("browse");
        mock.assert();
        assert_eq!(page.total, 77);
        assert_eq!(page.data[0].id, 390200);
        assert_eq!(page.data[0].title(), "示例动画");
        assert_eq!(page.data[0].eps, 12);
        assert_eq!(page.data[0].date.as_deref(), Some("2026-10-05"));
        assert_eq!(page.data[0].platform, "TV");
        assert_eq!(page.data[0].collection_total, 15);
        assert_eq!(page.data[0].score, 8.0);
        assert_eq!(page.data[0].tags[0].name, "科幻");
    }

    #[test]
    fn browse_omits_nsfw_filter_and_sends_token_when_enabled() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(POST)
                .path("/v0/search/subjects")
                .header("authorization", "Bearer token")
                .json_body(serde_json::json!({
                    "keyword": "",
                    "sort": "heat",
                    "filter": {"type": [2]}
                }));
            then.status(200).json_body(serde_json::json!({
                "total": 1,
                "data": [{
                    "id": 500002,
                    "type": 2,
                    "name": "R18",
                    "name_cn": "测试条目",
                    "nsfw": true
                }]
            }));
        });

        let page = client(&server)
            .browse_subjects(&BrowseQuery::default(), 24, 0, Some("token"), true)
            .expect("browse with nsfw");
        mock.assert();
        assert_eq!(page.data[0].id, 500002);
        assert!(page.data[0].nsfw);
    }

    #[test]
    fn browse_tolerates_null_subject_fields() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(POST).path("/v0/search/subjects");
            then.status(200).json_body(serde_json::json!({
                "total": 1,
                "data": [{
                    "id": 718086,
                    "type": 2,
                    "name": "Movie",
                    "name_cn": null,
                    "summary": null,
                    "date": null,
                    "platform": null,
                    "eps": null,
                    "nsfw": null,
                    "rating": {"rank": 10, "total": 100, "score": 8.4}
                }]
            }));
        });

        let page = client(&server)
            .browse_subjects(&BrowseQuery::default(), 24, 0, None, false)
            .expect("browse with null fields");
        mock.assert();
        assert_eq!(page.data[0].title(), "Movie");
        assert_eq!(page.data[0].date, None);
        assert_eq!(page.data[0].platform, "");
        assert_eq!(page.data[0].eps, 0);
        assert!(!page.data[0].nsfw);
    }

    #[test]
    fn browse_builds_date_ranges_by_year_and_season() {
        assert_eq!(
            air_date_filter(2026, 2026, 4),
            vec![">=2026-10-01", "<2027-01-01"]
        );
        assert_eq!(
            air_date_filter(2026, 2026, 1),
            vec![">=2026-01-01", "<2026-04-01"]
        );
        assert_eq!(
            air_date_filter(2010, 2019, 4),
            vec![">=2010-01-01", "<2020-01-01"]
        );
        assert!(air_date_filter(0, 0, 4).is_empty());
        assert!(air_date_filter(2026, 2020, 0).is_empty());
    }

    #[test]
    fn browse_maps_unknown_sort_to_heat_and_skips_blank_filters() {
        let query = BrowseQuery {
            region: " ".to_owned(),
            kind: String::new(),
            tag: " ".to_owned(),
            year_from: 0,
            year_to: 0,
            season: 0,
            sort: "match".to_owned(),
        };
        assert_eq!(query.sort_key(), "heat");
        let filter = query.filter(false);
        assert!(filter.meta_tags.is_empty());
        assert!(filter.tag.is_empty());
        assert!(filter.air_date.is_empty());
        assert_eq!(filter.nsfw, Some(false));
        assert_eq!(query.filter(true).nsfw, None);
    }

    #[test]
    fn calendar_decodes_private_weekday_groups_and_scores() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/calendar")
                .header("user-agent", "mocchi-test");
            then.status(200).json_body(serde_json::json!({
                "5": [{
                    "watchers": 42,
                    "subject": {
                        "id": 390200,
                        "type": 2,
                        "name": "例のアニメ",
                        "nameCN": "示例动画",
                        "info": "12话 / 2026年10月5日 / 作者",
                        "platform": {"type": "TV"},
                        "images": {"common": "https://example.invalid/cal.jpg"},
                        "rating": {"total": 42, "score": 7.8}
                    }
                }]
            }));
        });

        let days = client(&server).calendar().expect("calendar");
        mock.assert();
        assert_eq!(days.len(), 1);
        assert_eq!(days[0].weekday.id, 5);
        assert_eq!(days[0].weekday.cn, "星期五");
        assert_eq!(days[0].items[0].subject_type, 2);
        assert_eq!(days[0].items[0].air_date, "2026-10-05");
        assert_eq!(days[0].items[0].eps, 12);
        assert_eq!(days[0].items[0].platform, "TV");
        assert_eq!(days[0].items[0].rating.score, 7.8);
    }

    #[test]
    fn recent_subjects_uses_trending_and_filters_by_date_locally() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/trending/subjects")
                .query_param("type", "2")
                .query_param("limit", "40")
                .query_param("offset", "0")
                .header("user-agent", "mocchi-test");
            then.status(200).json_body(serde_json::json!({
                "total": 1000,
                "data": [
                    {
                        "subject": {
                            "id": 428712,
                            "type": 2,
                            "name": "無職転生 III",
                            "nameCN": "无职转生 第三季",
                            "images": {"common": "https://example.invalid/recent.jpg"},
                            "info": "12话 / 2026年10月5日 / 作者",
                            "rating": {"score": 8.0, "rank": 210, "total": 10052},
                            "nsfw": false
                        },
                        "count": 1000
                    },
                    {
                        "subject": {
                            "id": 428713,
                            "type": 2,
                            "name": "Cutoff",
                            "info": "12话 / 2026年8月1日 / 作者"
                        },
                        "count": 900
                    },
                    {
                        "subject": {
                            "id": 428714,
                            "type": 2,
                            "name": "Old",
                            "info": "12话 / 2026年7月31日 / 作者"
                        },
                        "count": 800
                    },
                    {
                        "subject": {
                            "id": 428715,
                            "type": 2,
                            "name": "NSFW",
                            "info": "12话 / 2026年10月6日 / 作者",
                            "nsfw": true
                        },
                        "count": 700
                    },
                    {
                        "subject": {
                            "id": 428716,
                            "type": 2,
                            "name": "Unknown date",
                            "info": "12话"
                        },
                        "count": 600
                    }
                ]
            }));
        });

        let page = client(&server)
            .recent_subjects("2026-08-01", 40, 0, None, false)
            .expect("recent");
        mock.assert();
        assert_eq!(page.data.len(), 2);
        assert_eq!(page.data[0].id, 428712);
        assert_eq!(page.data[0].date.as_deref(), Some("2026-10-05"));
        assert_eq!(page.data[1].id, 428713);
        assert_eq!(page.data[1].date.as_deref(), Some("2026-08-01"));
    }

    #[test]
    fn recent_subjects_keeps_nsfw_items_when_enabled() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/trending/subjects")
                .header("authorization", "Bearer token");
            then.status(200).json_body(serde_json::json!({
                "total": 2,
                "data": [
                    {
                        "subject": {
                            "id": 500003,
                            "type": 2,
                            "name": "SFW",
                            "info": "12话 / 2026年10月5日 / 作者",
                            "nsfw": false
                        }
                    },
                    {
                        "subject": {
                            "id": 500004,
                            "type": 2,
                            "name": "NSFW",
                            "info": "12话 / 2026年10月6日 / 作者",
                            "nsfw": true
                        }
                    }
                ]
            }));
        });

        let page = client(&server)
            .recent_subjects("2026-08-01", 40, 0, Some("token"), true)
            .expect("recent with nsfw");
        mock.assert();
        assert_eq!(page.data.len(), 2);
        assert_eq!(page.data[1].id, 500004);
        assert!(page.data[1].nsfw);
    }

    #[test]
    fn maps_401_to_relogin_message_without_leaking_token() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET).path("/p1/me");
            then.status(401).json_body(serde_json::json!({
                "message": "need Login",
                "statusCode": 401
            }));
        });

        let error = client(&server).me("secret-token").expect_err("401");
        assert_eq!(error.status, 401);
        assert!(error.is_unauthorized());
        assert!(!error.message.contains("secret-token"));
        assert!(error.message.contains("need Login"));
    }

    #[test]
    fn me_falls_back_to_public_profile_when_private_endpoint_errors() {
        let server = MockServer::start();
        let private = server.mock(|when, then| {
            when.method(GET).path("/p1/me");
            then.status(500).json_body(serde_json::json!({
                "error": "Internal Server Error",
                "statusCode": 500
            }));
        });
        let public = server.mock(|when, then| {
            when.method(GET)
                .path("/v0/me")
                .header("authorization", "Bearer token");
            then.status(200).json_body(serde_json::json!({
                "id": 42,
                "username": "alice",
                "nickname": "爱丽丝",
                "avatar": {"medium": "https://example.invalid/a.jpg"},
                "sign": ""
            }));
        });

        let user = client(&server).me("token").expect("fallback profile");
        assert_eq!(user.id, 42);
        assert_eq!(user.username, "alice");
        assert_eq!(user.nickname, "爱丽丝");
        private.assert();
        public.assert();
    }

    #[test]
    fn subject_decodes_private_detail_and_interest() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/subjects/42")
                .header("authorization", "Bearer token");
            then.status(200).json_body(serde_json::json!({
                "id": 42,
                "type": 2,
                "name": "Sample",
                "nameCN": "示例",
                "summary": "summary",
                "airtime": {"date": "2026-01-02"},
                "platform": {"type": "TV"},
                "images": {"large": "https://example.invalid/large.jpg"},
                "eps": 12,
                "rating": {"score": 8.1, "rank": 10, "total": 100},
                "collection": {"1": 2, "2": 3, "3": 4, "4": 5, "5": 6},
                "tags": [{"name": "tag", "count": 7}],
                "metaTags": ["TV"],
                "infobox": [{"key": "别名", "values": [{"v": "Alias"}]}],
                "interest": {
                    "rate": 8,
                    "type": 3,
                    "comment": "comment",
                    "tags": [],
                    "epStatus": 4,
                    "volStatus": 0,
                    "private": false,
                    "updatedAt": 1700000000
                }
            }));
        });

        let client = client(&server);
        let detail = client.subject(42, Some("token")).expect("subject");
        mock.assert();
        assert_eq!(detail.title(), "示例");
        assert_eq!(detail.total_episodes, 12);
        assert_eq!(detail.platform.as_deref(), Some("TV"));
        assert_eq!(detail.collection.doing, 4);
        assert_eq!(detail.aliases(), vec!["Alias"]);

        let collection = client
            .user_collection(42, Some("token"))
            .expect("collection")
            .expect("collected");
        assert_eq!(collection.collection_type, 3);
        assert_eq!(collection.ep_status, 4);
        assert_eq!(collection.rate, 8);
        assert_eq!(collection.comment.as_deref(), Some("comment"));
        assert_eq!(mock.calls(), 2);
    }

    #[test]
    fn user_collection_returns_none_without_private_interest() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(GET).path("/p1/subjects/42");
            then.status(200).json_body(serde_json::json!({
                "id": 42,
                "type": 2,
                "name": "Sample",
                "nameCN": "示例"
            }));
        });

        let collection = client(&server)
            .user_collection(42, Some("token"))
            .expect("collection lookup");
        assert!(collection.is_none());
    }

    #[test]
    fn build_authorize_url_encodes_redirect_and_state() {
        let server = MockServer::start();
        let client = client(&server);
        let url = client
            .authorize_url("http://127.0.0.1:4567/callback", "state value")
            .expect("url");
        assert!(url.starts_with(&format!("{}/oauth/authorize?", server.base_url())));
        assert!(url.contains("client_id=client"));
        assert!(url.contains("response_type=code"));
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A4567%2Fcallback"));
        assert!(url.contains("state=state+value"));
    }

    #[test]
    fn collections_omit_type_for_all_and_decode_private_interest() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/collections/subjects")
                .query_param("subjectType", "2")
                .query_param("limit", "24")
                .query_param("offset", "0")
                .query_param_missing("type");
            then.status(200).json_body(serde_json::json!({
                "total": 1,
                "data": [{
                    "id": 42,
                    "type": 2,
                    "name": "Sample",
                    "nameCN": "示例",
                    "images": {"common": "https://example.invalid/cover.jpg"},
                    "summary": "summary",
                    "eps": 12,
                    "airtime": {"date": "2026-01-02"},
                    "rating": {"score": 8.0, "rank": 10, "total": 100},
                    "interest": {
                        "rate": 8,
                        "type": 3,
                        "epStatus": 7,
                        "comment": "comment",
                        "tags": ["tag"],
                        "updatedAt": 1700000000
                    }
                }]
            }));
        });

        let page = client(&server)
            .collections(0, 24, 0, Some("token"))
            .expect("collections");
        mock.assert();
        assert_eq!(page.total, 1);
        assert_eq!(page.data[0].subject_id, 42);
        assert_eq!(page.data[0].collection_type, 3);
        assert_eq!(page.data[0].rate, 8);
        assert_eq!(page.data[0].ep_status, 7);
        let subject = page.data[0].subject.as_ref().expect("subject");
        assert_eq!(subject.eps, 12);
        assert_eq!(subject.date.as_deref(), Some("2026-01-02"));
        assert_eq!(
            date_from_info("24话 / 2023-04-02 / 某制作"),
            Some("2023-04-02".to_owned())
        );
        assert_eq!(
            date_from_info("12话 / 2026年10月5日 / 某制作"),
            Some("2026-10-05".to_owned())
        );
    }

    #[test]
    fn episodes_decode_private_fields_and_collection_status() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/subjects/42/episodes")
                .query_param("limit", "1000")
                .query_param("offset", "0")
                .header("authorization", "Bearer token");
            then.status(200).json_body(serde_json::json!({
                "total": 1,
                "data": [{
                    "id": 101,
                    "subjectID": 42,
                    "type": 0,
                    "name": "Episode",
                    "nameCN": "第一集",
                    "sort": 1,
                    "airdate": "2026-01-02",
                    "duration": "00:24:00",
                    "desc": "description",
                    "collection": {"status": 2}
                }]
            }));
        });

        let page = client(&server)
            .episodes(42, 1000, 0, Some("token"))
            .expect("episodes");
        mock.assert();
        assert_eq!(page.data[0].id, 101);
        assert_eq!(page.data[0].subject_id, 42);
        assert_eq!(page.data[0].number(), "1");
        assert_eq!(page.data[0].title(), "第一集");
        assert_eq!(page.data[0].collection_status, 2);
    }

    #[test]
    fn set_episode_collections_patches_each_private_episode() {
        let server = MockServer::start();
        let first = server.mock(|when, then| {
            when.method(PATCH)
                .path("/p1/collections/episodes/101")
                .header("authorization", "Bearer token")
                .header("content-type", "application/json")
                .json_body(serde_json::json!({"type": 2}));
            then.status(200).json_body(serde_json::json!({}));
        });
        let second = server.mock(|when, then| {
            when.method(PATCH)
                .path("/p1/collections/episodes/102")
                .header("authorization", "Bearer token")
                .header("content-type", "application/json")
                .json_body(serde_json::json!({"type": 2}));
            then.status(200).json_body(serde_json::json!({}));
        });

        client(&server)
            .set_episode_collections(&[101, 102], 2, Some("token"))
            .expect("mark watched");
        first.assert();
        second.assert();
    }

    #[test]
    fn subject_extras_decode_characters_relations_and_recs() {
        let server = MockServer::start();
        let characters_mock = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/subjects/42/characters")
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
                    "casts": [
                        {"relation": 0, "person": {"name": "Aoi", "nameCN": "葵"}},
                        {"relation": 0, "person": {"name": "Aoi EN", "nameCN": ""}},
                        {"relation": 1, "person": {"name": "Dub"}}
                    ],
                    "type": 1,
                    "order": 0
                }]
            }));
        });
        let relations_mock = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/subjects/42/relations")
                .query_param("limit", "50")
                .query_param("type", "2")
                .header("authorization", "Bearer token");
            then.status(200).json_body(serde_json::json!({
                "total": 2,
                "data": [
                    {
                        "subject": {
                            "id": 9,
                            "type": 2,
                            "name": "Prequel",
                            "nameCN": "前传",
                            "images": {"common": "https://example.invalid/pre.jpg"},
                            "info": "12话 / 2024年10月1日",
                            "platform": {"type": "TV"},
                            "rating": {"score": 7.8, "rank": 100, "total": 1000}
                        },
                        "relation": {"id": 2, "en": "Prequel", "cn": "前传"},
                        "order": 0
                    },
                    {
                        "subject": {
                            "id": 8,
                            "type": 1,
                            "name": "Manga",
                            "nameCN": "漫画",
                            "platform": {"type": "Comic"}
                        },
                        "relation": {"id": 1, "en": "Adaptation", "cn": "改编"},
                        "order": 1
                    }
                ]
            }));
        });
        let recs_mock = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/subjects/42/recs")
                .query_param("limit", "10")
                .header("authorization", "Bearer token");
            then.status(200).json_body(serde_json::json!({
                "total": 3,
                "data": [
                    {
                        "subject": {
                            "id": 10,
                            "type": 2,
                            "name": "Similar",
                            "nameCN": "相似",
                            "images": {"common": "https://example.invalid/sim.jpg"},
                            "info": "24话 / 2023-04-02",
                            "rating": {"score": 8.5, "rank": 10, "total": 5000}
                        },
                        "sim": 8,
                        "count": 0
                    },
                    {
                        "subject": {
                            "id": 12,
                            "type": 4,
                            "name": "Game",
                            "nameCN": "游戏"
                        },
                        "sim": 90,
                        "count": 0
                    },
                    {
                        "subject": {"id": 11, "type": 2, "name": "Percent"},
                        "sim": 96,
                        "count": 2
                    }
                ]
            }));
        });

        let client = client(&server);
        let characters = client
            .subject_characters(42, Some("token"))
            .expect("characters");
        characters_mock.assert();
        assert_eq!(characters.total, 1);
        assert_eq!(characters.data[0].id, 7);
        assert_eq!(characters.data[0].name_cn, "爱丽丝");
        assert_eq!(
            characters.data[0].avatar,
            "https://example.invalid/alice.jpg"
        );
        assert_eq!(characters.data[0].casts, vec!["葵", "Aoi EN"]);

        let relations_items = client
            .subject_relations(42, Some("token"))
            .expect("relations");
        relations_mock.assert();
        assert_eq!(relations_items.len(), 1);
        assert_eq!(relations_items[0].relation, "前传");
        assert_eq!(relations_items[0].subject.id, 9);
        assert_eq!(relations_items[0].subject.eps, 12);
        assert_eq!(relations_items[0].subject.subject_type, 2);
        assert_eq!(
            relations_items[0].subject.cover,
            "https://example.invalid/pre.jpg"
        );

        let recs_items = client.subject_recs(42, Some("token")).expect("recs");
        recs_mock.assert();
        assert_eq!(recs_items.len(), 2);
        assert_eq!(recs_items[0].sim, 80);
        assert_eq!(recs_items[0].subject.title, "相似");
        assert_eq!(recs_items[0].subject.subject_type, 2);
        assert_eq!(recs_items[1].sim, 96);
        assert!(recs_items.iter().all(|item| item.subject.id != 12));
    }

    #[test]
    fn subject_characters_paginates_and_prefers_small_avatar() {
        let server = MockServer::start();
        let first = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/subjects/42/characters")
                .query_param("limit", "100")
                .query_param("offset", "0");
            then.status(200).json_body(serde_json::json!({
                "total": 2,
                "data": [{
                    "character": {
                        "id": 1,
                        "name": "Alice",
                        "nameCN": "爱丽丝",
                        "role": 1,
                        "images": {
                            "medium": "https://example.invalid/portrait.jpg",
                            "grid": "https://example.invalid/grid.jpg",
                            "small": "https://example.invalid/small.jpg"
                        }
                    },
                    "casts": [],
                    "type": 1,
                    "order": 0
                }]
            }));
        });
        let second = server.mock(|when, then| {
            when.method(GET)
                .path("/p1/subjects/42/characters")
                .query_param("limit", "100")
                .query_param("offset", "1");
            then.status(200).json_body(serde_json::json!({
                "total": 2,
                "data": [{
                    "character": {
                        "id": 2,
                        "name": "Bob",
                        "nameCN": "鲍勃",
                        "role": 1,
                        "images": {"grid": "https://example.invalid/bob-grid.jpg"}
                    },
                    "casts": [],
                    "type": 2,
                    "order": 1
                }]
            }));
        });

        let page = client(&server)
            .subject_characters(42, None)
            .expect("characters");
        first.assert();
        second.assert();
        assert_eq!(page.total, 2);
        assert_eq!(page.data.len(), 2);
        assert_eq!(page.data[0].id, 1);
        assert_eq!(page.data[0].role, 1);
        assert_eq!(page.data[0].avatar, "https://example.invalid/small.jpg");
        assert_eq!(page.data[1].id, 2);
        assert_eq!(page.data[1].role, 2);
        assert_eq!(page.data[1].avatar, "https://example.invalid/bob-grid.jpg");
    }

    #[test]
    fn similarity_percent_normalizes_scales() {
        assert_eq!(similarity_percent(0.0), 0);
        assert_eq!(similarity_percent(0.96), 96);
        assert_eq!(similarity_percent(8.0), 80);
        assert_eq!(similarity_percent(96.0), 96);
        assert_eq!(similarity_percent(150.0), 100);
    }

    #[test]
    fn update_collection_sends_partial_type() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(PUT)
                .path("/p1/collections/subjects/42")
                .header("authorization", "Bearer token")
                .json_body(serde_json::json!({"type": 2}));
            then.status(200).json_body(serde_json::json!({}));
        });

        client(&server)
            .update_collection(42, Some(2), None, None, Some("token"))
            .expect("update collection");
        mock.assert();
    }

    #[test]
    fn update_collection_sends_partial_rate() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(PUT)
                .path("/p1/collections/subjects/42")
                .header("authorization", "Bearer token")
                .json_body(serde_json::json!({"rate": 8}));
            then.status(200).json_body(serde_json::json!({}));
        });

        client(&server)
            .update_collection(42, None, Some(8), None, Some("token"))
            .expect("update rating");
        mock.assert();
    }

    #[test]
    fn update_collection_sends_partial_comment() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(PUT)
                .path("/p1/collections/subjects/42")
                .header("authorization", "Bearer token")
                .json_body(serde_json::json!({"comment": "很好看"}));
            then.status(200).json_body(serde_json::json!({}));
        });

        client(&server)
            .update_collection(42, None, None, Some("很好看"), Some("token"))
            .expect("update comment");
        mock.assert();
    }
}
