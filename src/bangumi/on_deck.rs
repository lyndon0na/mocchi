//! 首页「待看」计算。
//!
//! 输入是在看收藏、当前放送日历和剧集列表，输出两类条目：
//! - `update`：正在放送，且下一集已经播出但还没看；
//! - `waiting`：正在放送但已经追平，等下一集播出；
//! - `continue`：已不在本周放送日历里，但最近更新过收藏进度、还有没看的集。
//!
//! 这里只做纯计算，网络与缓存留在 worker，方便用固定日期做测试。

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::bangumi::airtime::AiringSchedule;
use crate::bangumi::model::{air_status_at, today_local_date, CollectionCard, Episode};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OnDeckItem {
    /// `update`：正在放送且有新集；`waiting`：已追平、等下一集；`continue`：
    /// 不在本周放送日历里但最近更新过进度、还有没看的集。
    pub kind: String,
    pub subject_id: i32,
    pub title: String,
    pub name: String,
    pub name_cn: String,
    pub cover: String,
    #[serde(default)]
    pub nsfw: bool,
    /// 放送状态：`finished` / `airing` / `upcoming`，无法判断时为空串。
    #[serde(default)]
    pub air_status: String,
    pub next_episode: f64,
    pub next_episode_number: String,
    pub next_episode_id: i32,
    /// 下一集的首播日期；`waiting` 条目据此提示「下周三更新」。
    /// 旧缓存没有这个字段，缺省为空串。
    #[serde(default)]
    pub next_airdate: String,
    /// 下一集的准确放送时刻（epoch 秒）。0 表示 AniList 没有可靠时刻，
    /// 首页回退到 `next_airdate` 的日期判断。
    #[serde(default)]
    pub next_airing_at: i64,
    /// 时间轴用的下一集：即使当前还有已播未看的集，也继续指向再下一集。
    /// 例如第 8 集已播但没看，首页待看显示第 8 集，时间轴显示第 9 集。
    #[serde(default)]
    pub upcoming_episode: f64,
    #[serde(default)]
    pub upcoming_episode_number: String,
    #[serde(default)]
    pub upcoming_airdate: String,
    #[serde(default)]
    pub upcoming_airing_at: i64,
    pub latest_aired_number: String,
    pub latest_airdate: String,
    pub unwatched: i32,
    pub total_episodes: i32,
    pub ep_status: i32,
    pub updated_at: String,
}

/// 首页「继续」用的积压条目：还在看、还没看完，但没有进首页待看。
///
/// 只依赖收藏卡片本身，不再拉剧集，避免为了补番列表额外请求网络。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BacklogItem {
    pub subject_id: i32,
    pub title: String,
    pub name: String,
    pub name_cn: String,
    pub cover: String,
    #[serde(default)]
    pub nsfw: bool,
    /// 放送状态：`finished` / `airing` / `upcoming`，无法判断时为空串。
    #[serde(default)]
    pub air_status: String,
    pub ep_status: i32,
    pub eps: i32,
    pub updated_at: String,
}

/// 只保留本篇；`ep` 和 `sort` 都缺失的占位集不参与计算。
pub(crate) fn main_episodes(episodes: &[Episode]) -> Vec<&Episode> {
    let mut main = episodes
        .iter()
        .filter(|episode| episode.ep_type == 0 && (episode.ep > 0.0 || episode.sort > 0.0))
        .collect::<Vec<_>>();
    main.sort_by(|left, right| {
        let left_sort = if left.sort > 0.0 { left.sort } else { left.ep };
        let right_sort = if right.sort > 0.0 {
            right.sort
        } else {
            right.ep
        };
        left_sort.total_cmp(&right_sort)
    });
    main
}

fn airdate_is_aired(episode: &Episode, today: &str) -> bool {
    episode
        .airdate
        .as_deref()
        .map(|airdate| airdate.is_empty() || airdate <= today)
        .unwrap_or(true)
}

fn schedule_airing_at(episode: &Episode, schedule: Option<&AiringSchedule>) -> Option<i64> {
    schedule
        .and_then(|schedule| schedule.airing_at(episode.ep))
        .or_else(|| schedule.and_then(|schedule| schedule.airing_at(episode.sort)))
}

