//! 不依赖弹弹play AppId 的弹幕数据层：
//! - Bilibili：WBI 搜索 → 番剧分集 → 分段 protobuf 弹幕
//! - 巴哈姆特動畫瘋：搜索 → 分集 → JSON 弹幕
//!
//! 只做匹配、获取、解析与本地缓存；界面和播放时间同步由主程序负责。

mod bahamut;
mod bilibili;
mod cache;
mod error;
mod layout;
mod mapping;
mod model;
mod text;
mod wbi;

use std::path::PathBuf;

pub use cache::default_cache_dir;
pub use error::DanmakuError;
pub use layout::{build_layout, encode_layout_snapshot, DanmakuLayout, LayoutConfig, LayoutItem};
pub use mapping::{MappingStore, SiteMapping};
pub use model::*;

use bahamut::BahamutClient;
use bilibili::BilibiliClient;

pub struct Client {
    bilibili: BilibiliClient,
    bahamut: BahamutClient,
    cache_dir: PathBuf,
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    pub fn new() -> Self {
        let bilibili_base = std::env::var("MOCHI_DANMAKU_BILIBILI_BASE")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "https://api.bilibili.com".to_owned());
        let bahamut_base = std::env::var("MOCHI_DANMAKU_BAHAMUT_BASE")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "https://api.gamer.com.tw".to_owned());
        Self::with_bases(bilibili_base, bahamut_base, cache::default_cache_dir())
    }

    pub fn with_bases(bilibili_base: String, bahamut_base: String, cache_dir: PathBuf) -> Self {
        Self {
            bilibili: BilibiliClient::new(bilibili_base),
            bahamut: BahamutClient::new(bahamut_base),
            cache_dir,
        }
    }

    /// 获取指定来源的一集弹幕。汇总模式由调用方按来源分别获取再合并。
    pub fn fetch(
        &self,
        ctx: &MatchContext,
        source: DanmakuSource,
        force_refresh: bool,
    ) -> Result<DanmakuBatch, DanmakuError> {
        match source {
            DanmakuSource::Bilibili => self.bilibili.fetch(ctx, &self.cache_dir, force_refresh),
            DanmakuSource::Bahamut => self.bahamut.fetch(ctx, &self.cache_dir, force_refresh),
        }
    }

    /// 标题候选搜索：用于弹幕面板中让用户手动挑选作品。
    /// `SourcePreference::Auto` 会合并两个来源，并给每个候选标注来源。
    pub fn search_titles(
        &self,
        query: &str,
        preference: SourcePreference,
    ) -> Result<Vec<DanmakuTitleCandidate>, DanmakuError> {
        match preference {
            SourcePreference::Bilibili => self.bilibili.search_titles(query),
            SourcePreference::Bahamut => self.bahamut.search_titles(query),
            SourcePreference::Auto => {
                let bilibili = self.bilibili.search_titles(query);
                let bahamut = self.bahamut.search_titles(query);
                merge_title_results(bilibili, bahamut)
            }
        }
    }

    /// 候选标题搜索，并在搜索词与当前条目名一致时用条目别名补充巴哈候选
    /// （简中标题直接搜巴哈通常为空，日文原名/繁体别名才搜得到）。
    pub fn search_titles_for_context(
        &self,
        query: &str,
        context_titles: &[String],
        preference: SourcePreference,
    ) -> Result<Vec<DanmakuTitleCandidate>, DanmakuError> {
        let keyword = query.trim();
        if keyword.is_empty() {
            return Err(DanmakuError::NotFound("请输入要搜索的标题".to_owned()));
        }
        let bahamut_queries = bahamut_search_queries(keyword, context_titles);
        match preference {
            SourcePreference::Bilibili => self.bilibili.search_titles(keyword),
            SourcePreference::Bahamut => self.bahamut.search_titles_many(&bahamut_queries),
            SourcePreference::Auto => {
                let bilibili = self.bilibili.search_titles(keyword);
                let bahamut = self.bahamut.search_titles_many(&bahamut_queries);
                merge_title_results(bilibili, bahamut)
            }
        }
    }
}

const MAX_TITLE_QUERIES: usize = 5;

fn merge_title_results(
    bilibili: Result<Vec<DanmakuTitleCandidate>, DanmakuError>,
    bahamut: Result<Vec<DanmakuTitleCandidate>, DanmakuError>,
) -> Result<Vec<DanmakuTitleCandidate>, DanmakuError> {
    match (bilibili, bahamut) {
        (Ok(mut bilibili), Ok(bahamut)) => {
            bilibili.extend(bahamut);
            Ok(bilibili)
        }
        (Ok(bilibili), Err(_)) if !bilibili.is_empty() => Ok(bilibili),
        (Err(_), Ok(bahamut)) if !bahamut.is_empty() => Ok(bahamut),
        (Ok(_), Err(error)) => Err(error),
        (Err(error), Ok(_)) => Err(error),
        (Err(bilibili), Err(bahamut)) => Err(DanmakuError::AllFailed {
            bilibili: bilibili.message(),
            bahamut: bahamut.message(),
        }),
    }
}

