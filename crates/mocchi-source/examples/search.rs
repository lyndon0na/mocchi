//! 用真实资源站数据手动验收：

use mocchi_source::{Provider, SourceQuery, Sources};

fn main() {
    let mut args = std::env::args().skip(1);
    let bgm_id = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(400602);
    let episode = args.next().and_then(|value| value.parse().ok());
    let titles: Vec<String> = args.collect();

    let provider = Sources::from_env();
    let outcome = provider
        .search(&SourceQuery {
            bgm_id,
            episode,
            alternate_episode: None,
            episode_offset: 0,
            titles,
        })
        .expect("搜索失败");

    if let Some(note) = outcome.note {
        println!("note: {note}");
    }
    println!("{} 个候选", outcome.releases.len());
    for release in &outcome.releases {
        println!(
            "{} | {} | {} | {} | {:.0} MB | {}",
            release.group,
            release.resolution,
            release.subtitle,
            release.episode_key,
            release.file_size as f64 / (1024.0 * 1024.0),
            release.title
        );
    }

    if std::env::var_os("MOCHI_SOURCE_PRINT_MAGNET").is_some() {
        if let Some(release) = outcome.releases.first() {
            match provider.magnet(release) {
                Ok(magnet) => println!("magnet: {magnet}"),
                Err(error) => println!("magnet failed: {error}"),
            }
        }
    }
}