fn is_aired(episode: &Episode, today: &str, schedule: Option<&AiringSchedule>, now: i64) -> bool {
    let airdate_aired = airdate_is_aired(episode, today);
    if now > 0 {
        if let Some(airing_at) = schedule_airing_at(episode, schedule) {
            // 改档后 Bangumi 日期可能晚于 AniList 的旧时刻，两者都到点才算已播。
            return airdate_aired && airing_at <= now;
        }
    }
    airdate_aired
}

fn has_future_episode(
    episodes: &[&Episode],
    today: &str,
    schedule: Option<&AiringSchedule>,
    now: i64,
) -> bool {
    episodes
        .iter()
        .any(|episode| !is_aired(episode, today, schedule, now))
}

/// 已播时刻与 Bangumi 日期冲突时不再返回旧时刻，让首页按日期等待。
fn display_airing_at(
    episode: &Episode,
    today: &str,
    schedule: Option<&AiringSchedule>,
    now: i64,
) -> i64 {
    let Some(airing_at) = schedule_airing_at(episode, schedule) else {
        return 0;
    };
    if now > 0 && airing_at <= now && !airdate_is_aired(episode, today) {
        return 0;
    }
    airing_at
}

fn is_recent(updated_at: &str, cutoff: &str) -> bool {
    let date = updated_at.get(0..10).unwrap_or("");
    !date.is_empty() && date >= cutoff
}

/// `calendar` 为 `None` 表示日历接口不可用，此时退回「还有未来集」判断。
#[cfg(test)]
pub fn build_on_deck(
    collections: &[CollectionCard],
    episodes: &HashMap<i32, Vec<Episode>>,
    calendar: Option<&HashSet<i32>>,
    today: &str,
    recent_cutoff: Option<&str>,
) -> Vec<OnDeckItem> {
    build_on_deck_at(
        collections,
        episodes,
        calendar,
        today,
        recent_cutoff,
        &HashMap::new(),
        0,
    )
}

