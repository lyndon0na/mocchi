use ani_source::{parse_feed, rank, AniBt, AniBtConfig, Provider, SourceError, SourceQuery};
use httpmock::prelude::*;

fn item(infohash: &str, episode: &str, key: &str, subtitle: &str, resolution: &str) -> String {
    titled_item(
        infohash, 400602, "Anime", episode, key, subtitle, resolution,
    )
}

fn titled_item(
    infohash: &str,
    bgm_id: i32,
    title: &str,
    episode: &str,
    key: &str,
    subtitle: &str,
    resolution: &str,
) -> String {
    format!(
        r#"<item>
  <title>[TestGroup] {title} - {episode} [WebRip {resolution}]</title>
  <link>https://anibt.net/release/rel_{infohash}</link>
  <pubDate>Thu, 22 Oct 2026 17:02:26 +0800</pubDate>
  <anibt:type>anime</anibt:type>
  <anibt:releaseId>rel_{infohash}</anibt:releaseId>
  <anibt:torrentUrl>https://anibt.net/api/torrent/rel_{infohash}.torrent</anibt:torrentUrl>
  <anibt:bgmId>{bgm_id}</anibt:bgmId>
  <anibt:animeTitle>{title}</anibt:animeTitle>
  <anibt:episode>{episode}</anibt:episode>
  <anibt:episodeKey>{key}</anibt:episodeKey>
  <anibt:groupName>TestGroup</anibt:groupName>
  <anibt:groupSlug>testgroup</anibt:groupSlug>
  <anibt:resolution>{resolution}</anibt:resolution>
  <anibt:language>CHS</anibt:language>
  <anibt:language>CHT</anibt:language>
  <anibt:subtitle>{subtitle}</anibt:subtitle>
  <anibt:format>MKV</anibt:format>
  <anibt:fileSize>600000000</anibt:fileSize>
  <anibt:customTag>HEVC</anibt:customTag>
  <torrent xmlns="https://anibt.moe/xmlns/0.1/">
    <infohash>{infohash}</infohash>
  </torrent>
</item>"#
    )
}

fn feed(items: &[String]) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:anibt="https://anibt.net/xmlns/rss/1.0/">
<channel><title>Test</title>{}</channel></rss>"#,
        items.join("")
    )
}

fn provider(server: &MockServer) -> AniBt {
    AniBt::new(AniBtConfig {
        base: server.base_url(),
        timeout: std::time::Duration::from_secs(3),
    })
}

#[test]
fn parses_anibt_fields() {
    let xml = feed(&[item(
        "aabbccddeeff00112233445566778899aabbccdd",
        "3",
        "3",
        "INTERNAL",
        "1080p",
    )]);
    let releases = parse_feed(&xml).expect("应能解析");
    assert_eq!(releases.len(), 1);
    let release = &releases[0];
    assert_eq!(release.episode, Some(3));
    assert_eq!(release.group, "TestGroup");
    assert_eq!(release.source, "AniBT");
    assert_eq!(release.resolution, "1080p");
    assert_eq!(release.languages, vec!["CHS", "CHT"]);
    assert!(release.has_chinese_subtitle());
    assert!(!release.is_batch());
}

#[test]
fn prefers_exact_episode() {
    let server = MockServer::start();
    let exact = server.mock(|when, then| {
        when.method(GET)
            .path("/rss/anime.xml")
            .query_param("bgmId", "400602")
            .query_param("episode", "3");
        then.status(200).body(feed(&[item(
            "aabbccddeeff00112233445566778899aabbccdd",
            "3",
            "3",
            "INTERNAL",
            "1080p",
        )]));
    });

    let outcome = provider(&server)
        .search(&SourceQuery {
            bgm_id: 400602,
            episode: Some(3),
            alternate_episode: None,
            titles: vec![],
        })
        .expect("搜索应成功");
    exact.assert();
    assert_eq!(outcome.releases.len(), 1);
    assert!(outcome.note.is_none());
}

#[test]
fn falls_back_to_batch_covering_episode() {
    let server = MockServer::start();
    let exact = server.mock(|when, then| {
        when.method(GET)
            .path("/rss/anime.xml")
            .query_param("bgmId", "400602")
            .query_param("episode", "3");
        then.status(200).body(feed(&[]));
    });
    let all = server.mock(|when, then| {
        when.method(GET)
            .path("/rss/anime.xml")
            .query_param("bgmId", "400602")
            .query_param_missing("episode");
        then.status(200).body(feed(&[item(
            "aabbccddeeff00112233445566778899aabbccdd",
            "1",
            "1-28",
            "INTERNAL",
            "1080p",
        )]));
    });

    let outcome = provider(&server)
        .search(&SourceQuery {
            bgm_id: 400602,
            episode: Some(3),
            alternate_episode: None,
            titles: vec![],
        })
        .expect("搜索应成功");
    exact.assert();
    all.assert();
    assert_eq!(outcome.releases.len(), 1);
    assert!(outcome.note.unwrap().contains("合集"));
}

