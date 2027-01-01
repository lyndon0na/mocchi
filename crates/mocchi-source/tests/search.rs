use httpmock::prelude::*;
use mocchi_source::{parse_feed, rank, AniBt, AniBtConfig, Provider, SourceError, SourceQuery};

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
    item_xml(
        infohash,
        Some(bgm_id),
        title,
        episode,
        key,
        subtitle,
        resolution,
    )
}

fn unbound_item(
    infohash: &str,
    title: &str,
    episode: &str,
    key: &str,
    subtitle: &str,
    resolution: &str,
) -> String {
    item_xml(infohash, None, title, episode, key, subtitle, resolution)
}

fn item_xml(
    infohash: &str,
    bgm_id: Option<i32>,
    title: &str,
    episode: &str,
    key: &str,
    subtitle: &str,
    resolution: &str,
) -> String {
    let bgm_id = bgm_id
        .map(|bgm_id| format!("  <anibt:bgmId>{bgm_id}</anibt:bgmId>\n"))
        .unwrap_or_default();
    format!(
        r#"<item>
  <title>[TestGroup] {title} - {episode} [WebRip {resolution}]</title>
  <link>https://anibt.net/release/rel_{infohash}</link>
  <pubDate>Thu, 22 Oct 2026 17:02:26 +0800</pubDate>
  <anibt:type>anime</anibt:type>
  <anibt:releaseId>rel_{infohash}</anibt:releaseId>
  <anibt:torrentUrl>https://anibt.net/api/torrent/rel_{infohash}.torrent</anibt:torrentUrl>
{bgm_id}  <anibt:animeTitle>{title}</anibt:animeTitle>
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

fn release_json(
    infohash: &str,
    episode: &str,
    key: &str,
    subtitle: &str,
    resolution: &str,
) -> String {
    format!(
        r#"{{"releaseId":"rel_{infohash}","title":"[TestGroup] Anime - {episode} [WebRip {resolution}]","size":600000000,"magnet":"magnet:?xt=urn:btih:{infohash}&dn=Test","episodeKey":"{key}","resolution":"{resolution}","format":"MKV","language":["CHS","CHT"],"subtitle":"{subtitle}","customTags":["HEVC"],"version":"v1","torrentStorageId":"torrents/test","publishedAt":1788266849786}}"#
    )
}

fn anime_json(bgm_id: i32, title: &str, items: &[String]) -> String {
    format!(
        r#"{{"ok":true,"ts":0,"data":{{"bgmId":{bgm_id},"animeId":"anime_{bgm_id}","title":{{"primary":"{title}","chinese":"{title}"}},"seriesNumberMap":[],"groups":[{{"groupId":"org_test","slug":"testgroup","name":"TestGroup","status":"ACTIVE","lastUpdatedAt":0,"totalReleases":{},"publishedEpisodes":[],"progressEpisodes":[],"items":[{}]}}],"total":1}}}}"#,
        items.len(),
        items.join(",")
    )
}

fn provider(server: &MockServer) -> AniBt {
    AniBt::new(AniBtConfig {
        base: server.base_url(),
        timeout: std::time::Duration::from_secs(3),
    })
}

#[test]
fn parses_anibt_rss_fields() {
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
fn parses_anibt_json_fields() {
    let server = MockServer::start();
    let hash = "aabbccddeeff00112233445566778899aabbccdd";
    server.mock(|when, then| {
        when.method(GET)
            .path("/api/anime/groups")
            .query_param("bgmId", "400602");
        then.status(200).body(anime_json(
            400602,
            "Anime",
            &[release_json(hash, "3", "3", "INTERNAL", "1080p")],
        ));
    });

    let outcome = provider(&server)
        .search(&SourceQuery {
            bgm_id: 400602,
            episode: Some(3),
            alternate_episode: None,
            episode_offset: 0,
            titles: vec![],
        })
        .expect("搜索应成功");

    assert_eq!(outcome.releases.len(), 1);
    let release = &outcome.releases[0];
    assert_eq!(release.episode, Some(3));
    assert_eq!(release.episode_key, "3");
    assert_eq!(release.group, "TestGroup");
    assert_eq!(release.group_slug, "testgroup");
    assert_eq!(release.source, "AniBT");
    assert_eq!(release.bgm_id, Some(400602));
    assert_eq!(release.anime_title, "Anime");
    assert_eq!(release.resolution, "1080p");
    assert_eq!(release.languages, vec!["CHS", "CHT"]);
    assert_eq!(release.file_size, 600_000_000);
    assert_eq!(release.published_at, "2026-09-01");
    assert_eq!(release.infohash, hash);
    assert!(release.magnet_url.starts_with("magnet:?xt=urn:btih:"));
    assert!(release.has_chinese_subtitle());
    assert!(!release.is_batch());
    assert!(outcome.note.is_none());
}

#[test]
fn keeps_both_exact_and_batch_with_exact_first_when_quality_is_equal() {
    let server = MockServer::start();
    let exact_hash = "aabbccddeeff00112233445566778899aabbccdd";
    let batch_hash = "bbbbccddeeff00112233445566778899aabbccdd";
    let groups = server.mock(|when, then| {
        when.method(GET)
            .path("/api/anime/groups")
            .query_param("bgmId", "400602");
        then.status(200).body(anime_json(
            400602,
            "Anime",
            &[
                release_json(exact_hash, "3", "3", "INTERNAL", "1080p"),
                release_json(batch_hash, "1", "1-28", "INTERNAL", "1080p"),
            ],
        ));
    });
    let title_search = server.mock(|when, then| {
        when.method(GET).path("/rss/magnets.xml");
        then.status(500);
    });

    let outcome = provider(&server)
        .search(&SourceQuery {
            bgm_id: 400602,
            episode: Some(3),
            alternate_episode: None,
            episode_offset: 0,
            titles: vec![],
        })
        .expect("搜索应成功");
    groups.assert_calls(1);
    title_search.assert_calls(0);
    assert_eq!(outcome.releases.len(), 2);
    assert_eq!(outcome.releases[0].infohash, exact_hash);
    assert_eq!(outcome.releases[1].infohash, batch_hash);
    assert!(outcome.note.is_none());
}

#[test]
fn falls_back_to_batch_covering_episode() {
    let server = MockServer::start();
    let groups = server.mock(|when, then| {
        when.method(GET)
            .path("/api/anime/groups")
            .query_param("bgmId", "400602");
        then.status(200).body(anime_json(
            400602,
            "Anime",
            &[
                release_json(
                    "aabbccddeeff00112233445566778899aabbccdd",
                    "1",
                    "1-28",
                    "INTERNAL",
                    "1080p",
                ),
                release_json(
                    "bbbbccddeeff00112233445566778899aabbccdd",
                    "9",
                    "9",
                    "INTERNAL",
                    "1080p",
                ),
            ],
        ));
    });

    let outcome = provider(&server)
        .search(&SourceQuery {
            bgm_id: 400602,
            episode: Some(3),
            alternate_episode: None,
            episode_offset: 0,
            titles: vec![],
        })
        .expect("搜索应成功");
    groups.assert_calls(1);
    assert_eq!(outcome.releases.len(), 1);
    assert!(outcome.note.unwrap().contains("合集"));
}

#[test]
fn falls_back_to_title_search() {
    let server = MockServer::start();
    let groups = server.mock(|when, then| {
        when.method(GET)
            .path("/api/anime/groups")
            .query_param("bgmId", "400602");
        then.status(200).body(anime_json(400602, "Anime", &[]));
    });
    let title = server.mock(|when, then| {
        when.method(GET)
            .path("/rss/magnets.xml")
            .query_param("q", "葬送的芙莉莲")
            .query_param("episode", "3")
            .query_param_missing("limit");
        then.status(200).body(feed(&[titled_item(
            "aabbccddeeff00112233445566778899aabbccdd",
            400602,
            "葬送的芙莉莲",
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
            episode_offset: 0,
            titles: vec!["葬送的芙莉莲".to_owned()],
        })
        .expect("搜索应成功");
    groups.assert_calls(1);
    title.assert();
    assert_eq!(outcome.releases.len(), 1);
    assert!(outcome.note.unwrap().contains("标题"));
}

#[test]
fn falls_back_to_title_search_when_bgm_id_is_unknown() {
    let server = MockServer::start();
    let groups = server.mock(|when, then| {
        when.method(GET)
            .path("/api/anime/groups")
            .query_param("bgmId", "999999");
        then.status(404);
    });
    let title = server.mock(|when, then| {
        when.method(GET)
            .path("/rss/magnets.xml")
            .query_param("q", "日常")
            .query_param("episode", "1");
        then.status(200).body(feed(&[unbound_item(
            "2222222222222222222222222222222222222222",
            "日常/Nichijou S01",
            "1",
            "1-26",
            "INTERNAL",
            "1080p",
        )]));
    });

    let outcome = provider(&server)
        .search(&SourceQuery {
            bgm_id: 999999,
            episode: Some(1),
            alternate_episode: None,
            episode_offset: 0,
            titles: vec!["日常".to_owned()],
        })
        .expect("搜索应成功");

    groups.assert_calls(1);
    title.assert();
    assert_eq!(outcome.releases.len(), 1);
    assert_eq!(
        outcome.releases[0].infohash,
        "2222222222222222222222222222222222222222"
    );
    assert!(outcome.note.unwrap().contains("标题"));
}

#[test]
fn title_fallback_filters_later_seasons_for_first_season_query() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET)
            .path("/api/anime/groups")
            .query_param("bgmId", "394260");
        then.status(200)
            .body(anime_json(394260, "Boku no Kokoro no Yabai Yatsu", &[]));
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
            episode_offset: 0,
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
fn title_fallback_rejects_other_anime_with_a_shared_title_word() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET)
            .path("/api/anime/groups")
            .query_param("bgmId", "9912");
        then.status(200).body(anime_json(9912, "日常", &[]));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/rss/magnets.xml")
            .query_param("q", "日常")
            .query_param("episode", "1");
        then.status(200).body(feed(&[titled_item(
            "1111111111111111111111111111111111111111",
            580473,
            "女仆小姐的贪吃日常 / Maid-san wa Taberu dake",
            "1",
            "1",
            "INTERNAL",
            "1080p",
        )]));
    });
    let fallback = server.mock(|when, then| {
        when.method(GET)
            .path("/rss/magnets.xml")
            .query_param("q", "Nichijou")
            .query_param("episode", "1");
        then.status(200).body(feed(&[titled_item(
            "2222222222222222222222222222222222222222",
            9912,
            "日常/Nichijou S01",
            "1",
            "1-26",
            "INTERNAL",
            "1080p",
        )]));
    });

    let outcome = provider(&server)
        .search(&SourceQuery {
            bgm_id: 9912,
            episode: Some(1),
            alternate_episode: None,
            episode_offset: 0,
            titles: vec!["日常".to_owned(), "Nichijou".to_owned()],
        })
        .expect("搜索应成功");

    fallback.assert();
    assert_eq!(outcome.releases.len(), 1);
    assert_eq!(
        outcome.releases[0].infohash,
        "2222222222222222222222222222222222222222"
    );
}

#[test]
fn title_fallback_continues_after_one_alias_fails() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET)
            .path("/api/anime/groups")
            .query_param("bgmId", "9912");
        then.status(200).body(anime_json(9912, "Naruto", &[]));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/rss/magnets.xml")
            .query_param("q", "First");
        then.status(500);
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/rss/magnets.xml")
            .query_param("q", "Second")
            .query_param("episode", "1");
        then.status(200).body(feed(&[unbound_item(
            "2222222222222222222222222222222222222222",
            "Second",
            "1",
            "1",
            "INTERNAL",
            "1080p",
        )]));
    });

    let outcome = provider(&server)
        .search(&SourceQuery {
            bgm_id: 9912,
            episode: Some(1),
            alternate_episode: None,
            episode_offset: 0,
            titles: vec!["First".to_owned(), "Second".to_owned()],
        })
        .expect("一个别名失败后应继续尝试下一个");

    assert_eq!(outcome.releases.len(), 1);
    assert_eq!(
        outcome.releases[0].infohash,
        "2222222222222222222222222222222222222222"
    );
    assert!(outcome.note.expect("note").contains("按番剧标题搜索"));
}