/// 带 AniList 放送时刻的版本。`now` 是当前 epoch 秒；有时刻的集数按
/// `airingAt` 比较，没有时刻的集数仍回退到 `airdate <= today`。
pub fn build_on_deck_at(
    collections: &[CollectionCard],
    episodes: &HashMap<i32, Vec<Episode>>,
    calendar: Option<&HashSet<i32>>,
    today: &str,
    recent_cutoff: Option<&str>,
    airtimes: &HashMap<i32, AiringSchedule>,
    now: i64,
) -> Vec<OnDeckItem> {
    let mut seen = HashSet::new();
    let mut items = Vec::new();

    for collection in collections {
        let subject = &collection.subject;
        if !seen.insert(subject.id) {
            continue;
        }
        let Some(episode_list) = episodes.get(&subject.id) else {
            continue;
        };
        let main = main_episodes(episode_list);
        if main.is_empty() {
            continue;
        }

        let schedule = airtimes.get(&subject.id);
        // 可用日历时以本周放送表为准，未来集日期可能是停播前的旧排期。
        let airing = match calendar {
            Some(ids) => ids.contains(&subject.id),
            None => has_future_episode(&main, today, schedule, now),
        };
        let watched = collection.ep_status.max(0) as usize;
        let aired = main
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, episode)| is_aired(episode, today, schedule, now))
            .collect::<Vec<_>>();
        let next = main.get(watched);
        let (kind, latest, unwatched) = if airing {
            if !next.is_some_and(|episode| is_aired(episode, today, schedule, now)) {
                // 已追平：下一集还没播，或本篇已经全部看完。条目仍然保留，
                // 但标记为 `waiting`，让首页压住本机残留的旧进度卡。
                let Some((_, latest)) = aired.last() else {
                    continue;
                };
                ("waiting", *latest, 0)
            } else {
                let Some((_, latest)) = aired.iter().rev().find(|(index, _)| *index >= watched)
                else {
                    continue;
                };
                let unwatched = aired.iter().filter(|(index, _)| *index >= watched).count() as i32;
                ("update", *latest, unwatched)
            }
        } else {
            // 停播或完结番只保留「最近更新过状态」的条目：用户刚补过进度，
            // 但没看完；很久没动静的收藏不再占据首页。
            let recent =
                recent_cutoff.is_some_and(|cutoff| is_recent(&collection.updated_at, cutoff));
            if !recent || watched >= main.len() {
                continue;
            }
            let latest = *main.last().expect("main is not empty");
            ("continue", latest, (main.len() - watched) as i32)
        };
        let (next_episode, next_episode_number, next_episode_id) = match next {
            Some(episode) => (
                if episode.ep > 0.0 {
                    episode.ep
                } else {
                    episode.sort
                },
                episode.number(),
                episode.id,
            ),
            None => (0.0, String::new(), 0),
        };
        let next_airdate = next
            .and_then(|episode| episode.airdate.clone())
            .unwrap_or_default();
        let next_airing_at = next
            .map(|episode| display_airing_at(episode, today, schedule, now))
            .unwrap_or(0);
        // 时间轴不受「当前还有未看集」影响：取本篇里第一集尚未播出的。
        let upcoming = main
            .iter()
            .copied()
            .find(|episode| !is_aired(episode, today, schedule, now));
        let upcoming_episode = upcoming
            .map(|episode| {
                if episode.ep > 0.0 {
                    episode.ep
                } else {
                    episode.sort
                }
            })
            .unwrap_or(0.0);
        let upcoming_episode_number = upcoming.map(Episode::number).unwrap_or_default();
        let upcoming_airdate = upcoming
            .and_then(|episode| episode.airdate.clone())
            .unwrap_or_default();
        let upcoming_airing_at = upcoming
            .map(|episode| display_airing_at(episode, today, schedule, now))
            .unwrap_or(0);

        items.push(OnDeckItem {
            kind: kind.to_owned(),
            subject_id: subject.id,
            title: subject.title.clone(),
            name: subject.name.clone(),
            name_cn: subject.name_cn.clone(),
            cover: subject.cover.clone(),
            nsfw: subject.nsfw,
            air_status: air_status_at(&subject.date, subject.eps, today).to_owned(),
            next_episode,
            next_episode_number,
            next_episode_id,
            next_airdate,
            next_airing_at,
            upcoming_episode,
            upcoming_episode_number,
            upcoming_airdate,
            upcoming_airing_at,
            latest_aired_number: latest.number(),
            latest_airdate: latest.airdate.clone().unwrap_or_default(),
            unwatched,
            total_episodes: main.len() as i32,
            ep_status: collection.ep_status,
            updated_at: collection.updated_at.clone(),
        });
    }

    items.sort_by(|left, right| {
        right
            .latest_airdate
            .cmp(&left.latest_airdate)
            .then_with(|| right.updated_at.cmp(&left.updated_at))
            .then_with(|| left.subject_id.cmp(&right.subject_id))
    });
    items
}