#[test]
fn falls_back_to_title_search() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET)
            .path("/rss/anime.xml")
            .query_param("bgmId", "400602")
            .query_param("episode", "3");
        then.status(200).body(feed(&[]));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/rss/anime.xml")
            .query_param("bgmId", "400602")
            .query_param_missing("episode");
        then.status(200).body(feed(&[]));
    });
    let title = server.mock(|when, then| {
        when.method(GET)
            .path("/rss/magnets.xml")
            .query_param("q", "葬送的芙莉莲")
            .query_param("episode", "3");
        then.status(200).body(feed(&[item(
            "aabbccddeeff00112233445566778899aabbccdd",
            "3",
            "3",
            "INTERNAL",
            "1080p",
        )]));
    });

    let outcome = provider(&server)
        .search(&SourceQuery {
            bgm_id: 400602,
            episode: Some(3),
            alternate_episode: None,
            titles: vec!["葬送的芙莉莲".to_owned()],
        })
        .expect("搜索应成功");
    title.assert();
    assert_eq!(outcome.releases.len(), 1);
    assert!(outcome.note.unwrap().contains("标题"));
}

#[test]
fn title_fallback_filters_later_seasons_for_first_season_query() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET)
            .path("/rss/anime.xml")
            .query_param("bgmId", "394260")
            .query_param("episode", "2");
        then.status(200).body(feed(&[]));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/rss/anime.xml")
            .query_param("bgmId", "394260")
            .query_param_missing("episode");
        then.status(200).body(feed(&[]));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/rss/magnets.xml")
            .query_param("q", "Boku no Kokoro no Yabai Yatsu")
            .query_param("episode", "2");
        then.status(200).body(feed(&[
            titled_item(
                "1111111111111111111111111111111111111111",
                441795,
                "Boku no Kokoro no Yabai Yatsu 2nd Season",
                "2",
                "2",
                "INTERNAL",
                "1080p",
            ),
            titled_item(
                "2222222222222222222222222222222222222222",
                394260,
                "Boku no Kokoro no Yabai Yatsu",
                "2",
                "2",
                "INTERNAL",
                "1080p",
            ),
        ]));
    });

    let outcome = provider(&server)
        .search(&SourceQuery {
            bgm_id: 394260,
            episode: Some(2),
            alternate_episode: None,
            titles: vec!["Boku no Kokoro no Yabai Yatsu".to_owned()],
        })
        .expect("搜索应成功");

    assert_eq!(outcome.releases.len(), 1);
    assert_eq!(
        outcome.releases[0].infohash,
        "2222222222222222222222222222222222222222"
    );
}

#[test]
fn queries_both_episode_numberings_when_they_differ() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET)
            .path("/rss/anime.xml")
            .query_param("bgmId", "568244")
            .query_param("episode", "55");
        then.status(200).body(feed(&[item(
            "1111111111111111111111111111111111111111",
            "55",
            "55",
            "INTERNAL",
            "1080p",
        )]));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/rss/anime.xml")
            .query_param("bgmId", "568244")
            .query_param("episode", "3");
        then.status(200).body(feed(&[item(
            "2222222222222222222222222222222222222222",
            "3",
            "3",
            "INTERNAL",
            "1080p",
        )]));
    });

    let outcome = provider(&server)
        .search(&SourceQuery {
            bgm_id: 568244,
            episode: Some(55),
            alternate_episode: Some(3),
            titles: vec![],
        })
        .expect("搜索应成功");

    assert_eq!(outcome.releases.len(), 2);
    let local = outcome
        .releases
        .iter()
        .find(|release| release.episode == Some(3))
        .expect("本季集号");
    assert_eq!(local.source_episode, Some(3));
    let continuous = outcome
        .releases
        .iter()
        .find(|release| release.episode == Some(55))
        .expect("连续集号");
    assert_eq!(continuous.source_episode, Some(55));
}

#[test]
fn reports_rate_limit() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET).path("/rss/anime.xml");
        then.status(429).header("retry-after", "7");
    });

    let error = provider(&server)
        .search(&SourceQuery {
            bgm_id: 400602,
            episode: Some(3),
            alternate_episode: None,
            titles: vec![],
        })
        .unwrap_err();
    assert_eq!(
        error,
        SourceError::RateLimited {
            retry_after: Some(7)
        }
    );
}

#[test]
fn ranks_preferred_release_first() {
    let xml = feed(&[
        item(
            "1111111111111111111111111111111111111111",
            "1",
            "1-12",
            "NONE",
            "720p",
        ),
        item(
            "2222222222222222222222222222222222222222",
            "3",
            "3",
            "INTERNAL",
            "1080p",
        ),
    ]);
    let mut releases = parse_feed(&xml).expect("应能解析");
    rank(&mut releases, Some(3));
    assert_eq!(
        releases[0].infohash,
        "2222222222222222222222222222222222222222"
    );
}
