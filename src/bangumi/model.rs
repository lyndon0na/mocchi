use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Images {
    #[serde(default)]
    pub large: String,
    #[serde(default)]
    pub common: String,
    #[serde(default)]
    pub medium: String,
    #[serde(default)]
    pub small: String,
    #[serde(default)]
    pub grid: String,
}

impl Images {
    pub fn card(&self) -> &str {
        if self.common.is_empty() {
            &self.medium
        } else {
            &self.common
        }
    }

    pub fn cover(&self) -> &str {
        if self.large.is_empty() {
            self.card()
        } else {
            &self.large
        }
    }

    /// 角色竖版小图优先，避免 grid 只保留上半身的裁切；缺失时再退回其它尺寸。
    pub fn avatar(&self) -> &str {
        if !self.small.is_empty() {
            &self.small
        } else if !self.grid.is_empty() {
            &self.grid
        } else if !self.medium.is_empty() {
            &self.medium
        } else {
            self.card()
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Tag {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub count: i32,
    #[serde(default)]
    pub total_count: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubjectSummary {
    #[serde(default)]
    pub id: i32,
    #[serde(default, rename = "type")]
    pub subject_type: i32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub name_cn: String,
    #[serde(default)]
    pub short_summary: String,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub images: Images,
    #[serde(default)]
    pub eps: i32,
    #[serde(default)]
    pub volumes: i32,
    #[serde(default)]
    pub collection_total: i32,
    #[serde(default)]
    pub score: f64,
    #[serde(default)]
    pub rank: i32,
    #[serde(default)]
    pub tags: Vec<Tag>,
    /// 搜索和浏览接口把评分放在 `rating` 里，旧接口则是平铺的 score / rank。
    #[serde(default)]
    pub rating: Option<Rating>,
    #[serde(default)]
    pub nsfw: bool,
}

impl SubjectSummary {
    pub fn title(&self) -> &str {
        if self.name_cn.trim().is_empty() {
            &self.name
        } else {
            &self.name_cn
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Rating {
    #[serde(default)]
    pub rank: i32,
    #[serde(default)]
    pub total: i32,
    #[serde(default)]
    pub score: f64,
    /// 1..10 分评分人数。私有接口返回数组，公有接口返回 {"1": n, ...} 对象，
    /// 这里统一归一化为长度 10 的数组（下标 0 对应 1 分）。
    #[serde(default, deserialize_with = "deserialize_rating_count")]
    pub count: Vec<i32>,
}

impl Rating {
    pub fn distribution(&self) -> Vec<i32> {
        (0..10)
            .map(|index| self.count.get(index).copied().unwrap_or_default().max(0))
            .collect()
    }

    /// 旧版缓存可能只有 rank / total / score，补上分布后需要重新请求。
    pub fn has_counts(&self) -> bool {
        self.count.iter().any(|count| *count > 0)
    }
}

fn deserialize_rating_count<'de, D>(deserializer: D) -> Result<Vec<i32>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(normalize_rating_count(value))
}

fn normalize_rating_count(value: Option<serde_json::Value>) -> Vec<i32> {
    let mut counts = vec![0; 10];
    let Some(value) = value else {
        return counts;
    };
    match value {
        serde_json::Value::Array(items) => {
            let numbers: Vec<i32> = items
                .iter()
                .map(|item| item.as_i64().unwrap_or_default().clamp(0, i32::MAX as i64) as i32)
                .collect();
            // 当前私有接口实际返回 10 项（下标 0 对应 1 分）；也兼容长度 11
            // 的数组（下标 0 预留，1..=10 对应 1..10 分）。
            let offset = if numbers.len() >= 11 { 1 } else { 0 };
            for score in 1..=10 {
                if let Some(count) = numbers.get(offset + score - 1) {
                    counts[score - 1] = *count;
                }
            }
        }
        serde_json::Value::Object(map) => {
            for score in 1..=10 {
                if let Some(count) = map.get(&score.to_string()) {
                    counts[score - 1] =
                        count.as_i64().unwrap_or_default().clamp(0, i32::MAX as i64) as i32;
                }
            }
        }
        _ => {}
    }
    counts
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CollectionCounts {
    #[serde(default)]
    pub wish: i32,
    #[serde(default)]
    pub collect: i32,
    #[serde(default)]
    pub doing: i32,
    #[serde(default, rename = "on_hold")]
    pub on_hold: i32,
    #[serde(default)]
    pub dropped: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubjectDetail {
    #[serde(default)]
    pub id: i32,
    #[serde(default, rename = "type")]
    pub subject_type: i32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub name_cn: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub images: Images,
    #[serde(default)]
    pub eps: i32,
    #[serde(default)]
    pub total_episodes: i32,
    #[serde(default)]
    pub rating: Rating,
    #[serde(default)]
    pub collection: CollectionCounts,
    #[serde(default)]
    pub tags: Vec<Tag>,
    #[serde(default)]
    pub meta_tags: Vec<String>,
    #[serde(default)]
    pub infobox: Vec<InfoboxItem>,
    #[serde(default)]
    pub nsfw: bool,
}

impl SubjectDetail {
    pub fn title(&self) -> &str {
        if self.name_cn.trim().is_empty() {
            &self.name
        } else {
            &self.name_cn
        }
    }

    /// Bangumi infobox 里的「别名」。只做本地提取，不额外请求网络。
    pub fn aliases(&self) -> Vec<String> {
        let mut aliases = Vec::new();
        for item in &self.infobox {
            if !matches!(item.key.trim(), "别名" | "別名") {
                continue;
            }
            match &item.value {
                InfoboxValue::Text(text) => push_alias(&mut aliases, text),
                InfoboxValue::Entries(entries) => {
                    for entry in entries {
                        push_alias(&mut aliases, &entry.v);
                    }
                }
                InfoboxValue::Missing | InfoboxValue::Other(_) => {}
            }
        }
        aliases.retain(|alias| alias != self.name.trim() && alias != self.name_cn.trim());
        aliases
    }

    pub fn infobox_map(&self) -> BTreeMap<String, String> {
        let mut map = BTreeMap::new();
        for item in &self.infobox {
            let key = item.key.trim();
            if key.is_empty() {
                continue;
            }
            let value = match &item.value {
                InfoboxValue::Text(text) => text.trim().to_owned(),
                InfoboxValue::Entries(entries) => entries
                    .iter()
                    .map(|entry| entry.v.trim())
                    .filter(|entry| !entry.is_empty())
                    .collect::<Vec<_>>()
                    .join(" / "),
                InfoboxValue::Other(serde_json::Value::String(text)) => text.trim().to_owned(),
                InfoboxValue::Missing | InfoboxValue::Other(_) => String::new(),
            };
            if !value.is_empty() {
                map.insert(key.to_owned(), value);
            }
        }
        map
    }

    pub fn needs_rating_refresh(&self) -> bool {
        self.rating.total > 0 && !self.rating.has_counts()
    }
}

fn push_alias(aliases: &mut Vec<String>, value: &str) {
    let value = value.trim();
    if !value.is_empty() && !aliases.iter().any(|alias| alias == value) {
        aliases.push(value.to_owned());
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InfoboxItem {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub value: InfoboxValue,
}

/// Bangumi infobox 的 `value` 可能是字符串，也可能是 `[{"v": "..."}]`。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(untagged)]
pub enum InfoboxValue {
    #[default]
    Missing,
    Text(String),
    Entries(Vec<InfoboxEntry>),
    Other(serde_json::Value),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InfoboxEntry {
    #[serde(default)]
    pub v: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Episode {
    #[serde(default)]
    pub id: i32,
    #[serde(default)]
    pub subject_id: i32,
    #[serde(default, rename = "type")]
    pub ep_type: i32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub name_cn: String,
    #[serde(default)]
    pub sort: f64,
    #[serde(default)]
    pub ep: f64,
    #[serde(default)]
    pub airdate: Option<String>,
    #[serde(default)]
    pub duration: Option<String>,
    #[serde(default)]
    pub desc: Option<String>,
    #[serde(default)]
    pub duration_seconds: i32,
    #[serde(default)]
    pub collection_status: i32,
}

impl Episode {
    pub fn title(&self) -> &str {
        if self.name_cn.trim().is_empty() {
            &self.name
        } else {
            &self.name_cn
        }
    }

    pub fn number(&self) -> String {
        let value = if self.ep > 0.0 { self.ep } else { self.sort };
        if value.fract() == 0.0 {
            format!("{value:.0}")
        } else {
            format!("{value:.1}")
        }
    }

    pub fn type_label(&self) -> &'static str {
        match self.ep_type {
            0 => "本篇",
            1 => "SP",
            2 => "OP",
            3 => "ED",
            4 => "预告",
            5 => "MAD",
            _ => "其他",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UserCollection {
    #[serde(default)]
    pub subject_id: i32,
    #[serde(default)]
    pub subject_type: i32,
    #[serde(default)]
    pub rate: i32,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default, rename = "type")]
    pub collection_type: i32,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub ep_status: i32,
    #[serde(default)]
    pub vol_status: i32,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub subject: Option<SubjectSummary>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct User {
    #[serde(default)]
    pub id: i32,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub nickname: String,
    #[serde(default)]
    pub avatar: Images,
    #[serde(default)]
    pub sign: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page<T> {
    #[serde(default)]
    pub total: i32,
    #[serde(default)]
    pub limit: i32,
    #[serde(default)]
    pub offset: i32,
    #[serde(default)]
    pub data: Vec<T>,
}

impl<T> Default for Page<T> {
    fn default() -> Self {
        Self {
            total: 0,
            limit: 0,
            offset: 0,
            data: Vec::new(),
        }
    }
}

/// 日历按星期分组，与搜索分页的字段形状不同；保留新番更新表需要的卡片字段。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CalendarDay {
    #[serde(default)]
    pub weekday: Weekday,
    #[serde(default)]
    pub items: Vec<CalendarSubject>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Weekday {
    #[serde(default)]
    pub id: i32,
    #[serde(default)]
    pub cn: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CalendarSubject {
    #[serde(default)]
    pub id: i32,
    #[serde(default, rename = "type")]
    pub subject_type: i32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub name_cn: String,
    #[serde(default)]
    pub air_date: String,
    #[serde(default)]
    pub eps: i32,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub images: Images,
    #[serde(default)]
    pub rating: Rating,
    #[serde(default)]
    pub nsfw: bool,
}

/// 新番更新表按星期展示的放送日；条目复用通用卡片结构，QML 不需要再映射字段。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScheduleDay {
    #[serde(default)]
    pub weekday: Weekday,
    #[serde(default)]
    pub items: Vec<SubjectCard>,
}

impl From<&CalendarDay> for ScheduleDay {
    fn from(day: &CalendarDay) -> Self {
        Self {
            weekday: day.weekday.clone(),
            items: day.items.iter().map(SubjectCard::from).collect(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubjectCard {
    #[serde(default)]
    pub id: i32,
    #[serde(default)]
    pub subject_type: i32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub name_cn: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub cover: String,
    #[serde(default)]
    pub score: f64,
    #[serde(default)]
    pub rank: i32,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub eps: i32,
    #[serde(default)]
    pub collection_total: i32,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub nsfw: bool,
    /// 放送状态：`finished` 已完结、`airing` 放送中、`upcoming` 未开播；
    /// 日期或话数无法判断时为空串。
    #[serde(default)]
    pub air_status: String,
    /// 本条动画在当前本机周内的放送时刻（Unix 秒）。只有新番更新表会填，
    /// AniList 匹配不到时省略，页面归入「时间待定」。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub air_at: Option<i64>,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub air_episode: i32,
    /// 本周是否确实有一集在该 `air_at` 播出；false 表示只是按固定档期
    /// 投回本周的时间轴位置，本周没有匹配到实际放送记录。
    #[serde(default, skip_serializing_if = "is_false")]
    pub air_this_week: bool,
}

fn is_zero_i32(value: &i32) -> bool {
    *value == 0
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl From<&SubjectSummary> for SubjectCard {
    fn from(subject: &SubjectSummary) -> Self {
        let (score, rank) = match subject.rating.as_ref() {
            Some(rating) => (rating.score, rating.rank),
            None => (subject.score, subject.rank),
        };
        let date = subject.date.clone().unwrap_or_default();
        let air_status = air_status_at(&date, subject.eps, &today_local_date()).to_owned();
        Self {
            id: subject.id,
            subject_type: subject.subject_type,
            name: subject.name.clone(),
            name_cn: subject.name_cn.clone(),
            title: subject.title().to_owned(),
            cover: subject.images.card().to_owned(),
            score,
            rank,
            date,
            platform: subject.platform.clone(),
            eps: subject.eps,
            collection_total: subject.collection_total,
            summary: subject.short_summary.clone(),
            nsfw: subject.nsfw,
            air_status,
            air_at: None,
            air_episode: 0,
            air_this_week: false,
        }
    }
}

impl From<&CalendarSubject> for SubjectCard {
    fn from(subject: &CalendarSubject) -> Self {
        let title = if subject.name_cn.trim().is_empty() {
            subject.name.clone()
        } else {
            subject.name_cn.clone()
        };
        let date = subject.air_date.clone();
        let air_status = air_status_at(&date, subject.eps, &today_local_date()).to_owned();
        Self {
            id: subject.id,
            subject_type: subject.subject_type,
            name: subject.name.clone(),
            name_cn: subject.name_cn.clone(),
            title,
            cover: subject.images.card().to_owned(),
            score: subject.rating.score,
            rank: subject.rating.rank,
            date,
            platform: subject.platform.clone(),
            eps: subject.eps,
            collection_total: subject.rating.total,
            summary: String::new(),
            nsfw: subject.nsfw,
            air_status,
            air_at: None,
            air_episode: 0,
            air_this_week: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionCard {
    #[serde(flatten)]
    pub subject: SubjectCard,
    #[serde(default)]
    pub ep_status: i32,
    #[serde(default)]
    pub collection_type: i32,
    #[serde(default)]
    pub rate: i32,
    #[serde(default)]
    pub updated_at: String,
}

impl TryFrom<&UserCollection> for CollectionCard {
    type Error = ();

    fn try_from(item: &UserCollection) -> Result<Self, Self::Error> {
        let subject = item.subject.as_ref().ok_or(())?;
        Ok(Self {
            subject: SubjectCard::from(subject),
            ep_status: item.ep_status,
            collection_type: item.collection_type,
            rate: item.rate,
            updated_at: item.updated_at.clone().unwrap_or_default(),
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct EpisodeItem {
    pub id: i32,
    pub ep_type: i32,
    pub type_label: String,
    pub number: String,
    pub ep: f64,
    pub sort: f64,
    pub name: String,
    pub name_cn: String,
    pub title: String,
    pub airdate: String,
    pub duration: String,
    pub desc: String,
    /// AniList 分集缩略图；只有本篇可能有，且可能为空。
    #[serde(default)]
    pub thumbnail: String,
}

impl From<&Episode> for EpisodeItem {
    fn from(episode: &Episode) -> Self {
        Self {
            id: episode.id,
            ep_type: episode.ep_type,
            type_label: episode.type_label().to_owned(),
            number: episode.number(),
            ep: episode.ep,
            sort: episode.sort,
            name: episode.name.clone(),
            name_cn: episode.name_cn.clone(),
            title: episode.title().to_owned(),
            airdate: episode.airdate.clone().unwrap_or_default(),
            duration: episode.duration.clone().unwrap_or_default(),
            desc: episode.desc.clone().unwrap_or_default(),
            thumbnail: String::new(),
        }
    }
}

/// 章节吐槽箱（新站私有接口）。只读：回复平铺在 `replies` 里。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EpisodeComment {
    #[serde(default)]
    pub id: i32,
    #[serde(default, rename = "relatedID")]
    pub related_id: i32,
    #[serde(default, rename = "createdAt")]
    pub created_at: i64,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub replies: Vec<EpisodeComment>,
    #[serde(default)]
    pub user: CommentUser,
    #[serde(default)]
    pub reactions: Vec<CommentReaction>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CommentUser {
    #[serde(default)]
    pub id: i32,
    #[serde(default)]
    pub nickname: String,
    #[serde(default)]
    pub avatar: CommentAvatar,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CommentAvatar {
    #[serde(default)]
    pub medium: String,
    #[serde(default)]
    pub small: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CommentReaction {
    #[serde(default)]
    pub value: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommentReplyItem {
    pub id: i32,
    pub nickname: String,
    pub avatar: String,
    pub date: String,
    pub content: String,
    pub likes: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommentItem {
    pub id: i32,
    pub nickname: String,
    pub avatar: String,
    pub date: String,
    pub content: String,
    pub likes: i32,
    pub replies: Vec<CommentReplyItem>,
}

impl From<&EpisodeComment> for CommentItem {
    fn from(comment: &EpisodeComment) -> Self {
        Self {
            id: comment.id,
            nickname: if comment.user.nickname.trim().is_empty() {
                "匿名".to_owned()
            } else {
                comment.user.nickname.clone()
            },
            avatar: comment.user.avatar.small.clone(),
            date: local_date_from_unix(comment.created_at),
            content: comment.content.trim().to_owned(),
            likes: comment
                .reactions
                .iter()
                .map(|reaction| reaction.value)
                .sum(),
            replies: comment
                .replies
                .iter()
                .filter(|reply| !reply.content.trim().is_empty())
                .map(|reply| CommentReplyItem {
                    id: reply.id,
                    nickname: if reply.user.nickname.trim().is_empty() {
                        "匿名".to_owned()
                    } else {
                        reply.user.nickname.clone()
                    },
                    avatar: reply.user.avatar.small.clone(),
                    date: local_date_from_unix(reply.created_at),
                    content: reply.content.trim().to_owned(),
                    likes: reply.reactions.iter().map(|reaction| reaction.value).sum(),
                })
                .collect(),
        }
    }
}

/// 吐槽时间只显示日期，够用且不会因为时区把“昨天”算错。
pub(crate) fn local_date_from_unix(seconds: i64) -> String {
    if seconds <= 0 {
        return String::new();
    }
    let stamp = seconds as libc::time_t;
    let mut value = std::mem::MaybeUninit::<libc::tm>::uninit();
    let result = unsafe { libc::localtime_r(&stamp, value.as_mut_ptr()) };
    if result.is_null() {
        return String::new();
    }
    let value = unsafe { value.assume_init() };
    format!(
        "{:04}-{:02}-{:02}",
        value.tm_year + 1900,
        value.tm_mon + 1,
        value.tm_mday
    )
}

/// 本机当天日期，格式与 Bangumi 日期字段一致（`YYYY-MM-DD`）。
pub(crate) fn today_local_date() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    local_date_from_unix(seconds)
}

/// 按首播日期与话数推断放送状态，供封面角标使用：
/// - `upcoming`：首播日期晚于今天、日期缺失/非法或话数未知（视为尚未放送）；
/// - `finished`：按每周一集推算的末集日期早于今天；
/// - `airing`：首播已过且末集日未过（完结日当天仍算放送中）。
///
/// 分割放送、停播、长篇未标话数等情况可能不准，未开播后会在首播日自动转状态。
pub(crate) fn air_status_at(date: &str, eps: i32, today: &str) -> &'static str {
    let Some(current) = parse_date_days(today) else {
        return "upcoming";
    };
    let Some(start) = parse_date_days(date) else {
        return "upcoming";
    };
    if start > current {
        return "upcoming";
    }
    if eps <= 0 {
        return "upcoming";
    }
    let last_episode = start + i64::from(eps - 1) * 7;
    if last_episode < current {
        "finished"
    } else {
        "airing"
    }
}

/// 按每周一集推算的末集日期是否不早于 `cutoff`（含当天）。
/// 日期或话数无法判断时返回 false。
pub(crate) fn air_ends_on_or_after(date: &str, eps: i32, cutoff: &str) -> bool {
    if eps <= 0 {
        return false;
    }
    let Some(start) = parse_date_days(date) else {
        return false;
    };
    let Some(cutoff) = parse_date_days(cutoff) else {
        return false;
    };
    start + i64::from(eps - 1) * 7 >= cutoff
}

fn parse_date_days(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let digits = |range: std::ops::Range<usize>| -> Option<i64> {
        let mut value = 0_i64;
        for &byte in &bytes[range] {
            if !byte.is_ascii_digit() {
                return None;
            }
            value = value * 10 + i64::from(byte - b'0');
        }
        Some(value)
    };
    let year = digits(0..4)?;
    let month = digits(5..7)?;
    let day = digits(8..10)?;
    if year < 1 || !(1..=12).contains(&month) || day < 1 {
        return None;
    }
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => return None,
    };
    if day > max_day {
        return None;
    }
    Some(days_from_civil(year, month, day))
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = (if year >= 0 { year } else { year - 399 }) / 400;
    let year_of_era = year - era * 400;
    let month_index = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[derive(Debug, Clone, Serialize)]
pub struct SubjectView {
    pub id: i32,
    pub name: String,
    pub name_cn: String,
    pub title: String,
    pub cover: String,
    pub summary: String,
    pub date: String,
    pub platform: String,
    pub score: f64,
    pub rank: i32,
    pub rating_total: i32,
    pub eps: i32,
    pub total_episodes: i32,
    pub tags: Vec<String>,
    pub meta_tags: Vec<String>,
    pub aliases: Vec<String>,
    pub collection: CollectionCounts,
    pub rating_counts: Vec<i32>,
    pub infobox: BTreeMap<String, String>,
    pub nsfw: bool,
}

impl From<&SubjectDetail> for SubjectView {
    fn from(subject: &SubjectDetail) -> Self {
        Self {
            id: subject.id,
            name: subject.name.clone(),
            name_cn: subject.name_cn.clone(),
            title: subject.title().to_owned(),
            cover: subject.images.cover().to_owned(),
            summary: subject.summary.clone(),
            date: subject.date.clone().unwrap_or_default(),
            platform: subject.platform.clone().unwrap_or_default(),
            score: subject.rating.score,
            rank: subject.rating.rank,
            rating_total: subject.rating.total,
            eps: subject.eps,
            total_episodes: subject.total_episodes,
            tags: subject.tags.iter().map(|tag| tag.name.clone()).collect(),
            meta_tags: subject.meta_tags.clone(),
            aliases: subject.aliases(),
            collection: subject.collection.clone(),
            rating_counts: subject.rating.distribution(),
            infobox: subject.infobox_map(),
            nsfw: subject.nsfw,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubjectCharacter {
    pub id: i32,
    pub name: String,
    pub name_cn: String,
    pub role: i32,
    pub avatar: String,
    pub casts: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubjectRelationItem {
    #[serde(flatten)]
    pub subject: SubjectCard,
    pub relation: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubjectRecItem {
    #[serde(flatten)]
    pub subject: SubjectCard,
    /// 归一化到 0..=100 的相似度百分比。
    pub sim: i32,
    pub count: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_search_page_with_missing_optional_fields() {
        let page: Page<SubjectSummary> = serde_json::from_str(
            r#"{
                "total": 1,
                "limit": 24,
                "offset": 0,
                "data": [{
                    "id": 328609,
                    "type": 2,
                    "name": "ぼっち・ざ・ろっく！",
                    "name_cn": "孤独摇滚！",
                    "short_summary": "test",
                    "images": {"common": "https://example.invalid/cover.jpg"},
                    "eps": 12,
                    "collection_total": 100,
                    "score": 8.6,
                    "rank": 123
                }]
            }"#,
        )
        .expect("search page");

        assert_eq!(page.total, 1);
        assert_eq!(page.data[0].title(), "孤独摇滚！");
        assert_eq!(
            page.data[0].images.card(),
            "https://example.invalid/cover.jpg"
        );
        assert_eq!(
            page.data[0].images.cover(),
            "https://example.invalid/cover.jpg"
        );
        assert!(!page.data[0].nsfw);
    }

    #[test]
    fn propagates_nsfw_flag_to_subject_cards_and_detail_views() {
        let summary = SubjectSummary {
            id: 42,
            nsfw: true,
            ..SubjectSummary::default()
        };
        assert!(SubjectCard::from(&summary).nsfw);

        let detail = SubjectDetail {
            id: 42,
            nsfw: true,
            ..SubjectDetail::default()
        };
        assert!(SubjectView::from(&detail).nsfw);
    }

    #[test]
    fn parses_collection_with_null_comment_and_unknown_type() {
        let page: Page<UserCollection> = serde_json::from_str(
            r#"{
                "total": 1,
                "data": [{
                    "subject_id": 1,
                    "subject_type": 2,
                    "rate": 0,
                    "type": 99,
                    "comment": null,
                    "tags": [],
                    "ep_status": 3,
                    "vol_status": 0,
                    "updated_at": "2026-01-01T00:00:00+08:00",
                    "private": false,
                    "subject": {"id": 1, "name": "a", "name_cn": "", "images": {}}
                }]
            }"#,
        )
        .expect("collection page");

        let card = CollectionCard::try_from(&page.data[0]).expect("card");
        assert_eq!(card.subject.title, "a");
        assert_eq!(card.ep_status, 3);
        assert_eq!(card.collection_type, 99);
    }

    #[test]
    fn parses_episode_without_duration_seconds() {
        let page: Page<Episode> = serde_json::from_str(
            r#"{
                "total": 1,
                "data": [{
                    "id": 1128641,
                    "subject_id": 328609,
                    "type": 0,
                    "name": "転がるぼっち",
                    "name_cn": "翻转孤独",
                    "sort": 1,
                    "ep": 1,
                    "airdate": "2022-10-08",
                    "duration": "00:23:40"
                }]
            }"#,
        )
        .expect("episode page");

        assert_eq!(page.data[0].number(), "1");
        assert_eq!(page.data[0].type_label(), "本篇");
        assert_eq!(page.data[0].title(), "翻转孤独");
    }

    #[test]
    fn maps_calendar_subject_to_card() {
        let days: Vec<CalendarDay> = serde_json::from_str(
            r#"[{
                "weekday": {"id": 5, "cn": "星期五"},
                "items": [{
                    "id": 390200,
                    "type": 2,
                    "name": "サンプル",
                    "name_cn": "",
                    "air_date": "2026-10-05",
                    "eps": 12,
                    "platform": "TV",
                    "images": {"common": "https://example.invalid/cal.jpg"},
                    "rating": {"total": 42, "score": 7.8, "rank": 123}
                }]
            }]"#,
        )
        .expect("calendar days");

        assert_eq!(days[0].weekday.cn, "星期五");
        let card = SubjectCard::from(&days[0].items[0]);
        assert_eq!(card.title, "サンプル");
        assert_eq!(card.cover, "https://example.invalid/cal.jpg");
        assert_eq!(card.score, 7.8);
        assert_eq!(card.date, "2026-10-05");
        assert_eq!(card.eps, 12);
        assert_eq!(card.platform, "TV");
        assert_eq!(card.rank, 123);
        assert_eq!(card.collection_total, 42);
    }

    #[test]
    fn prefers_nested_rating_from_search_and_browse_apis() {
        let page: Page<SubjectSummary> = serde_json::from_str(
            r#"{
                "total": 1,
                "data": [{
                    "id": 328609,
                    "type": 2,
                    "name": "ぼっち・ざ・ろっく！",
                    "name_cn": "孤独摇滚！",
                    "rating": {"score": 8.4, "rank": 73, "total": 41620}
                }]
            }"#,
        )
        .expect("search page");

        let card = SubjectCard::from(&page.data[0]);
        assert_eq!(card.score, 8.4);
        assert_eq!(card.rank, 73);
    }

    #[test]
    fn parses_infobox_aliases_and_skips_primary_titles() {
        let detail: SubjectDetail = serde_json::from_str(
            r#"{
                "id": 400602,
                "name": "葬送のフリーレン",
                "name_cn": "葬送的芙莉莲",
                "infobox": [
                    {"key": "中文名", "value": "葬送的芙莉莲"},
                    {"key": "别名", "value": [
                        {"v": "葬送的芙莉莲"},
                        {"v": "Frieren: Beyond Journey's End"},
                        {"v": "Sousou no Frieren"},
                        {"v": "Sousou no Frieren"}
                    ]},
                    {"key": "别名", "value": "Frieren"},
                    {"key": "话数", "value": 28}
                ]
            }"#,
        )
        .expect("subject detail");

        assert_eq!(
            detail.aliases(),
            vec![
                "Frieren: Beyond Journey's End",
                "Sousou no Frieren",
                "Frieren"
            ]
        );
        let view = SubjectView::from(&detail);
        assert_eq!(view.aliases, detail.aliases());
    }

    #[test]
    fn rating_count_accepts_private_array_and_public_object() {
        let private: Rating = serde_json::from_str(
            r#"{"rank":1,"total":55,"score":8.0,"count":[1,2,3,4,5,6,7,8,9,10]}"#,
        )
        .expect("private rating");
        assert_eq!(private.distribution(), vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);

        let offset: Rating = serde_json::from_str(
            r#"{"rank":1,"total":55,"score":8.0,"count":[0,1,2,3,4,5,6,7,8,9,10]}"#,
        )
        .expect("offset rating");
        assert_eq!(offset.distribution(), vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);

        let public: Rating = serde_json::from_str(
            r#"{"rank":1,"total":15,"score":7.5,"count":{"1":1,"2":2,"3":3,"4":4,"5":5,"6":0,"7":0,"8":0,"9":0,"10":0}}"#,
        )
        .expect("public rating");
        assert_eq!(public.distribution(), vec![1, 2, 3, 4, 5, 0, 0, 0, 0, 0]);

        let missing: Rating =
            serde_json::from_str(r#"{"rank":1,"total":1,"score":7.0}"#).expect("missing count");
        assert_eq!(missing.distribution(), vec![0; 10]);

        let short: Rating =
            serde_json::from_str(r#"{"rank":1,"total":3,"score":7.0,"count":[2,1]}"#)
                .expect("short count");
        assert_eq!(short.distribution(), vec![2, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn rating_refresh_flag_detects_old_cache_without_counts() {
        let old: SubjectDetail = serde_json::from_str(
            r#"{"id":630160,"rating":{"rank":6369,"total":620,"score":6.28}}"#,
        )
        .expect("old detail");
        assert!(!old.rating.has_counts());
        assert!(old.needs_rating_refresh());

        let zero_count: SubjectDetail = serde_json::from_str(
            r#"{"id":1,"rating":{"rank":1,"total":10,"score":7.0,"count":[0,0,0,0,0,0,0,0,0,0]}}"#,
        )
        .expect("zero count detail");
        assert!(zero_count.needs_rating_refresh());

        let fresh: SubjectDetail = serde_json::from_str(
            r#"{"id":2,"rating":{"rank":1,"total":3,"score":7.0,"count":[0,1,2,0,0,0,0,0,0,0]}}"#,
        )
        .expect("fresh detail");
        assert!(fresh.rating.has_counts());
        assert!(!fresh.needs_rating_refresh());

        let no_ratings: SubjectDetail =
            serde_json::from_str(r#"{"id":3,"rating":{"rank":0,"total":0,"score":0.0}}"#)
                .expect("no ratings");
        assert!(!no_ratings.needs_rating_refresh());

        let view = SubjectView::from(&fresh);
        assert_eq!(view.rating_counts[1], 1);
        assert_eq!(view.rating_counts[2], 2);
    }

    #[test]
    fn character_avatar_prefers_small_portrait_and_falls_back() {
        let portrait = Images {
            small: "https://example.invalid/small.jpg".to_owned(),
            grid: "https://example.invalid/grid.jpg".to_owned(),
            medium: "https://example.invalid/medium.jpg".to_owned(),
            ..Images::default()
        };
        assert_eq!(portrait.avatar(), "https://example.invalid/small.jpg");

        let grid_only = Images {
            grid: "https://example.invalid/grid.jpg".to_owned(),
            medium: "https://example.invalid/medium.jpg".to_owned(),
            ..Images::default()
        };
        assert_eq!(grid_only.avatar(), "https://example.invalid/grid.jpg");

        let medium_only = Images {
            medium: "https://example.invalid/medium.jpg".to_owned(),
            ..Images::default()
        };
        assert_eq!(medium_only.avatar(), "https://example.invalid/medium.jpg");
    }

    #[test]
    fn subject_cards_keep_subject_type() {
        let page: Page<SubjectSummary> =
            serde_json::from_str(r#"{"total":1,"data":[{"id":1,"type":2,"name":"Anime"}]}"#)
                .expect("summary page");
        assert_eq!(SubjectCard::from(&page.data[0]).subject_type, 2);

        let days: Vec<CalendarDay> = serde_json::from_str(
            r#"[{"weekday":{"id":1,"cn":""},"items":[{"id":2,"type":1,"name":"Book"}]}]"#,
        )
        .expect("calendar");
        assert_eq!(SubjectCard::from(&days[0].items[0]).subject_type, 1);
    }

    #[test]
    fn infobox_map_joins_entries_and_skips_empty_values() {
        let detail: SubjectDetail = serde_json::from_str(
            r#"{
                "id": 1,
                "infobox": [
                    {"key": "中文名", "value": "示例"},
                    {"key": "别名", "value": [{"v": "A"}, {"v": ""}, {"v": "B"}]},
                    {"key": "空项", "value": ""},
                    {"key": "空条目", "value": [{"v": "  "}]},
                    {"key": "话数", "value": 12}
                ]
            }"#,
        )
        .expect("subject detail");

        let infobox = detail.infobox_map();
        assert_eq!(infobox.get("中文名").map(String::as_str), Some("示例"));
        assert_eq!(infobox.get("别名").map(String::as_str), Some("A / B"));
        assert!(!infobox.contains_key("空项"));
        assert!(!infobox.contains_key("空条目"));
        assert!(!infobox.contains_key("话数"));

        let view = SubjectView::from(&detail);
        assert_eq!(view.infobox, infobox);
        assert_eq!(view.rating_counts.len(), 10);
    }

    #[test]
    fn relation_and_rec_items_roundtrip_flat_json() {
        let relation: SubjectRelationItem =
            serde_json::from_str(r#"{"id":1,"title":"示例","relation":"前传"}"#).expect("relation");
        assert_eq!(relation.subject.id, 1);
        assert_eq!(relation.relation, "前传");
        let rec: SubjectRecItem =
            serde_json::from_str(r#"{"id":2,"title":"推荐","sim":80,"count":3}"#).expect("rec");
        assert_eq!(rec.subject.title, "推荐");
        assert_eq!(rec.sim, 80);
    }

    #[test]
    fn air_status_tracks_start_date_and_episode_count() {
        assert_eq!(air_status_at("2026-11-20", 12, "2026-11-16"), "upcoming");
        assert_eq!(air_status_at("2026-11-16", 1, "2026-11-16"), "airing");
        assert_eq!(air_status_at("2026-11-02", 12, "2026-11-16"), "airing");
        assert_eq!(air_status_at("2026-10-01", 2, "2026-10-07"), "airing");
        assert_eq!(air_status_at("2026-10-01", 2, "2026-10-08"), "airing");
        assert_eq!(air_status_at("2026-10-01", 2, "2026-10-09"), "finished");
        assert_eq!(air_status_at("2026-10-01", 0, "2026-10-09"), "upcoming");
        assert_eq!(air_status_at("", 12, "2026-11-16"), "upcoming");
        assert_eq!(air_status_at("0000-00-00", 0, "2026-11-16"), "upcoming");
        assert_eq!(air_status_at("0000-00-00", 12, "2026-11-16"), "upcoming");
        assert_eq!(air_status_at("2026-13-01", 12, "2026-11-16"), "upcoming");
        assert_eq!(air_status_at("2026-02-30", 12, "2026-11-16"), "upcoming");
        assert_eq!(air_status_at("2023-02-29", 12, "2026-11-16"), "upcoming");
    }

    #[test]
    fn air_ends_on_or_after_checks_final_episode_date() {
        assert!(air_ends_on_or_after("2026-10-07", 13, "2026-12-28"));
        assert!(air_ends_on_or_after("2026-10-07", 13, "2026-12-30"));
        assert!(!air_ends_on_or_after("2026-10-07", 13, "2026-12-31"));
        assert!(!air_ends_on_or_after("2026-10-07", 0, "2026-12-28"));
        assert!(!air_ends_on_or_after("bad", 13, "2026-12-28"));
    }

    #[test]
    fn air_status_handles_year_boundary_and_leap_day() {
        assert_eq!(air_status_at("2024-02-29", 1, "2024-02-29"), "airing");
        assert_eq!(air_status_at("2024-02-29", 1, "2024-03-01"), "finished");
        assert_eq!(air_status_at("2026-12-21", 3, "2027-01-04"), "airing");
        assert_eq!(air_status_at("2026-12-21", 3, "2027-01-05"), "finished");
    }

    #[test]
    fn subject_cards_carry_air_status() {
        let finished = SubjectSummary {
            date: Some("2000-01-01".to_owned()),
            eps: 1,
            ..SubjectSummary::default()
        };
        assert_eq!(SubjectCard::from(&finished).air_status, "finished");

        let upcoming = SubjectSummary {
            date: Some("2999-01-01".to_owned()),
            eps: 12,
            ..SubjectSummary::default()
        };
        assert_eq!(SubjectCard::from(&upcoming).air_status, "upcoming");

        let days: Vec<CalendarDay> = serde_json::from_str(
            r#"[{"weekday":{"id":1,"cn":""},"items":[{"id":2,"type":2,"name":"Anime","air_date":"2999-01-01"}]}]"#,
        )
        .expect("calendar");
        assert_eq!(SubjectCard::from(&days[0].items[0]).air_status, "upcoming");
    }
}