fn bahamut_search_queries(keyword: &str, context_titles: &[String]) -> Vec<String> {
    let normalized = crate::text::normalize_title(keyword);
    let mut queries = vec![keyword.to_owned()];
    let matches_context = context_titles
        .iter()
        .any(|title| crate::text::normalize_title(title) == normalized);
    if !matches_context {
        return queries;
    }
    for title in context_titles {
        let title = title.trim();
        if title.is_empty()
            || crate::text::normalize_title(title) == normalized
            || queries.iter().any(|existing| {
                crate::text::normalize_title(existing) == crate::text::normalize_title(title)
            })
        {
            continue;
        }
        queries.push(title.to_owned());
        if queries.len() >= MAX_TITLE_QUERIES {
            break;
        }
    }
    queries
}

/// 从手动匹配串识别其所属来源；无法识别时返回 `None`。
pub fn detect_manual_source(manual: &str) -> Option<DanmakuSource> {
    let normalized = manual.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return None;
    }
    // 巴哈的 parse_manual_ref 接受纯数字视频 sn，且 B 站手动匹配没有纯数字格式。
    if normalized.chars().all(|ch| ch.is_ascii_digit())
        && normalized.parse::<u64>().is_ok_and(|value| value > 0)
    {
        return Some(DanmakuSource::Bahamut);
    }
    if normalized.starts_with("baha:")
        || normalized.contains("gamer.com.tw")
        || normalized.contains("animevideo.php")
    {
        return Some(DanmakuSource::Bahamut);
    }
    if normalized.starts_with("bili:")
        || normalized.starts_with("ss")
        || normalized.starts_with("md")
        || normalized.contains("bilibili.com")
    {
        return Some(DanmakuSource::Bilibili);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_manual_source() {
        assert_eq!(
            detect_manual_source("ss46089"),
            Some(DanmakuSource::Bilibili)
        );
        assert_eq!(
            detect_manual_source("https://www.bilibili.com/bangumi/play/ss46089"),
            Some(DanmakuSource::Bilibili)
        );
        assert_eq!(
            detect_manual_source("baha:35242"),
            Some(DanmakuSource::Bahamut)
        );
        assert_eq!(
            detect_manual_source("https://ani.gamer.com.tw/animeVideo.php?sn=35242"),
            Some(DanmakuSource::Bahamut)
        );
        assert_eq!(detect_manual_source("35242"), Some(DanmakuSource::Bahamut));
        assert_eq!(detect_manual_source("0"), None);
    }

    #[test]
    fn query_titles_and_targets_dedupe() {
        let ctx = MatchContext {
            subject_title: "葬送的芙莉莲".to_owned(),
            titles: vec![
                "葬送的芙莉莲".to_owned(),
                "葬送のフリーレン".to_owned(),
                "".to_owned(),
            ],
            episode: 3.0,
            source_episode: 2,
            ..Default::default()
        };
        assert_eq!(ctx.query_titles(), vec!["葬送的芙莉莲", "葬送のフリーレン"]);
        assert_eq!(ctx.target_episodes(), vec![2, 3]);
    }

    #[test]
    fn bahamut_search_queries_uses_context_aliases_only_for_current_title() {
        let keyword = "我独自升级 第二季";
        let context_titles = vec![
            "我独自升级 第二季".to_owned(),
            "".to_owned(),
            "   ".to_owned(),
            "我独自升级第二季".to_owned(),
            "俺だけレベルアップな件 Season 2".to_owned(),
            "我獨自升級 第二季".to_owned(),
            "Solo Leveling Season 2".to_owned(),
            "俺だけレベルアップな件 Season 2".to_owned(),
            "我獨自升級 第二季!".to_owned(),
            "我独自升级 第二季 官方译名".to_owned(),
            "多余别名".to_owned(),
        ];
        assert_eq!(
            bahamut_search_queries(keyword, &context_titles),
            vec![
                "我独自升级 第二季".to_owned(),
                "俺だけレベルアップな件 Season 2".to_owned(),
                "我獨自升級 第二季".to_owned(),
                "Solo Leveling Season 2".to_owned(),
                "我独自升级 第二季 官方译名".to_owned(),
            ]
        );

        // 搜索词等于条目别名之一时，也会带出其它去重后的别名。
        let alias_titles = vec![
            "我独自升级 第二季".to_owned(),
            "我獨自升級 第二季".to_owned(),
            "俺だけレベルアップな件 Season 2".to_owned(),
        ];
        assert_eq!(
            bahamut_search_queries("我獨自升級 第二季", &alias_titles),
            vec![
                "我獨自升級 第二季".to_owned(),
                "我独自升级 第二季".to_owned(),
                "俺だけレベルアップな件 Season 2".to_owned(),
            ]
        );

        // 仅归一化后相同（空格/标点差异）也视为当前条目，但重复别名不再加入。
        let spaced_titles = vec![
            "我独自升级 第二季".to_owned(),
            "俺だけレベルアップな件 Season 2".to_owned(),
        ];
        assert_eq!(
            bahamut_search_queries("我独自升级第二季", &spaced_titles),
            vec![
                "我独自升级第二季".to_owned(),
                "俺だけレベルアップな件 Season 2".to_owned(),
            ]
        );

        // 用户自定义的无关关键词只返回自身。
        assert_eq!(
            bahamut_search_queries("赛博朋克：边缘行者", &context_titles),
            vec!["赛博朋克：边缘行者".to_owned()]
        );
    }

    #[test]
    fn search_titles_for_context_merges_bilibili_and_bahamut_alias_results() {
        use httpmock::prelude::*;

        let bilibili_server = MockServer::start();
        let nav = bilibili_server.mock(|when, then| {
            when.method(GET).path("/x/web-interface/nav");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"code":0,"data":{"wbi_img":{"img_url":"https://i0.hdslb.com/bfs/wbi/7cd084941338484aae1ad9425b84077c.png","sub_url":"https://i0.hdslb.com/bfs/wbi/4932caff0ff746eab6f01bf08b70ac45.png"}}}"#,
                );
        });
        let bangumi = bilibili_server.mock(|when, then| {
            when.method(GET)
                .path("/x/web-interface/wbi/search/type")
                .query_param("keyword", "我独自升级 第二季")
                .query_param("search_type", "media_bangumi");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"code":0,"data":{"result":[{"season_id":80763,"title":"<em class=\"keyword\">我独自升级</em> 第二季 -起于暗影-","org_title":"俺だけレベルアップな件Season 2 -Arise from the Shadow-","ep_size":13,"eps":[{"release_date":"2025-01-04"}]}]}}"#,
                );
        });
        let ft = bilibili_server.mock(|when, then| {
            when.method(GET)
                .path("/x/web-interface/wbi/search/type")
                .query_param("keyword", "我独自升级 第二季")
                .query_param("search_type", "media_ft");
            then.status(200)
                .header("content-type", "application/json")
                .body(r#"{"code":0,"data":{"result":[]}}"#);
        });

        let bahamut_server = MockServer::start();
        let simplified = bahamut_server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "我独自升级 第二季");
            then.status(200)
                .header("content-type", "application/json")
                .body(r#"{"anime":[]}"#);
        });
        let japanese = bahamut_server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "俺だけレベルアップな件 Season 2");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"anime":[{"title":"我獨自升級 第二季","video_sn":41645,"info":"年份：2025/01 共 13 集","score":5}]}"#,
                );
        });
        let traditional = bahamut_server.mock(|when, then| {
            when.method(GET)
                .path("/mobile_app/anime/v1/search.php")
                .query_param("kw", "我獨自升級 第二季");
            then.status(200)
                .header("content-type", "application/json")
                .body(
                    r#"{"anime":[{"title":"我獨自升級 第二季","video_sn":41645,"info":"年份：2025/01 共 13 集","score":5},{"title":"我獨自升級","video_sn":36882,"info":"年份：2024/01 共 12 集","score":4}]}"#,
                );
        });

        let cache = tempfile::tempdir().expect("tempdir");
        let client = Client::with_bases(
            bilibili_server.base_url(),
            bahamut_server.base_url(),
            cache.path().to_path_buf(),
        );
        let context_titles = vec![
            "我独自升级 第二季".to_owned(),
            "俺だけレベルアップな件 Season 2".to_owned(),
            "我獨自升級 第二季".to_owned(),
        ];
        let candidates = client
            .search_titles_for_context("我独自升级 第二季", &context_titles, SourcePreference::Auto)
            .expect("search");

        assert_eq!(nav.calls(), 1);
        assert_eq!(bangumi.calls(), 1);
        assert_eq!(ft.calls(), 1);
        assert_eq!(simplified.calls(), 1);
        assert_eq!(japanese.calls(), 1);
        assert_eq!(traditional.calls(), 1);
        assert_eq!(
            candidates,
            vec![
                DanmakuTitleCandidate {
                    source: DanmakuSource::Bilibili,
                    source_label: "Bilibili".to_owned(),
                    id: 80763,
                    title: "我独自升级 第二季 -起于暗影-".to_owned(),
                    detail:
                        "2025 · 全 13 集 · 原名：俺だけレベルアップな件Season 2 -Arise from the Shadow-"
                            .to_owned(),
                },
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
        assert_eq!(
            candidates
                .iter()
                .filter(|candidate| {
                    candidate.source == DanmakuSource::Bahamut && candidate.id == 41645
                })
                .count(),
            1
        );
    }
}
