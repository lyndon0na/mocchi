//! 并行查询多个公开资源站，合并、去重并统一排序。

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::anibt::AniBt;
use crate::animegarden::AnimeGarden;
use crate::mikan_by_id::MikanById;
use crate::rank::rank_for_episodes;
use crate::rss::Release;
use crate::site::RssSite;
use crate::{Provider, SearchOutcome, SourceError, SourceQuery};

const MERGED_LIMIT: usize = 120;
const SEARCH_BUDGET: Duration = Duration::from_secs(20);

type SearchSlot = Option<(
    String,
    std::thread::Result<Result<SearchOutcome, SourceError>>,
)>;

pub struct Sources {
    providers: Vec<(String, Box<dyn Provider>)>,
    budget: Duration,
}

impl Sources {
    pub fn from_env() -> Self {
        Self::with_providers(SourceProviders::all())
    }

    /// 只保留 `enabled` 里列出的 provider，供设置页的源开关使用。
    pub fn with_providers(enabled: SourceProviders) -> Self {
        let mut providers = Vec::new();
        for name in enabled.site_names() {
            let provider: Box<dyn Provider> = match name {
                "AniBT" => Box::new(AniBt::from_env()),
                "AnimeGarden" => Box::new(AnimeGarden::from_env()),
                "MikanById" => Box::new(MikanById::from_env()),
                "动漫花园" => Box::new(RssSite::dmhy()),
                "Mikan" => Box::new(RssSite::mikan()),
                "Nyaa" => Box::new(RssSite::nyaa()),
                _ => unreachable!(),
            };
            providers.push((name.to_owned(), provider));
        }
        Self {
            providers,
            budget: SEARCH_BUDGET,
        }
    }

    /// 用调用方组装的 provider 列表查询（内置源与插件源混用）。
    pub fn from_providers(providers: Vec<(String, Box<dyn Provider>)>) -> Self {
        Self {
            providers,
            budget: SEARCH_BUDGET,
        }
    }
}

impl SourceProviders {
    /// 按开关返回要启用的站点名，主源（按 ID）始终启用。
    pub fn site_names(self) -> Vec<&'static str> {
        let mut names = Vec::new();
        if self.anibt {
            names.push("AniBT");
        }
        if self.animegarden {
            names.push("AnimeGarden");
        }
        if self.mikan_by_id {
            names.push("MikanById");
        }
        if self.dmhy {
            names.push("动漫花园");
        }
        if self.mikan {
            names.push("Mikan");
        }
        if self.nyaa {
            names.push("Nyaa");
        }
        names
    }
}

/// 单个资源站在一次搜索中的结果状态，供界面展示不可用 / 需要验证的来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceStatusKind {
    Found,
    Empty,
    NeedsVerification,
    Timeout,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceStatus {
    pub name: String,
    pub kind: SourceStatusKind,
    pub detail: String,
}

/// 六个搜源站的独立开关。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SourceProviders {
    pub anibt: bool,
    pub animegarden: bool,
    pub mikan_by_id: bool,
    pub dmhy: bool,
    pub mikan: bool,
    pub nyaa: bool,
}

impl Default for SourceProviders {
    fn default() -> Self {
        Self {
            anibt: true,
            animegarden: true,
            mikan_by_id: true,
            dmhy: false,
            mikan: false,
            nyaa: false,
        }
    }
}

impl SourceProviders {
    /// 全部启用；命令行示例与需要完整覆盖时使用。
    pub fn all() -> Self {
        Self {
            anibt: true,
            animegarden: true,
            mikan_by_id: true,
            dmhy: true,
            mikan: true,
            nyaa: true,
        }
    }
}

impl Sources {
    /// 与 `search` 相同，但每完成一个资源站就回调一次已合并排序的候选快照。
    pub fn search_with_progress(
        &self,
        query: &SourceQuery,
        progress: &(dyn Fn(Vec<Release>, usize, usize) + Sync),
    ) -> Result<SearchOutcome, SourceError> {
        self.search_report(query, Some(progress)).0
    }

