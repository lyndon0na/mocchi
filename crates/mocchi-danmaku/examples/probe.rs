//! 手动验证：`MOCHI_DANMAKU_CACHE_DIR=/tmp/mocchi-danmaku-probe cargo run -p mocchi-danmaku --example probe`
//! 会真实请求 Bilibili / 巴哈姆特接口，仅用于开发期冒烟。
//! 候选搜索：`cargo run -p mocchi-danmaku --example probe -- --search <关键词> [来源] [标题1|标题2|…]`

use mocchi_danmaku::{Client, DanmakuSource, MappingStore, MatchContext, SourcePreference};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--search") {
        let query = args.get(2).map(String::as_str).unwrap_or("葬送的芙莉莲");
        let preference = SourcePreference::parse(args.get(3).map(String::as_str).unwrap_or("auto"));
        let context_titles: Vec<String> = args
            .get(4)
            .map(|value| {
                value
                    .split('|')
                    .map(str::trim)
                    .filter(|title| !title.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        println!("=== search {query:?} ({preference:?}) ===");
        let result = if context_titles.is_empty() {
            Client::new().search_titles(query, preference)
        } else {
            Client::new().search_titles_for_context(query, &context_titles, preference)
        };
        match result {
            Ok(candidates) => {
                for candidate in candidates {
                    println!(
                        "{} {} · {} [{}] {}",
                        candidate.source.key(),
                        candidate.id,
                        candidate.title,
                        candidate.source_label,
                        candidate.detail
                    );
                }
            }
            Err(error) => println!("err: {error}"),
        }
        return;
    }
    let title = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "葬送的芙莉莲".to_owned());
    let original = args
        .get(2)
        .cloned()
        .unwrap_or_else(|| "葬送のフリーレン".to_owned());
    let episode: f64 = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(1.0);
    let year: Option<u32> = args.get(4).and_then(|v| v.parse().ok());
    let manual = args
        .get(5)
        .cloned()
        .filter(|value| !value.trim().is_empty());
    let subject_id: i32 = args.get(6).and_then(|v| v.parse().ok()).unwrap_or(0);
    let mapping_store = MappingStore::new(&mocchi_danmaku::default_cache_dir());
    let mapping = mapping_store.lookup(subject_id);
    println!("mapping subject={subject_id}: {mapping:?}");
    let ctx = MatchContext {
        subject_id,
        subject_title: title.clone(),
        titles: vec![title.clone(), original.clone()],
        episode,
        source_episode: episode.round() as i32,
        episode_type: 0,
        episode_label: format!("第 {} 集", episode.round()),
        year,
        total_episodes: None,
        manual,
        mapped_bahamut_video_sn: mapping.bahamut_video_sn,
        mapped_bilibili_season_id: mapping.bilibili_season_id,
        ..Default::default()
    };
    let client = Client::new();
    for source in [DanmakuSource::Bilibili, DanmakuSource::Bahamut] {
        println!("=== {source:?} ===");
        match client.fetch(&ctx, source, false) {
            Ok(batch) => {
                println!(
                    "ok: source={:?} title={:?} episode={:?} ref={} count={}",
                    batch.source,
                    batch.title,
                    batch.episode_label,
                    batch.match_ref,
                    batch.comments.len()
                );
                for comment in batch.comments.iter().take(3) {
                    println!("  {:?}", comment);
                }
            }
            Err(error) => println!("err: {error}"),
        }
    }
}