#[test]
fn queries_both_episode_numberings_when_they_differ() {
    let server = MockServer::start();
    let groups = server.mock(|when, then| {
        when.method(GET)
            .path("/api/anime/groups")
            .query_param("bgmId", "568244");
        then.status(200).body(anime_json(
            568244,
            "Anime",
            &[
                release_json(
                    "1111111111111111111111111111111111111111",
                    "55",
                    "55",
                    "INTERNAL",
                    "1080p",
                ),
                release_json(
                    "2222222222222222222222222222222222222222",
                    "3",
                    "3",
                    "INTERNAL",
                    "1080p",
                ),
            ],
        ));
    });

    let outcome = provider(&server)
        .search(&SourceQuery {
            bgm_id: 568244,
            episode: Some(55),
            alternate_episode: Some(3),
            episode_offset: 0,
            titles: vec![],
        })
        .expect("搜索应成功");
    groups.assert_calls(1);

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
fn tolerates_null_optional_anibt_fields() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET)
            .path("/api/anime/groups")
            .query_param("bgmId", "400602");
        then.status(200).body(anime_json(
            400602,
            "Anime",
            &[r#"{"releaseId":"rel_null","title":"[TestGroup] Anime - 03 [WebRip 1080p]","size":null,"magnet":null,"episodeKey":null,"resolution":null,"format":null,"language":[],"subtitle":null,"customTags":[],"version":null,"torrentStorageId":null,"publishedAt":1788266849786}"#.to_owned()],
        ));
    });

    let outcome = provider(&server)
        .search(&SourceQuery {
            bgm_id: 400602,
            episode: Some(3),
            alternate_episode: None,
            episode_offset: 0,
            titles: vec![],
        })
        .expect("搜索应成功");

    assert_eq!(outcome.releases.len(), 1);
    let release = &outcome.releases[0];
    assert_eq!(release.episode, Some(3));
    assert_eq!(release.file_size, 0);
    assert!(release.magnet_url.is_empty());
    assert!(release
        .torrent_url
        .ends_with("/api/torrent/rel_null.torrent"));
    assert_eq!(release.published_at, "2026-09-01");
}