    /// 与 `search_with_progress` 相同，同时返回每个资源站的状态。
    ///
    /// 状态即使在某站失败时也会保留，界面据此展示未找到、超时或需要验证的来源。
    pub fn search_with_progress_and_status(
        &self,
        query: &SourceQuery,
        progress: &(dyn Fn(Vec<Release>, usize, usize) + Sync),
    ) -> (Result<SearchOutcome, SourceError>, Vec<SourceStatus>) {
        self.search_report(query, Some(progress))
    }

    fn search_report(
        &self,
        query: &SourceQuery,
        progress: Option<&(dyn Fn(Vec<Release>, usize, usize) + Sync)>,
    ) -> (Result<SearchOutcome, SourceError>, Vec<SourceStatus>) {
        if self.providers.is_empty() {
            return (
                Ok(SearchOutcome {
                    releases: Vec::new(),
                    note: Some("没有启用任何资源站，请在设置中开启".to_owned()),
                }),
                Vec::new(),
            );
        }
        let deadline = Instant::now() + self.budget;
        let total = self.providers.len();
        let episodes = query.episodes();
        let results = std::thread::scope(|scope| {
            let (sender, receiver) = std::sync::mpsc::channel();
            for (index, (name, provider)) in self.providers.iter().enumerate() {
                let sender = sender.clone();
                let name = name.clone();
                scope.spawn(move || {
                    let joined = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        provider.search_with_deadline(query, deadline)
                    }));
                    let _ = sender.send((index, name, joined));
                });
            }
            drop(sender);

            let mut results: Vec<SearchSlot> = (0..total).map(|_| None).collect();
            let mut completed = 0;
            while completed < total {
                let Ok((index, name, joined)) = receiver.recv() else {
                    break;
                };
                completed += 1;
                results[index] = Some((name, joined));
                if let Some(progress) = progress {
                    if completed < total {
                        // 按 provider 下标拼装快照，避免各站返回顺序不同导致同分候选
                        // 在每次进度刷新时来回重排。
                        let mut live = Vec::new();
                        for slot in results.iter().flatten() {
                            if let Ok(Ok(outcome)) = &slot.1 {
                                live.extend(outcome.releases.iter().cloned());
                            }
                        }
                        let mut snapshot = merge_releases(live);
                        for release in &mut snapshot {
                            release.source_episode = query.source_episode(release);
                        }
                        rank_for_episodes(&mut snapshot, &episodes);
                        snapshot.truncate(MERGED_LIMIT);
                        progress(snapshot, completed, total);
                    }
                }
            }
            results
        });

        let mut releases = Vec::new();
        let mut notes = Vec::new();
        let mut failed = Vec::new();
        let mut timed_out = Vec::new();
        let mut verification = Vec::new();
        let mut statuses = Vec::new();
        let mut first_error = None;
        let mut success_count = 0;

        for (name, joined) in results.into_iter().flatten() {
            match joined {
                Ok(Ok(outcome)) => {
                    success_count += 1;
                    let has_releases = !outcome.releases.is_empty();
                    let status_detail = outcome.note.clone().unwrap_or_default();
                    if let Some(note) = outcome.note {
                        let note = note.trim().to_owned();
                        if !note.is_empty() && note != "没有找到本集资源" && !notes.contains(&note)
                        {
                            notes.push(note);
                        }
                    }
                    statuses.push(SourceStatus {
                        name,
                        kind: if has_releases {
                            SourceStatusKind::Found
                        } else {
                            SourceStatusKind::Empty
                        },
                        detail: status_detail,
                    });
                    releases.extend(outcome.releases);
                }
                Ok(Err(error)) => {
                    if error.requires_verification() {
                        verification.push(name.clone());
                        statuses.push(SourceStatus {
                            name,
                            kind: SourceStatusKind::NeedsVerification,
                            detail: "该来源需要浏览器验证".to_owned(),
                        });
                    } else if matches!(error, SourceError::Timeout) {
                        timed_out.push(name.clone());
                        statuses.push(SourceStatus {
                            name,
                            kind: SourceStatusKind::Timeout,
                            detail: "搜索超时".to_owned(),
                        });
                    } else {
                        failed.push(name.clone());
                        statuses.push(SourceStatus {
                            name,
                            kind: SourceStatusKind::Failed,
                            detail: error.message(),
                        });
                    }
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
                Err(_) => {
                    if first_error.is_none() {
                        first_error = Some(SourceError::Network("资源搜索线程异常退出".to_owned()));
                    }
                    failed.push(name.clone());
                    statuses.push(SourceStatus {
                        name,
                        kind: SourceStatusKind::Failed,
                        detail: "资源搜索线程异常退出".to_owned(),
                    });
                }
            }
        }

        if success_count == 0 {
            return (
                Err(first_error
                    .unwrap_or_else(|| SourceError::Network("所有资源站点都不可用".to_owned()))),
                statuses,
            );
        }

        let mut releases = merge_releases(releases);
        for release in &mut releases {
            release.source_episode = query.source_episode(release);
        }
        rank_for_episodes(&mut releases, &episodes);
        releases.truncate(MERGED_LIMIT);

        if !releases.is_empty() {
            notes.retain(|note| !note.contains("没有找到本集资源"));
        }

        let has_exact = releases.iter().any(|release| {
            !release.is_batch()
                && release
                    .episode
                    .is_some_and(|episode| episodes.contains(&episode))
        });
        if has_exact {
            notes.retain(|note| !note.contains("没有单集发布"));
        }

        if !verification.is_empty() {
            notes.push(format!("{} 需要浏览器验证", verification.join("、")));
        }
        if !failed.is_empty() {
            notes.push(format!(
                "{} 搜索失败，已显示其他站点结果",
                failed.join("、")
            ));
        }
        if !timed_out.is_empty() {
            notes.push(format!(
                "{} 搜索超时，已显示其他站点结果",
                timed_out.join("、")
            ));
        }
        if releases.is_empty() && !notes.iter().any(|note| note.contains("没有找到本集资源"))
        {
            notes.push("没有找到本集资源".to_owned());
        }

        (
            Ok(SearchOutcome {
                releases,
                note: (!notes.is_empty()).then(|| notes.join("；")),
            }),
            statuses,
        )
    }
}

