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

/// 日历按星期分组，与搜索分页的字段形状不同；这里只取探索页需要的数据。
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
    pub images: Images,
    #[serde(default)]
    pub rating: Rating,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubjectCard {
    #[serde(default)]
    pub id: i32,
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
}

impl From<&SubjectSummary> for SubjectCard {
    fn from(subject: &SubjectSummary) -> Self {
        let (score, rank) = match subject.rating.as_ref() {
            Some(rating) => (rating.score, rating.rank),
            None => (subject.score, subject.rank),
        };
        Self {
            id: subject.id,
            name: subject.name.clone(),
            name_cn: subject.name_cn.clone(),
            title: subject.title().to_owned(),
            cover: subject.images.card().to_owned(),
            score,
            rank,
            date: subject.date.clone().unwrap_or_default(),
            platform: subject.platform.clone(),
            eps: subject.eps,
            collection_total: subject.collection_total,
            summary: subject.short_summary.clone(),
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
        Self {
            id: subject.id,
            name: subject.name.clone(),
            name_cn: subject.name_cn.clone(),
            title,
            cover: subject.images.card().to_owned(),
            score: subject.rating.score,
            rank: 0,
            date: subject.air_date.clone(),
            platform: String::new(),
            eps: 0,
            collection_total: subject.rating.total,
            summary: String::new(),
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
        }
    }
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
                    "images": {"common": "https://example.invalid/cal.jpg"},
                    "rating": {"total": 42, "score": 7.8}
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
}