#[test]
fn uses_magnet_from_anibt_json_without_downloading_torrent() {
    let server = MockServer::start();
    let hash = "aabbccddeeff00112233445566778899aabbccdd";
    server.mock(|when, then| {
        when.method(GET)
            .path("/api/anime/groups")
            .query_param("bgmId", "400602");
        then.status(200).body(anime_json(
            400602,
            "Anime",
            &[release_json(hash, "3", "3", "INTERNAL", "1080p")],
        ));
    });

    let provider = provider(&server);
    let outcome = provider
        .search(&SourceQuery {
            bgm_id: 400602,
            episode: Some(3),
            alternate_episode: None,
            episode_offset: 0,
            titles: vec![],
        })
        .expect("搜索应成功");
    let magnet = provider
        .magnet(&outcome.releases[0])
        .expect("应直接复用 JSON 里的磁力");

    assert_eq!(magnet, outcome.releases[0].magnet_url);
    assert!(magnet.contains(hash));
}

#[test]
fn reports_rate_limit() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET).path("/api/anime/groups");
        then.status(429).header("retry-after", "7");
    });

    let error = provider(&server)
        .search(&SourceQuery {
            bgm_id: 400602,
            episode: Some(3),
            alternate_episode: None,
            episode_offset: 0,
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

#[test]
fn higher_quality_batch_can_outrank_single_episode() {
    let batch = item(
        "2222222222222222222222222222222222222222",
        "1",
        "1-12",
        "INTERNAL",
        "1080p",
    )
    .replace(
        "<anibt:fileSize>600000000</anibt:fileSize>",
        "<anibt:fileSize>12000000000</anibt:fileSize>",
    );
    let xml = feed(&[
        item(
            "1111111111111111111111111111111111111111",
            "3",
            "3",
            "NONE",
            "720p",
        ),
        batch,
    ]);
    let mut releases = parse_feed(&xml).expect("应能解析");
    rank(&mut releases, Some(3));
    assert_eq!(
        releases[0].infohash,
        "2222222222222222222222222222222222222222"
    );
}

#[test]
fn partial_batch_does_not_outrank_single_episode() {
    let xml = feed(&[
        item(
            "1111111111111111111111111111111111111111",
            "3",
            "3",
            "INTERNAL",
            "1080p",
        ),
        item(
            "2222222222222222222222222222222222222222",
            "1",
            "1-5",
            "INTERNAL",
            "1080p",
        ),
    ]);
    let mut releases = parse_feed(&xml).expect("应能解析");
    rank(&mut releases, Some(3));
    assert_eq!(
        releases[0].infohash,
        "1111111111111111111111111111111111111111"
    );
}