impl Provider for Sources {
    fn search(&self, query: &SourceQuery) -> Result<SearchOutcome, SourceError> {
        self.search_report(query, None).0
    }

    fn magnet(&self, release: &Release) -> Result<String, SourceError> {
        crate::magnet::for_release(release)
    }
}

fn merge_releases(releases: Vec<Release>) -> Vec<Release> {
    let mut merged: Vec<Release> = Vec::new();
    let mut by_hash: HashMap<String, usize> = HashMap::new();
    let mut by_title: HashMap<String, usize> = HashMap::new();
    for release in releases {
        if release.stream.is_some() {
            merged.push(release);
            continue;
        }
        let hash = normalized_hash(&release.infohash);
        let title = normalized_title(&release.title);
        if let Some(hash) = hash.as_deref() {
            if let Some(&position) = by_hash.get(hash) {
                merge_missing(&mut merged[position], release);
                continue;
            }
            if let Some(title) = title.as_deref() {
                if let Some(&position) = by_title.get(title) {
                    if normalized_hash(&merged[position].infohash).is_none() {
                        merge_missing(&mut merged[position], release);
                        by_hash.insert(hash.to_owned(), position);
                        continue;
                    }
                }
            }
        } else if let Some(title) = title.as_deref() {
            if let Some(&position) = by_title.get(title) {
                merge_missing(&mut merged[position], release);
                continue;
            }
        }
        let position = merged.len();
        if let Some(hash) = hash {
            by_hash.insert(hash, position);
        }
        if let Some(title) = title {
            by_title.entry(title).or_insert(position);
        }
        merged.push(release);
    }
    merged
}

fn normalized_hash(infohash: &str) -> Option<String> {
    let hash = infohash.trim();
    (hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| hash.to_ascii_lowercase())
}

fn normalized_title(title: &str) -> Option<String> {
    let title: String = title
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    (!title.is_empty()).then(|| title.to_lowercase())
}