/// 在看里没有进入首页待看/等更新的条目。
///
/// 集数未知的条目无法判断剩余进度，直接跳过；已看完的也一并返回，
/// 由首页「继续」单独显示在「已看完」分区并允许移至「看过」。
pub fn build_backlog(collections: &[CollectionCard], on_deck: &[OnDeckItem]) -> Vec<BacklogItem> {
    let shown = on_deck
        .iter()
        .map(|item| item.subject_id)
        .collect::<HashSet<_>>();
    let today = today_local_date();
    let mut seen = HashSet::new();
    let mut items = collections
        .iter()
        .filter(|collection| {
            collection.subject.eps > 0
                && !shown.contains(&collection.subject.id)
                && seen.insert(collection.subject.id)
        })
        .map(|collection| BacklogItem {
            subject_id: collection.subject.id,
            title: collection.subject.title.clone(),
            name: collection.subject.name.clone(),
            name_cn: collection.subject.name_cn.clone(),
            cover: collection.subject.cover.clone(),
            nsfw: collection.subject.nsfw,
            air_status: air_status_at(
                &collection.subject.date,
                collection.subject.eps,
                &today,
            )
            .to_owned(),
            ep_status: collection.ep_status.max(0),
            eps: collection.subject.eps,
            updated_at: collection.updated_at.clone(),
        })
        .collect::<Vec<_>>();
    items.sort_by(|left, right| {
        right
            .updated_at
            .cmp(&left.updated_at)
            .then_with(|| left.subject_id.cmp(&right.subject_id))
    });
    items
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::bangumi::model::{SubjectCard, SubjectSummary};

    fn collection(id: i32, ep_status: i32, updated_at: &str) -> CollectionCard {
        CollectionCard {
            subject: SubjectCard::from(&SubjectSummary {
                id,
                name: format!("name-{id}"),
                name_cn: format!("标题-{id}"),
                eps: 12,
                ..SubjectSummary::default()
            }),
            ep_status,
            collection_type: 3,
            rate: 0,
            updated_at: updated_at.to_owned(),
        }
    }

    fn dated_collection(
        id: i32,
        ep_status: i32,
        updated_at: &str,
        date: &str,
        eps: i32,
    ) -> CollectionCard {
        CollectionCard {
            subject: SubjectCard::from(&SubjectSummary {
                id,
                name: format!("name-{id}"),
                name_cn: format!("标题-{id}"),
                date: Some(date.to_owned()),
                eps,
                ..SubjectSummary::default()
            }),
            ep_status,
            collection_type: 3,
            rate: 0,
            updated_at: updated_at.to_owned(),
        }
    }

    fn episode(id: i32, number: f64, airdate: &str) -> Episode {
        Episode {
            id,
            subject_id: 1,
            ep_type: 0,
            ep: number,
            sort: number,
            airdate: Some(airdate.to_owned()),
            ..Episode::default()
        }
    }

    fn today() -> &'static str {
        "2026-11-16"
    }

    fn episodes(list: Vec<Episode>) -> HashMap<i32, Vec<Episode>> {
        HashMap::from([(1, list)])
    }

    fn calendar(id: i32) -> HashSet<i32> {
        HashSet::from([id])
    }

    fn schedule(id: i32, pairs: &[(i32, i64)]) -> HashMap<i32, AiringSchedule> {
        HashMap::from([(
            id,
            AiringSchedule {
                media_id: 900,
                nodes: pairs.iter().copied().collect::<BTreeMap<_, _>>(),
                episode_count: 12,
                fetched_at: 0,
            },
        )])
    }

    #[test]
    fn keeps_show_with_new_aired_episode() {
        let list = vec![
            episode(1, 1.0, "2026-11-02"),
            episode(2, 2.0, "2026-11-09"),
            episode(3, 3.0, "2026-11-23"),
        ];
        let items = build_on_deck(
            &[collection(1, 1, "2026-11-15T10:00:00+08:00")],
            &episodes(list),
            Some(&calendar(1)),
            today(),
            None,
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].next_episode, 2.0);
        assert_eq!(items[0].next_episode_id, 2);
        assert_eq!(items[0].latest_aired_number, "2");
        assert_eq!(items[0].unwatched, 1);
    }

    #[test]
    fn update_item_points_the_timeline_at_the_next_unaired_episode() {
        let list = vec![
            episode(1, 1.0, "2026-11-02"),
            episode(2, 2.0, "2026-11-09"),
            episode(3, 3.0, "2026-11-23"),
        ];
        let items = build_on_deck(
            &[collection(1, 1, "2026-11-15T10:00:00+08:00")],
            &episodes(list),
            Some(&calendar(1)),
            today(),
            None,
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, "update");
        assert_eq!(items[0].next_episode, 2.0);
        assert_eq!(items[0].upcoming_episode, 3.0);
        assert_eq!(items[0].upcoming_episode_number, "3");
        assert_eq!(items[0].upcoming_airdate, "2026-11-23");
        assert_eq!(items[0].upcoming_airing_at, 0);
    }

    #[test]
    fn timeline_upcoming_uses_the_airing_schedule_when_available() {
        let list = vec![
            episode(1, 1.0, "2026-11-02"),
            episode(2, 2.0, "2026-11-09"),
            episode(3, 3.0, "2026-11-23"),
        ];
        let now = 1_800_000_000;
        let airtimes = schedule(1, &[(3, now + 7200)]);
        let items = build_on_deck_at(
            &[collection(1, 1, "2026-11-15T10:00:00+08:00")],
            &episodes(list),
            Some(&calendar(1)),
            today(),
            None,
            &airtimes,
            now,
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, "update");
        assert_eq!(items[0].upcoming_episode, 3.0);
        assert_eq!(items[0].upcoming_airing_at, now + 7200);
    }

    #[test]
    fn caught_up_show_waits_for_next_episode() {
        let list = vec![
            episode(1, 1.0, "2026-11-02"),
            episode(2, 2.0, "2026-11-09"),
            episode(3, 3.0, "2026-11-23"),
        ];
        let items = build_on_deck(
            &[collection(1, 2, "2026-11-15T10:00:00+08:00")],
            &episodes(list),
            Some(&calendar(1)),
            today(),
            None,
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, "waiting");
        assert_eq!(items[0].next_episode, 3.0);
        assert_eq!(items[0].next_airdate, "2026-11-23");
        assert_eq!(items[0].latest_aired_number, "2");
        assert_eq!(items[0].unwatched, 0);
    }

    #[test]
    fn today_episode_stays_waiting_until_its_airing_time() {
        let list = vec![
            episode(1, 1.0, "2026-11-02"),
            episode(2, 2.0, "2026-11-09"),
            episode(3, 3.0, "2026-11-16"),
        ];
        let now = 1_800_000_000;
        let airtimes = schedule(1, &[(3, now + 3600)]);
        let waiting = build_on_deck_at(
            &[collection(1, 2, "2026-11-15T10:00:00+08:00")],
            &episodes(list.clone()),
            Some(&calendar(1)),
            today(),
            None,
            &airtimes,
            now,
        );
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].kind, "waiting");
        assert_eq!(waiting[0].next_airing_at, now + 3600);

        let aired = build_on_deck_at(
            &[collection(1, 2, "2026-11-15T10:00:00+08:00")],
            &episodes(list),
            Some(&calendar(1)),
            today(),
            None,
            &airtimes,
            now + 7200,
        );
        assert_eq!(aired.len(), 1);
        assert_eq!(aired[0].kind, "update");
        assert_eq!(aired[0].next_episode, 3.0);
        assert_eq!(aired[0].unwatched, 1);
    }

    #[test]
    fn missing_airtime_falls_back_to_airdate() {
        let list = vec![episode(1, 1.0, "2026-11-02"), episode(2, 2.0, "2026-11-16")];
        let items = build_on_deck_at(
            &[collection(1, 1, "2026-11-15T10:00:00+08:00")],
            &episodes(list),
            Some(&calendar(1)),
            today(),
            None,
            &HashMap::new(),
            1_800_000_000,
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, "update");
        assert_eq!(items[0].next_airing_at, 0);
    }

    #[test]
    fn show_whose_next_episode_is_not_aired_waits() {
        let list = vec![episode(1, 1.0, "2026-11-09"), episode(2, 2.0, "2026-11-23")];
        let items = build_on_deck(
            &[collection(1, 1, "2026-11-15T10:00:00+08:00")],
            &episodes(list),
            Some(&calendar(1)),
            today(),
            None,
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, "waiting");
        assert_eq!(items[0].next_episode, 2.0);
        assert_eq!(items[0].next_episode_number, "2");
        assert_eq!(items[0].next_episode_id, 2);
        assert_eq!(items[0].next_airdate, "2026-11-23");
        assert_eq!(items[0].unwatched, 0);
    }

    #[test]
    fn fully_watched_airing_show_still_yields_waiting_item() {
        let list = vec![episode(1, 1.0, "2026-11-02"), episode(2, 2.0, "2026-11-09")];
        let items = build_on_deck(
            &[collection(1, 2, "2026-11-15T10:00:00+08:00")],
            &episodes(list),
            Some(&calendar(1)),
            today(),
            None,
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, "waiting");
        assert_eq!(items[0].next_episode, 0.0);
        assert_eq!(items[0].next_episode_number, "");
        assert!(items[0].next_airdate.is_empty());
        assert_eq!(items[0].latest_aired_number, "2");
    }

    #[test]
    fn unaired_show_is_not_listed() {
        let list = vec![episode(1, 1.0, "2026-11-23"), episode(2, 2.0, "2026-11-30")];
        let items = build_on_deck(
            &[collection(1, 0, "2026-11-15T10:00:00+08:00")],
            &episodes(list),
            Some(&calendar(1)),
            today(),
            None,
        );
        assert!(items.is_empty());
    }

    #[test]
    fn finished_show_without_calendar_is_filtered() {
        let list = vec![episode(1, 1.0, "2026-10-01"), episode(2, 2.0, "2026-10-08")];
        let items = build_on_deck(
            &[collection(1, 0, "2026-11-15T10:00:00+08:00")],
            &episodes(list),
            None,
            today(),
            None,
        );
        assert!(items.is_empty());
    }

    #[test]
    fn recently_updated_finished_show_is_kept_as_continue() {
        let list = vec![
            episode(1, 1.0, "2026-10-01"),
            episode(2, 2.0, "2026-10-08"),
            episode(3, 3.0, "2026-10-15"),
        ];
        let items = build_on_deck(
            &[collection(1, 1, "2026-11-15T10:00:00+08:00")],
            &episodes(list),
            None,
            today(),
            Some("2026-11-02"),
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, "continue");
        assert_eq!(items[0].next_episode, 2.0);
        assert_eq!(items[0].unwatched, 2);
        assert_eq!(items[0].total_episodes, 3);
    }

    #[test]
    fn paused_show_with_future_episodes_is_kept_as_continue() {
        let mut list = (1..=9)
            .map(|number| {
                let airdate = if number == 9 {
                    "2026-11-09"
                } else {
                    "2026-10-05"
                };
                episode(number, number as f64, airdate)
            })
            .collect::<Vec<_>>();
        list.push(episode(10, 10.0, "2026-11-23"));
        let collections = [collection(1, 8, "2026-11-15T10:00:00+08:00")];
        let items = build_on_deck(
            &collections,
            &episodes(list),
            Some(&calendar(2)),
            today(),
            Some("2026-11-02"),
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, "continue");
        assert_eq!(items[0].next_episode, 9.0);
        assert_eq!(items[0].unwatched, 2);
        assert!(build_backlog(&collections, &items).is_empty());
    }

    #[test]
    fn paused_show_without_recent_progress_is_not_listed() {
        let list = vec![episode(1, 1.0, "2026-11-09"), episode(2, 2.0, "2026-11-23")];
        let collections = [collection(1, 1, "2026-10-15T10:00:00+08:00")];
        let items = build_on_deck(
            &collections,
            &episodes(list),
            Some(&calendar(2)),
            today(),
            Some("2026-11-02"),
        );
        assert!(items.is_empty());
        let backlog = build_backlog(&collections, &items);
        assert_eq!(backlog.len(), 1);
        assert_eq!(backlog[0].subject_id, 1);
    }

    #[test]
    fn bangumi_airdate_waits_when_anilist_schedule_is_stale() {
        let list = (1..=9)
            .map(|number| {
                let airdate = if number == 9 {
                    "2026-12-05"
                } else {
                    "2026-11-21"
                };
                episode(number, number as f64, airdate)
            })
            .collect::<Vec<_>>();
        let now = 1_800_000_000;
        let airtimes = schedule(1, &[(9, now - 3600)]);
        let items = build_on_deck_at(
            &[collection(1, 8, "2026-11-25T10:00:00+08:00")],
            &episodes(list),
            Some(&calendar(1)),
            "2026-11-29",
            None,
            &airtimes,
            now,
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, "waiting");
        assert_eq!(items[0].next_episode, 9.0);
        assert_eq!(items[0].next_airdate, "2026-12-05");
        assert_eq!(items[0].next_airing_at, 0);
        assert_eq!(items[0].latest_aired_number, "8");
        assert_eq!(items[0].unwatched, 0);
    }

    #[test]
    fn future_episode_keeps_show_when_calendar_is_missing() {
        let list = vec![episode(1, 1.0, "2026-11-09"), episode(2, 2.0, "2026-11-23")];
        let items = build_on_deck(
            &[collection(1, 0, "2026-11-15T10:00:00+08:00")],
            &episodes(list),
            None,
            today(),
            None,
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].next_episode, 1.0);
    }

    #[test]
    fn specials_are_ignored_and_empty_airdate_counts_as_aired() {
        let mut special = episode(9, 1.0, "");
        special.ep_type = 1;
        let list = vec![
            special,
            Episode {
                id: 1,
                subject_id: 1,
                ep_type: 0,
                ep: 1.0,
                sort: 1.0,
                airdate: None,
                ..Episode::default()
            },
        ];
        let items = build_on_deck(
            &[collection(1, 0, "2026-11-15T10:00:00+08:00")],
            &episodes(list),
            Some(&calendar(1)),
            today(),
            None,
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].next_episode_id, 1);
    }

    #[test]
    fn sorts_by_latest_airdate_then_collection_update() {
        let first = collection(1, 0, "2026-11-01T00:00:00+08:00");
        let second = collection(2, 0, "2026-11-15T00:00:00+08:00");
        let mut map = HashMap::new();
        map.insert(1, vec![episode(1, 1.0, "2026-11-10")]);
        map.insert(
            2,
            vec![Episode {
                id: 2,
                subject_id: 2,
                ep_type: 0,
                ep: 1.0,
                sort: 1.0,
                airdate: Some("2026-11-10".to_owned()),
                ..Episode::default()
            }],
        );
        let items = build_on_deck(
            &[first, second],
            &map,
            Some(&HashSet::from([1, 2])),
            today(),
            None,
        );
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].subject_id, 2);
    }

    #[test]
    fn backlog_keeps_unfinished_shows_outside_on_deck() {
        let first = collection(1, 3, "2026-11-01T00:00:00+08:00");
        let second = collection(2, 1, "2026-11-15T00:00:00+08:00");
        let items = build_backlog(&[first, second], &[]);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].subject_id, 2);
        assert_eq!(items[0].eps, 12);
        assert_eq!(items[0].ep_status, 1);
        assert_eq!(items[1].subject_id, 1);
    }

    #[test]
    fn backlog_keeps_finished_but_skips_unknown_and_on_deck_shows() {
        let finished = collection(1, 12, "2026-11-01T00:00:00+08:00");
        let mut unknown = collection(2, 1, "2026-11-02T00:00:00+08:00");
        unknown.subject.eps = 0;
        let shown = collection(3, 1, "2026-11-03T00:00:00+08:00");
        let mut shown_episodes = HashMap::new();
        shown_episodes.insert(3, vec![episode(1, 1.0, "2026-11-10")]);
        let on_deck = build_on_deck(
            &[collection(3, 1, "2026-11-03T00:00:00+08:00")],
            &shown_episodes,
            Some(&calendar(3)),
            today(),
            None,
        );
        assert_eq!(on_deck.len(), 1);
        assert_eq!(on_deck[0].subject_id, 3);
        let items = build_backlog(&[finished, unknown, shown], &on_deck);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].subject_id, 1);
        assert_eq!(items[0].ep_status, 12);
        assert_eq!(items[0].eps, 12);
    }

    #[test]
    fn backlog_deduplicates_subjects() {
        let first = collection(1, 1, "2026-11-01T00:00:00+08:00");
        let duplicate = collection(1, 2, "2026-11-02T00:00:00+08:00");
        let items = build_backlog(&[first, duplicate], &[]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].ep_status, 1);
    }

    #[test]
    fn on_deck_and_backlog_carry_air_status() {
        let airing = dated_collection(1, 0, "2026-11-15T10:00:00+08:00", "2026-11-02", 12);
        let items = build_on_deck(
            &[airing],
            &episodes(vec![episode(1, 1.0, "2026-11-02")]),
            Some(&calendar(1)),
            today(),
            None,
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].air_status, "airing");

        let finished = dated_collection(2, 0, "2026-11-01T00:00:00+08:00", "2000-01-01", 12);
        let upcoming = dated_collection(3, 0, "2026-11-02T00:00:00+08:00", "2999-01-01", 12);
        let backlog = build_backlog(&[finished, upcoming], &[]);
        assert_eq!(backlog.len(), 2);
        assert_eq!(backlog[0].subject_id, 3);
        assert_eq!(backlog[0].air_status, "upcoming");
        assert_eq!(backlog[1].subject_id, 2);
        assert_eq!(backlog[1].air_status, "finished");
    }
}
