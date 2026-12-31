//! 按番剧和流媒体线路记录的本地播放质量样本。
//!
//! 每次有效播放只记录一个完整样本；排序时按平均实测码率给轻度加减分，
//! 未测过的线路保持中性。最近成功线路用于下一集的同源优先，连续失败两次
//! 的线路会降到候选末尾。失败与码率只在当前番剧内生效，避免一条线路在
//! 某部番剧上的问题连带影响其他番剧。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::store::{self, now_secs};

const STORE_VERSION: u32 = 2;
const MIN_BITRATE_KBPS: f64 = 100.0;
const MAX_BITRATE_KBPS: f64 = 1_000_000.0;
const SCORE_FLOOR_KBPS: f64 = 500.0;
const SCORE_CEILING_KBPS: f64 = 32_000.0;
const NEUTRAL_SCORE: f64 = 50.0;
const BONUS_SCALE: f64 = 0.5;
const FAILURE_PENALTY_FULL_SECONDS: u64 = 6 * 60 * 60;
const FAILURE_PENALTY_TTL_SECONDS: u64 = 24 * 60 * 60;
const FAILURE_PENALTY_STEP: i32 = 15;
const FAILURE_PENALTY_MAX_STEPS: u32 = 2;
const FAILURE_DEMOTE_AFTER: u32 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StreamScoreRecord {
    #[serde(default)]
    pub subject_id: i32,
    pub source_ref: String,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub bitrate_kbps: f64,
    #[serde(default)]
    pub plays: u32,
    #[serde(default)]
    pub failures: u32,
    #[serde(default)]
    pub consecutive_failures: u32,
    #[serde(default)]
    pub last_failure_at: u64,
    #[serde(default)]
    pub last_success_at: u64,
    #[serde(default)]
    pub resolution: String,
    #[serde(default)]
    pub updated_at: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StreamScoreView {
    pub subject_id: i32,
    pub source_ref: String,
    pub channel: String,
    pub bitrate_kbps: f64,
    pub score: f64,
    pub bitrate_bonus: i32,
    pub failure_penalty: i32,
    pub bonus: i32,
    pub plays: u32,
    pub failures: u32,
    pub consecutive_failures: u32,
    pub resolution: String,
    pub updated_at: u64,
}

impl StreamScoreView {
    pub fn is_recently_demoted(&self) -> bool {
        self.consecutive_failures >= FAILURE_DEMOTE_AFTER && self.failure_penalty < 0
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct StoreFile {
    version: u32,
    #[serde(default)]
    routes: Vec<StreamScoreRecord>,
}

pub fn bitrate_score(kbps: f64) -> f64 {
    if !kbps.is_finite() || kbps < MIN_BITRATE_KBPS {
        return 0.0;
    }
    let clamped = kbps.clamp(SCORE_FLOOR_KBPS, SCORE_CEILING_KBPS);
    let ratio = (clamped / SCORE_FLOOR_KBPS).ln() / (SCORE_CEILING_KBPS / SCORE_FLOOR_KBPS).ln();
    (ratio * 100.0).clamp(0.0, 100.0)
}

pub fn bitrate_bonus(kbps: f64) -> i32 {
    if !kbps.is_finite() || kbps < MIN_BITRATE_KBPS {
        return 0;
    }
    ((bitrate_score(kbps) - NEUTRAL_SCORE) * BONUS_SCALE).round() as i32
}

pub fn failure_penalty(consecutive_failures: u32, last_failure_at: u64, now: u64) -> i32 {
    if consecutive_failures == 0 || last_failure_at == 0 {
        return 0;
    }
    let age = now.saturating_sub(last_failure_at);
    if age >= FAILURE_PENALTY_TTL_SECONDS {
        return 0;
    }
    let steps = consecutive_failures.min(FAILURE_PENALTY_MAX_STEPS) as i32;
    let full = -steps * FAILURE_PENALTY_STEP;
    if age <= FAILURE_PENALTY_FULL_SECONDS {
        return full;
    }
    let remaining = FAILURE_PENALTY_TTL_SECONDS - age;
    let span = FAILURE_PENALTY_TTL_SECONDS - FAILURE_PENALTY_FULL_SECONDS;
    ((f64::from(full) * remaining as f64 / span as f64).round() as i32).min(0)
}

impl StreamScoreRecord {
    pub fn view(&self, now: u64) -> StreamScoreView {
        let bitrate_bonus = if self.plays > 0 {
            bitrate_bonus(self.bitrate_kbps)
        } else {
            0
        };
        let failure_penalty = failure_penalty(self.consecutive_failures, self.last_failure_at, now);
        StreamScoreView {
            subject_id: self.subject_id,
            source_ref: self.source_ref.clone(),
            channel: self.channel.clone(),
            bitrate_kbps: self.bitrate_kbps,
            score: bitrate_score(self.bitrate_kbps),
            bitrate_bonus,
            failure_penalty,
            bonus: bitrate_bonus + failure_penalty,
            plays: self.plays,
            failures: self.failures,
            consecutive_failures: self.consecutive_failures,
            resolution: self.resolution.clone(),
            updated_at: self.updated_at,
        }
    }
}

pub struct StreamScoreStore {
    path: PathBuf,
    routes: Vec<StreamScoreRecord>,
}

impl StreamScoreStore {
    pub fn new() -> Self {
        Self::at(store::config_path(
            "MOCHI_STREAM_SCORES_FILE",
            "stream-scores.json",
        ))
    }

    pub fn at(path: PathBuf) -> Self {
        let routes = store::read_json::<StoreFile>(&path)
            .filter(|file| file.version == STORE_VERSION)
            .map(|file| file.routes)
            .unwrap_or_default();
        Self { path, routes }
    }

    pub fn views(&self) -> Vec<StreamScoreView> {
        let now = now_secs();
        self.routes.iter().map(|record| record.view(now)).collect()
    }

    pub fn preferred_route(&self, subject_id: i32) -> Option<(String, String)> {
        self.routes
            .iter()
            .filter(|record| {
                record.subject_id == subject_id && record.plays > 0 && record.last_success_at > 0
            })
            .max_by_key(|record| (record.last_success_at, record.updated_at))
            .map(|record| (record.source_ref.clone(), record.channel.clone()))
    }

    pub fn record(
        &mut self,
        subject_id: i32,
        source_ref: &str,
        channel: &str,
        bitrate_kbps: f64,
        resolution: &str,
    ) -> Result<(), String> {
        let subject_id = subject_id.max(0);
        let source_ref = source_ref.trim();
        let channel = channel.trim();
        if source_ref.is_empty()
            || !bitrate_kbps.is_finite()
            || !(MIN_BITRATE_KBPS..=MAX_BITRATE_KBPS).contains(&bitrate_kbps)
        {
            return Ok(());
        }
        let now = now_secs();
        let resolution = resolution.trim();
        if let Some(record) = self.routes.iter_mut().find(|record| {
            record.subject_id == subject_id
                && record.source_ref == source_ref
                && record.channel == channel
        }) {
            let plays = record.plays.saturating_add(1);
            let total = record.bitrate_kbps * f64::from(record.plays) + bitrate_kbps;
            record.bitrate_kbps = total / f64::from(plays);
            record.plays = plays;
            record.consecutive_failures = 0;
            if !resolution.is_empty() {
                record.resolution = resolution.to_owned();
            }
            record.last_success_at = now;
            record.updated_at = now;
        } else {
            self.routes.push(StreamScoreRecord {
                subject_id,
                source_ref: source_ref.to_owned(),
                channel: channel.to_owned(),
                bitrate_kbps,
                plays: 1,
                failures: 0,
                consecutive_failures: 0,
                last_failure_at: 0,
                last_success_at: now,
                resolution: resolution.to_owned(),
                updated_at: now,
            });
        }
        self.routes.sort_by(|left, right| {
            left.subject_id
                .cmp(&right.subject_id)
                .then_with(|| left.source_ref.cmp(&right.source_ref))
                .then_with(|| left.channel.cmp(&right.channel))
        });
        store::write_json_atomic(
            &self.path,
            &StoreFile {
                version: STORE_VERSION,
                routes: self.routes.clone(),
            },
        )
    }

    pub fn record_failure(
        &mut self,
        subject_id: i32,
        source_ref: &str,
        channel: &str,
    ) -> Result<(), String> {
        let subject_id = subject_id.max(0);
        let source_ref = source_ref.trim();
        let channel = channel.trim();
        if source_ref.is_empty() {
            return Ok(());
        }
        let now = now_secs();
        if let Some(record) = self.routes.iter_mut().find(|record| {
            record.subject_id == subject_id
                && record.source_ref == source_ref
                && record.channel == channel
        }) {
            if now.saturating_sub(record.last_failure_at) >= FAILURE_PENALTY_TTL_SECONDS {
                record.consecutive_failures = 0;
            }
            record.failures = record.failures.saturating_add(1);
            record.consecutive_failures = record.consecutive_failures.saturating_add(1);
            record.last_failure_at = now;
            record.updated_at = now;
        } else {
            self.routes.push(StreamScoreRecord {
                subject_id,
                source_ref: source_ref.to_owned(),
                channel: channel.to_owned(),
                bitrate_kbps: 0.0,
                plays: 0,
                failures: 1,
                consecutive_failures: 1,
                last_failure_at: now,
                last_success_at: 0,
                resolution: String::new(),
                updated_at: now,
            });
        }
        self.routes.sort_by(|left, right| {
            left.subject_id
                .cmp(&right.subject_id)
                .then_with(|| left.source_ref.cmp(&right.source_ref))
                .then_with(|| left.channel.cmp(&right.channel))
        });
        store::write_json_atomic(
            &self.path,
            &StoreFile {
                version: STORE_VERSION,
                routes: self.routes.clone(),
            },
        )
    }
}

impl Default for StreamScoreStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mocchi-stream-scores-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        dir.join("stream-scores.json")
    }

    #[test]
    fn bitrate_score_is_symmetric_around_midrange() {
        assert_eq!(bitrate_bonus(0.0), 0);
        assert!(bitrate_bonus(1000.0) < 0);
        assert!(bitrate_bonus(8000.0) > 0);
        assert!(bitrate_bonus(32_000.0) >= bitrate_bonus(8000.0));
        assert!((bitrate_score(500.0) - 0.0).abs() < 0.001);
        assert!((bitrate_score(32_000.0) - 100.0).abs() < 0.001);
    }

    #[test]
    fn records_running_average_and_roundtrips() {
        let path = temp_path("roundtrip");
        let mut store = StreamScoreStore::at(path.clone());
        store
            .record(101, "sub:demo:source", "线路 A", 3000.0, "1080p")
            .expect("first");
        store
            .record(101, "sub:demo:source", "线路 A", 5000.0, "1080p")
            .expect("second");
        let views = store.views();
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].subject_id, 101);
        assert_eq!(views[0].plays, 2);
        assert_eq!(views[0].failures, 0);
        assert!((views[0].bitrate_kbps - 4000.0).abs() < 0.001);
        assert_eq!(
            store.preferred_route(101),
            Some(("sub:demo:source".to_owned(), "线路 A".to_owned()))
        );

        let reloaded = StreamScoreStore::at(path.clone());
        assert_eq!(reloaded.views()[0].plays, 2);
        assert!((reloaded.views()[0].bitrate_kbps - 4000.0).abs() < 0.001);
        assert_eq!(
            reloaded.preferred_route(101),
            Some(("sub:demo:source".to_owned(), "线路 A".to_owned()))
        );
        let _ = fs::remove_dir_all(path.parent().expect("parent"));
    }

    #[test]
    fn failures_penalize_and_success_clears_consecutive_penalty() {
        let path = temp_path("failures");
        let mut store = StreamScoreStore::at(path.clone());
        store
            .record(101, "sub:demo:source", "线路 A", 4000.0, "1080p")
            .expect("success");
        let before = store.views();
        assert_eq!(before[0].failure_penalty, 0);
        let success_bonus = before[0].bonus;

        store
            .record_failure(101, "sub:demo:source", "线路 A")
            .expect("failure");
        let failed = store.views();
        assert_eq!(failed[0].failures, 1);
        assert_eq!(failed[0].consecutive_failures, 1);
        assert_eq!(failed[0].failure_penalty, -15);
        assert!(failed[0].bonus < success_bonus);

        store
            .record(101, "sub:demo:source", "线路 A", 4000.0, "1080p")
            .expect("recover");
        let recovered = store.views();
        assert_eq!(recovered[0].failures, 1);
        assert_eq!(recovered[0].consecutive_failures, 0);
        assert_eq!(recovered[0].failure_penalty, 0);
        assert_eq!(recovered[0].bonus, success_bonus);
        let _ = fs::remove_dir_all(path.parent().expect("parent"));
    }

    #[test]
    fn failure_penalty_decays_to_zero() {
        let now = 100_000_000;
        assert_eq!(failure_penalty(3, now, now), -30);
        assert!(failure_penalty(1, now - 12 * 60 * 60, now) < 0);
        assert_eq!(failure_penalty(1, now - 24 * 60 * 60, now), 0);
    }

    #[test]
    fn same_route_keeps_separate_samples_per_subject() {
        let path = temp_path("subjects");
        let mut store = StreamScoreStore::at(path.clone());
        store
            .record(101, "sub:demo:source", "线路 A", 4000.0, "1080p")
            .expect("first subject");
        store
            .record(202, "sub:demo:source", "线路 A", 8000.0, "1080p")
            .expect("second subject");
        store
            .record_failure(101, "sub:demo:source", "线路 A")
            .expect("failure");

        let views = store.views();
        assert_eq!(views.len(), 2);
        assert_eq!(views[0].subject_id, 101);
        assert_eq!(views[0].failure_penalty, -15);
        assert_eq!(views[1].subject_id, 202);
        assert_eq!(views[1].failure_penalty, 0);
        assert!((views[1].bitrate_kbps - 8000.0).abs() < 0.001);
        let _ = fs::remove_dir_all(path.parent().expect("parent"));
    }

    #[test]
    fn ignores_invalid_samples() {
        let path = temp_path("invalid");
        let mut store = StreamScoreStore::at(path.clone());
        store
            .record(101, "", "line", 4000.0, "1080p")
            .expect("empty ref");
        store
            .record(101, "sub:demo:source", "line", f64::NAN, "1080p")
            .expect("nan");
        assert!(store.views().is_empty());
        let _ = fs::remove_dir_all(path.parent().expect("parent"));
    }

    #[test]
    fn preferred_route_tracks_the_latest_success_for_each_subject() {
        let path = temp_path("preferred");
        let mut store = StreamScoreStore::at(path.clone());
        store
            .record(101, "sub:demo:a", "line-a", 4000.0, "1080p")
            .expect("first");
        store
            .record(101, "sub:demo:b", "line-b", 6000.0, "1080p")
            .expect("second");
        for record in &mut store.routes {
            if record.source_ref == "sub:demo:a" {
                record.last_success_at = 10;
            } else {
                record.last_success_at = 20;
            }
        }
        assert_eq!(
            store.preferred_route(101),
            Some(("sub:demo:b".to_owned(), "line-b".to_owned()))
        );
        store
            .record_failure(101, "sub:demo:a", "line-a")
            .expect("failure");
        assert_eq!(
            store.preferred_route(101),
            Some(("sub:demo:b".to_owned(), "line-b".to_owned()))
        );
        assert_eq!(store.preferred_route(202), None);
        let _ = fs::remove_dir_all(path.parent().expect("parent"));
    }
}