fn merge_missing(into: &mut Release, from: Release) {
    if into.title.is_empty() {
        into.title = from.title;
    }
    if into.release_id.is_empty() {
        into.release_id = from.release_id;
    }
    if into.infohash.is_empty() {
        into.infohash = from.infohash;
    }
    if into.source.is_empty() {
        into.source = from.source;
    }
    if into.stream.is_none() {
        into.stream = from.stream;
    }
    if into.magnet_url.is_empty() {
        into.magnet_url = from.magnet_url;
    }
    if into.torrent_url.is_empty() {
        into.torrent_url = from.torrent_url;
    }
    if into.page_url.is_empty() {
        into.page_url = from.page_url;
    }
    if into.bgm_id.is_none() {
        into.bgm_id = from.bgm_id;
    }
    if into.anime_title.is_empty() {
        into.anime_title = from.anime_title;
    }
    if into.episode.is_none() {
        into.episode = from.episode;
    }
    if into.episode_key.is_empty() {
        into.episode_key = from.episode_key;
    }
    if into.source_episode.is_none() {
        into.source_episode = from.source_episode;
    }
    if into.group.is_empty() {
        into.group = from.group;
    }
    if into.group_slug.is_empty() {
        into.group_slug = from.group_slug;
    }
    if into.resolution.is_empty() {
        into.resolution = from.resolution;
    }
    if into.languages.is_empty() {
        into.languages = from.languages;
    }
    if into.subtitle.is_empty() {
        into.subtitle = from.subtitle;
    }
    if into.format.is_empty() {
        into.format = from.format;
    }
    if into.file_size == 0 {
        into.file_size = from.file_size;
    }
    if into.published_at.is_empty() {
        into.published_at = from.published_at;
    }
    for tag in from.tags {
        if !into
            .tags
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&tag))
        {
            into.tags.push(tag);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(Result<SearchOutcome, SourceError>);

    impl Provider for Fake {
        fn search(&self, _: &SourceQuery) -> Result<SearchOutcome, SourceError> {
            self.0.clone()
        }

        fn magnet(&self, release: &Release) -> Result<String, SourceError> {
            crate::magnet::for_release(release)
        }
    }

    fn release(infohash: &str, title: &str) -> Release {
        Release {
            infohash: infohash.to_owned(),
            title: title.to_owned(),
            group: "Group".to_owned(),
            resolution: "1080p".to_owned(),
            subtitle: "INTERNAL".to_owned(),
            episode: Some(3),
            episode_key: "3".to_owned(),
            ..Release::default()
        }
    }

    fn sources(providers: Vec<(&'static str, Box<dyn Provider>)>) -> Sources {
        Sources {
            providers: providers
                .into_iter()
                .map(|(name, provider)| (name.to_owned(), provider))
                .collect(),
            budget: SEARCH_BUDGET,
        }
    }

    fn query() -> SourceQuery {
        SourceQuery {
            bgm_id: 0,
            episode: Some(3),
            alternate_episode: None,
            episode_offset: 0,
            titles: vec![],
        }
    }

    #[test]
    fn source_switches_default_to_id_providers_only() {
        assert_eq!(
            SourceProviders::default().site_names(),
            vec!["AniBT", "AnimeGarden", "MikanById"]
        );
        assert_eq!(
            SourceProviders::all().site_names(),
            vec![
                "AniBT",
                "AnimeGarden",
                "MikanById",
                "动漫花园",
                "Mikan",
                "Nyaa"
            ]
        );
        assert_eq!(
            SourceProviders {
                anibt: true,
                animegarden: true,
                mikan_by_id: false,
                dmhy: false,
                mikan: true,
                nyaa: false
            }
            .site_names(),
            vec!["AniBT", "AnimeGarden", "Mikan"]
        );
    }

    #[test]
    fn merges_duplicate_infohash_and_fills_missing_fields() {
        let mut first = release("0123456789abcdef0123456789abcdef01234567", "Show");
        first.source = "AniBT".to_owned();
        first.file_size = 0;
        let mut second = release("0123456789ABCDEF0123456789ABCDEF01234567", "Show");
        second.source = "Mikan".to_owned();
        second.file_size = 600 * 1024 * 1024;
        second.magnet_url =
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&tr=udp://tracker"
                .to_owned();

        let outcome = sources(vec![
            (
                "A",
                Box::new(Fake(Ok(SearchOutcome {
                    releases: vec![first],
                    note: None,
                }))),
            ),
            (
                "B",
                Box::new(Fake(Ok(SearchOutcome {
                    releases: vec![second],
                    note: None,
                }))),
            ),
        ])
        .search(&query())
        .expect("search");

        assert_eq!(outcome.releases.len(), 1);
        assert_eq!(outcome.releases[0].source, "AniBT");
        assert_eq!(outcome.releases[0].file_size, 600 * 1024 * 1024);
        assert!(outcome.releases[0].magnet_url.contains("tracker"));
    }

    #[test]
    fn keeps_duplicate_stream_candidates_from_different_lines() {
        let stream = |source_ref: &str, channel: &str| {
            crate::stream_release(
                "源A",
                "Show · 第 3 集",
                Some(3),
                channel,
                crate::StreamRelease {
                    source_ref: source_ref.to_owned(),
                    factory_id: "kazumi".to_owned(),
                    channel: channel.to_owned(),
                    resolution: "1080P".to_owned(),
                    languages: vec!["CHS".to_owned()],
                    token: serde_json::json!({
                        "page_url": "https://example.test/play/3",
                        "road": channel
                    }),
                    ..crate::StreamRelease::default()
                },
            )
        };

        let merged = merge_releases(vec![
            stream("kz:a", "线路 A"),
            stream("kz:a", "线路 B"),
            stream("kz:a", "线路 A"),
        ]);

        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].group, "线路 A");
        assert_eq!(merged[1].group, "线路 B");
        assert_eq!(merged[2].group, "线路 A");
    }

    #[test]
    fn merges_title_match_when_one_site_lacks_the_infohash() {
        let mut without_hash = release("", "Show");
        without_hash.source = "AniBT".to_owned();
        let mut with_hash = release("0123456789abcdef0123456789abcdef01234567", " Show ");
        with_hash.source = "Mikan".to_owned();

        let merged = merge_releases(vec![without_hash, with_hash]);

        assert_eq!(merged.len(), 1);
        assert_eq!(
            merged[0].infohash,
            "0123456789abcdef0123456789abcdef01234567"
        );
    }

    #[test]
    fn keeps_results_when_another_site_fails() {
        let outcome = sources(vec![
            (
                "A",
                Box::new(Fake(Ok(SearchOutcome {
                    releases: vec![release("0123456789abcdef0123456789abcdef01234567", "Show")],
                    note: None,
                }))),
            ),
            (
                "B",
                Box::new(Fake(Err(SourceError::Network("timeout".to_owned())))),
            ),
        ])
        .search(&query())
        .expect("search");

        assert_eq!(outcome.releases.len(), 1);
        assert!(outcome.note.expect("note").contains("B 搜索失败"));
    }

    #[test]
    fn exposes_statuses_and_verification_note_when_a_site_needs_captcha() {
        let (outcome, statuses) = sources(vec![
            (
                "A",
                Box::new(Fake(Ok(SearchOutcome {
                    releases: vec![release("0123456789abcdef0123456789abcdef01234567", "Show")],
                    note: None,
                }))),
            ),
            (
                "B",
                Box::new(Fake(Err(SourceError::Parse(
                    "该 Kazumi 规则需要浏览器验证（验证码 / 反爬），Mocchi 不支持 WebView 自动验证"
                        .to_owned(),
                )))),
            ),
        ])
        .search_with_progress_and_status(&query(), &|_, _, _| {});

        let outcome = outcome.expect("search");
        assert_eq!(outcome.releases.len(), 1);
        assert!(outcome.note.expect("note").contains("B 需要浏览器验证"));
        assert_eq!(statuses.len(), 2);
        assert_eq!(statuses[0].kind, SourceStatusKind::Found);
        assert_eq!(statuses[1].name, "B");
        assert_eq!(statuses[1].kind, SourceStatusKind::NeedsVerification);
    }

    #[test]
    fn reports_status_for_every_provider_even_when_all_fail() {
        let (result, statuses) = sources(vec![
            (
                "A",
                Box::new(Fake(Err(SourceError::Network("offline".to_owned())))),
            ),
            ("B", Box::new(Fake(Err(SourceError::Timeout)))),
            (
                "C",
                Box::new(Fake(Err(SourceError::Parse(
                    "该 Kazumi 规则需要浏览器验证".to_owned(),
                )))),
            ),
        ])
        .search_with_progress_and_status(&query(), &|_, _, _| {});

        assert!(result.is_err());
        assert_eq!(statuses.len(), 3);
        assert_eq!(statuses[0].kind, SourceStatusKind::Failed);
        assert_eq!(statuses[1].kind, SourceStatusKind::Timeout);
        assert_eq!(statuses[2].kind, SourceStatusKind::NeedsVerification);
    }

    #[test]
    fn keeps_results_and_marks_timed_out_sites() {
        let outcome = sources(vec![
            (
                "A",
                Box::new(Fake(Ok(SearchOutcome {
                    releases: vec![release("0123456789abcdef0123456789abcdef01234567", "Show")],
                    note: None,
                }))),
            ),
            ("B", Box::new(Fake(Err(SourceError::Timeout)))),
        ])
        .search(&query())
        .expect("search");

        assert_eq!(outcome.releases.len(), 1);
        assert!(outcome.note.expect("note").contains("B 搜索超时"));
    }

    #[test]
    fn recomputes_source_episode_after_merge() {
        let outcome = sources(vec![(
            "A",
            Box::new(Fake(Ok(SearchOutcome {
                releases: vec![release("0123456789abcdef0123456789abcdef01234567", "Show")],
                note: None,
            }))),
        )])
        .search(&SourceQuery {
            bgm_id: 0,
            episode: Some(55),
            alternate_episode: Some(3),
            episode_offset: 0,
            titles: vec![],
        })
        .expect("search");

        assert_eq!(outcome.releases[0].source_episode, Some(3));
    }

    #[test]
    fn returns_error_when_every_site_fails() {
        let error = sources(vec![
            ("A", Box::new(Fake(Err(SourceError::Http { status: 500 })))),
            (
                "B",
                Box::new(Fake(Err(SourceError::Network("timeout".to_owned())))),
            ),
        ])
        .search(&query())
        .unwrap_err();

        assert_eq!(error, SourceError::Http { status: 500 });
    }

    #[test]
    fn reports_empty_search_without_leaking_per_site_notes() {
        let outcome = sources(vec![
            (
                "A",
                Box::new(Fake(Ok(SearchOutcome {
                    releases: Vec::new(),
                    note: Some("没有找到本集资源".to_owned()),
                }))),
            ),
            (
                "B",
                Box::new(Fake(Ok(SearchOutcome {
                    releases: Vec::new(),
                    note: Some("没有找到本集资源".to_owned()),
                }))),
            ),
        ])
        .search(&query())
        .expect("search");

        assert!(outcome.releases.is_empty());
        assert_eq!(outcome.note.as_deref(), Some("没有找到本集资源"));
    }

    #[test]
    fn exact_episode_from_one_site_removes_batch_only_note_from_another() {
        let outcome = sources(vec![
            (
                "A",
                Box::new(Fake(Ok(SearchOutcome {
                    releases: vec![Release {
                        episode: Some(1),
                        episode_key: "1-12".to_owned(),
                        ..release("0123456789abcdef0123456789abcdef01234567", "Batch")
                    }],
                    note: Some("没有单集发布，显示包含本集的合集".to_owned()),
                }))),
            ),
            (
                "B",
                Box::new(Fake(Ok(SearchOutcome {
                    releases: vec![release(
                        "89abcdef0123456789abcdef0123456789abcdef",
                        "Single",
                    )],
                    note: None,
                }))),
            ),
        ])
        .search(&query())
        .expect("search");

        assert!(outcome
            .note
            .as_deref()
            .is_none_or(|note| !note.contains("没有单集发布")));
    }

    #[test]
    fn drops_no_result_note_when_another_site_has_results() {
        let outcome = sources(vec![
            (
                "A",
                Box::new(Fake(Ok(SearchOutcome {
                    releases: Vec::new(),
                    note: Some("没有找到本集资源（已过滤其它季数）".to_owned()),
                }))),
            ),
            (
                "B",
                Box::new(Fake(Ok(SearchOutcome {
                    releases: vec![release(
                        "0123456789abcdef0123456789abcdef01234567",
                        "Single",
                    )],
                    note: None,
                }))),
            ),
        ])
        .search(&query())
        .expect("search");

        assert_eq!(outcome.releases.len(), 1);
        assert!(outcome
            .note
            .as_deref()
            .is_none_or(|note| !note.contains("没有找到本集资源")));
    }
}
