use std::time::Duration;

use httpmock::prelude::*;
use mocchi_source::{AnimeGarden, AnimeGardenConfig, Provider, SourceQuery};

fn provider(server: &MockServer) -> AnimeGarden {
    AnimeGarden::new(AnimeGardenConfig {
        base: server.base_url(),
        timeout: Duration::from_secs(3),
    })
}

fn query(bgm_id: i32, episode: u32) -> SourceQuery {
    SourceQuery {
        bgm_id,
        episode: Some(episode),
        alternate_episode: None,
        episode_offset: 0,
        titles: vec!["上伊那牡丹，酒醉身姿似百合花般".to_owned()],
    }
}

fn feed(items: &[String]) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:animegarden="https://animes.garden/ns/rss/1.0">
<channel><title>Anime Garden</title>{}</channel>
</rss>"#,
        items.join("")
    )
}

fn item(infohash: &str, link: &str, title: &str, size: u64, pub_date: &str) -> String {
    format!(
        r#"<item>
<title>{title}</title>
<link>{link}</link>
<guid isPermaLink="true">{link}</guid>
<pubDate>{pub_date}</pubDate>
<animegarden:subjectId>543360</animegarden:subjectId>
<enclosure url="magnet:?xt=urn:btih:{infohash}&amp;dn=&amp;tr=udp%3A%2F%2Ftracker.example%3A8000%2Fannounce" length="{size}" type="application/x-bittorrent"/>
</item>"#
    )
}

#[test]
fn fetch_by_subject_returns_exact_episode() {
    let server = MockServer::start();
    let feed_mock = server.mock(|when, then| {
        when.method(GET)
            .path("/feed.xml")
            .query_param("subject", "543360")
            .query_param("pageSize", "300");
        then.status(200).body(feed(&[
            item(
                "4IWL6OZDU7QHU6LQMSSFLCBXLZ4FUMNT",
                "https://animes.garden/detail/dmhy/723178",
                "[北宇治字幕组] 上伊那牡丹，酒醉身姿似百合 / Kamiina Botan, Yoeru Sugata wa Yuri no Hana [12][WebRip][1080p][HEVC_AAC][简繁日内封]",
                567_803_904,
                "Mon, 20 Jul 2026 18:58:00 GMT",
            ),
            item(
                "1111111111111111111111111111111111111111",
                "https://animes.garden/detail/moe/abc123",
                "[悠哈璃羽字幕社][上伊那牡丹，酒醉身姿似百合花般][03][1080p][CHS]",
                400_000_000,
                "Sat, 11 Jul 2026 12:00:00 GMT",
            ),
        ]));
    });

    let outcome = provider(&server)
        .search(&query(543360, 12))
        .expect("搜索应成功");
    feed_mock.assert();

    assert_eq!(outcome.releases.len(), 1);
    let release = &outcome.releases[0];
    assert_eq!(release.infohash, "e22cbf3b23a7e07a797064a45588375e785a31b3");
    assert!(release
        .magnet_url
        .contains("xt=urn:btih:e22cbf3b23a7e07a797064a45588375e785a31b3"));
    assert!(release.magnet_url.contains("tracker.example"));
    assert_eq!(release.source, "动漫花园");
    assert_eq!(release.episode_key, "12");
    assert_eq!(release.file_size, 567_803_904);
    assert_eq!(release.group, "北宇治字幕组");
    assert_eq!(release.resolution, "1080p");
    assert_eq!(release.page_url, "https://animes.garden/detail/dmhy/723178");
    assert_eq!(release.bgm_id, Some(543360));
    assert!(outcome.note.is_none());
}

#[test]
fn falls_back_to_batch_and_marks_moe_source() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET)
            .path("/feed.xml")
            .query_param("subject", "543360");
        then.status(200).body(feed(&[item(
            "2222222222222222222222222222222222222222",
            "https://animes.garden/detail/moe/abc123",
            "[悠哈璃羽字幕社][上伊那牡丹，酒醉身姿似百合花般][01-12][1080p][CHS]",
            4_800_000_000,
            "Sat, 11 Jul 2026 12:00:00 GMT",
        )]));
    });

    let outcome = provider(&server)
        .search(&query(543360, 12))
        .expect("搜索应成功");

    assert_eq!(outcome.releases.len(), 1);
    assert_eq!(outcome.releases[0].source, "萌番组");
    assert_eq!(outcome.releases[0].episode_key, "1-12");
    assert!(outcome.note.expect("note").contains("合集"));
}

#[test]
fn skips_request_without_bangumi_id() {
    let server = MockServer::start();
    let feed_mock = server.mock(|when, then| {
        when.method(GET).path("/feed.xml");
        then.status(200).body(feed(&[]));
    });

    let outcome = provider(&server).search(&query(0, 1)).expect("搜索应成功");

    assert!(outcome.releases.is_empty());
    assert!(outcome.note.is_none());
    feed_mock.assert_calls(0);
}

#[test]
fn unknown_subject_is_an_empty_result() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET).path("/feed.xml");
        then.status(404).body("not found");
    });

    let outcome = provider(&server)
        .search(&query(999999, 1))
        .expect("404 应视为没有资源");

    assert!(outcome.releases.is_empty());
    assert_eq!(outcome.note.as_deref(), Some("没有找到本集资源"));
}
