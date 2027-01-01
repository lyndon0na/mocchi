use std::time::Duration;

use httpmock::prelude::*;
use mocchi_source::{Provider, RssSite, Site, SiteConfig, SourceQuery};

fn site(server: &MockServer, kind: Site) -> RssSite {
    RssSite::new(
        kind,
        SiteConfig {
            base: server.base_url(),
            timeout: Duration::from_secs(3),
        },
    )
}

fn query(title: &str, episode: u32) -> SourceQuery {
    SourceQuery {
        bgm_id: 400602,
        episode: Some(episode),
        alternate_episode: None,
        episode_offset: 0,
        titles: vec![title.to_owned()],
    }
}

fn query_with_alternate(title: &str, episode: u32, alternate: u32) -> SourceQuery {
    SourceQuery {
        bgm_id: 568244,
        episode: Some(episode),
        alternate_episode: Some(alternate),
        episode_offset: 0,
        titles: vec![title.to_owned()],
    }
}

fn dmhy_feed() -> String {
    r#"<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/">
<channel>
<title>動漫花園資源網</title>
<item>
<title><![CDATA[【喵萌奶茶屋】★01月新番★[葬送的芙莉莲 / Sousou no Frieren][29-38][BDRip][1080p][繁日双语]]]></title>
<link>http://share.dmhy.org/topics/view/729092_01_Sousou_no_Frieren_29-38.html</link>
<pubDate>Sat, 17 Oct 2026 23:42:42 +0800</pubDate>
<description><![CDATA[test]]></description>
<enclosure url="magnet:?xt=urn:btih:RZHII4NSE3RRD233HN3UO3XMPA2AKLN5&amp;dn=&amp;tr=udp%3A%2F%2Ftracker.example%3A8000%2Fannounce" length="1" type="application/x-bittorrent"></enclosure>
<author><![CDATA[nekomoekissaten]]></author>
<guid isPermaLink="true">http://share.dmhy.org/topics/view/729092_01_Sousou_no_Frieren_29-38.html</guid>
</item>
</channel>
</rss>"#
        .to_owned()
}

fn mikan_feed() -> String {
    r#"<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0">
<channel>
<title>Mikan Project</title>
<item>
<guid isPermaLink="false">[北宇治字幕组] 葬送的芙莉莲 [38][WebRip][HEVC_AAC][简繁日内封]</guid>
<link>https://mikanani.me/Home/Episode/1111111111111111111111111111111111111111</link>
<title>[北宇治字幕组] 葬送的芙莉莲 [38][WebRip][HEVC_AAC][简繁日内封]</title>
<description>test</description>
<torrent xmlns="https://mikanani.me/0.1/">
<link>https://mikanani.me/Home/Episode/1111111111111111111111111111111111111111</link>
<contentLength>600000000</contentLength>
<pubDate>2026-10-17T23:42:00</pubDate>
</torrent>
<enclosure type="application/x-bittorrent" length="600000000" url="https://mikanani.me/Download/20261017/1111111111111111111111111111111111111111.torrent" />
</item>
</channel>
</rss>"#
        .to_owned()
}

fn nyaa_feed() -> String {
    r#"<?xml version="1.0" encoding="utf-8"?>
<rss xmlns:nyaa="https://nyaa.si/xmlns/nyaa" version="2.0">
<channel>
<title>Nyaa</title>
<item>
<title>[Erai-raws] Sousou no Frieren - 38 [1080p CR WEBRip HEVC AAC][MultiSub]</title>
<link>https://nyaa.si/download/2160092.torrent</link>
<guid isPermaLink="true">https://nyaa.si/view/2160092</guid>
<pubDate>Sat, 12 Sep 2026 15:45:00 -0000</pubDate>
<nyaa:infoHash>ef3e7ad1b12bdd9fc341691d8866cd1fa8374a4b</nyaa:infoHash>
<nyaa:categoryId>1_2</nyaa:categoryId>
<nyaa:category>Anime - English-translated</nyaa:category>
<nyaa:size>6.6 GiB</nyaa:size>
</item>
</channel>
</rss>"#
        .to_owned()
}

fn season_feed(include_other_season: bool, include_target_season: bool) -> String {
    let mut items = Vec::new();
    if include_other_season {
        items.push(
            r#"<item>
<guid isPermaLink="false">1111111111111111111111111111111111111111</guid>
<link>https://mikanani.me/Home/Episode/1111111111111111111111111111111111111111</link>
<title>[DBD-Raws][Kusuriya no Hitorigoto S2][08][1080P][BDRip][HEVC-10bit][FLAC]</title>
<description>test</description>
<torrent xmlns="https://mikanani.me/0.1/">
<contentLength>600000000</contentLength>
<pubDate>2025-02-20T23:42:00</pubDate>
</torrent>
<enclosure type="application/x-bittorrent" length="600000000" url="https://mikanani.me/Download/20250220/1111111111111111111111111111111111111111.torrent" />
</item>"#,
        );
    }
    if include_target_season {
        items.push(
            r#"<item>
<guid isPermaLink="false">2222222222222222222222222222222222222222</guid>
<link>https://mikanani.me/Home/Episode/2222222222222222222222222222222222222222</link>
<title>[DBD-Raws][Kusuriya no Hitorigoto S3][08][1080P][BDRip][HEVC-10bit][FLAC]</title>
<description>test</description>
<torrent xmlns="https://mikanani.me/0.1/">
<contentLength>600000000</contentLength>
<pubDate>2026-11-20T23:42:00</pubDate>
</torrent>
<enclosure type="application/x-bittorrent" length="600000000" url="https://mikanani.me/Download/20261120/2222222222222222222222222222222222222222.torrent" />
</item>"#,
        );
    }
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0">
<channel><title>Mikan Project</title>{}</channel>
</rss>"#,
        items.join("")
    )
}

fn episode_numbering_feed() -> String {
    let items = [
        (
            "1111111111111111111111111111111111111111",
            "[Group][Kusuriya no Hitorigoto 第三季][03][1080p][BDRip]",
        ),
        (
            "2222222222222222222222222222222222222222",
            "[Group] Kusuriya no Hitorigoto - 55 [1080p][BDRip]",
        ),
        (
            "3333333333333333333333333333333333333333",
            "[Group][Kusuriya no Hitorigoto 第三季][01-12][1080p][BDRip]",
        ),
        (
            "4444444444444444444444444444444444444444",
            "[Group] Kusuriya no Hitorigoto [49-60][1080p][BDRip]",
        ),
    ];
    let body = items
        .iter()
        .map(|(infohash, title)| {
            format!(
                r#"<item>
<guid isPermaLink="false">{infohash}</guid>
<link>https://mikanani.me/Home/Episode/{infohash}</link>
<title>{title}</title>
<description>test</description>
<torrent xmlns="https://mikanani.me/0.1/">
<contentLength>600000000</contentLength>
<pubDate>2026-11-20T23:42:00</pubDate>
</torrent>
<enclosure type="application/x-bittorrent" length="600000000" url="https://mikanani.me/Download/20261120/{infohash}.torrent" />
</item>"#
            )
        })
        .collect::<Vec<_>>()
        .join("");
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0">
<channel><title>Mikan Project</title>{body}</channel>
</rss>"#
    )
}

fn feed_with_items(items: &[(&str, &str)]) -> String {
    let body = items
        .iter()
        .map(|(infohash, title)| {
            format!(
                r#"<item>
<guid isPermaLink="false">{infohash}</guid>
<link>https://mikanani.me/Home/Episode/{infohash}</link>
<title>{title}</title>
<description>test</description>
<torrent xmlns="https://mikanani.me/0.1/">
<contentLength>600000000</contentLength>
<pubDate>2026-11-20T23:42:00</pubDate>
</torrent>
<enclosure type="application/x-bittorrent" length="600000000" url="https://mikanani.me/Download/20261120/{infohash}.torrent" />
</item>"#
            )
        })
        .collect::<Vec<_>>()
        .join("");
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0">
<channel><title>Mikan Project</title>{body}</channel>
</rss>"#
    )
}

#[test]
fn dmhy_search_parses_magnet_and_falls_back_to_batch() {
    let server = MockServer::start();
    let feed = server.mock(|when, then| {
        when.method(GET)
            .path("/topics/rss/rss.xml")
            .query_param("keyword", "葬送的芙莉莲");
        then.status(200).body(dmhy_feed());
    });

    let outcome = site(&server, Site::Dmhy)
        .search(&query("葬送的芙莉莲", 38))
        .expect("搜索应成功");
    feed.assert();

    assert_eq!(outcome.releases.len(), 1);
    let release = &outcome.releases[0];
    assert_eq!(release.infohash, "8e4e8471b226e311eb7b3b77476eec7834052dbd");
    assert!(release
        .magnet_url
        .contains("xt=urn:btih:8e4e8471b226e311eb7b3b77476eec7834052dbd"));
    assert!(release.magnet_url.contains("tracker.example"));
    assert_eq!(release.group, "喵萌奶茶屋");
    assert_eq!(release.source, "动漫花园");
    assert_eq!(release.resolution, "1080p");
    assert_eq!(release.episode_key, "29-38");
    assert_eq!(release.languages, vec!["CHT"]);
    assert!(outcome.note.unwrap().contains("合集"));
}

#[test]
fn mikan_search_parses_episode_link_and_size() {
    let server = MockServer::start();
    let feed = server.mock(|when, then| {
        when.method(GET)
            .path("/RSS/Search")
            .query_param("searchstr", "葬送的芙莉莲");
        then.status(200).body(mikan_feed());
    });

    let outcome = site(&server, Site::Mikan)
        .search(&query("葬送的芙莉莲", 38))
        .expect("搜索应成功");
    feed.assert();

    assert_eq!(outcome.releases.len(), 1);
    let release = &outcome.releases[0];
    assert_eq!(release.infohash, "1111111111111111111111111111111111111111");
    assert_eq!(release.file_size, 600_000_000);
    assert_eq!(release.group, "北宇治字幕组");
    assert_eq!(release.source, "Mikan");
    assert_eq!(release.subtitle, "INTERNAL");
    assert_eq!(release.languages, vec!["CHS", "CHT"]);
    assert!(release.torrent_url.ends_with(".torrent"));
    assert!(outcome.note.is_none());
}

#[test]
fn mikan_search_rejects_other_anime_with_a_shared_title_word() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET)
            .path("/RSS/Search")
            .query_param("searchstr", "日常");
        then.status(200).body(
            r#"<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0">
<channel><title>Mikan Project</title>
<item>
<guid isPermaLink="false">1111111111111111111111111111111111111111</guid>
<link>https://mikanani.me/Home/Episode/1111111111111111111111111111111111111111</link>
<title>[LoliHouse] 女仆小姐的贪吃日常 / Maid-san wa Taberu dake - 01 [WebRip 1080p]</title>
<description>test</description>
<torrent xmlns="https://mikanani.me/0.1/">
<contentLength>600000000</contentLength>
<pubDate>2026-11-20T23:42:00</pubDate>
</torrent>
<enclosure type="application/x-bittorrent" length="600000000" url="https://mikanani.me/Download/20261120/1111111111111111111111111111111111111111.torrent" />
</item>
<item>
<guid isPermaLink="false">2222222222222222222222222222222222222222</guid>
<link>https://mikanani.me/Home/Episode/2222222222222222222222222222222222222222</link>
<title>[7³ACG] 日常/Nichijou S01 | 01-26+SPx1 [简繁字幕] BDrip 1080p</title>
<description>test</description>
<torrent xmlns="https://mikanani.me/0.1/">
<contentLength>12000000000</contentLength>
<pubDate>2026-11-19T23:42:00</pubDate>
</torrent>
<enclosure type="application/x-bittorrent" length="12000000000" url="https://mikanani.me/Download/20261119/2222222222222222222222222222222222222222.torrent" />
</item>
</channel>
</rss>"#,
        );
    });

    let outcome = site(&server, Site::Mikan)
        .search(&query("日常", 1))
        .expect("搜索应成功");

    assert_eq!(outcome.releases.len(), 1);
    assert_eq!(
        outcome.releases[0].infohash,
        "2222222222222222222222222222222222222222"
    );
    assert!(outcome.note.expect("note").contains("合集"));
}

#[test]
fn filters_candidates_from_other_explicit_seasons() {
    let server = MockServer::start();
    let feed = server.mock(|when, then| {
        when.method(GET)
            .path("/RSS/Search")
            .query_param("searchstr", "Kusuriya no Hitorigoto 第三季");
        then.status(200).body(season_feed(true, true));
    });

    let outcome = site(&server, Site::Mikan)
        .search(&query("Kusuriya no Hitorigoto 第三季", 8))
        .expect("搜索应成功");
    feed.assert();

    assert_eq!(outcome.releases.len(), 1);
    assert_eq!(
        outcome.releases[0].infohash,
        "2222222222222222222222222222222222222222"
    );
}

#[test]
fn reports_when_only_other_seasons_are_available() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET)
            .path("/RSS/Search")
            .query_param("searchstr", "Kusuriya no Hitorigoto 第三季");
        then.status(200).body(season_feed(true, false));
    });

    let outcome = site(&server, Site::Mikan)
        .search(&query("Kusuriya no Hitorigoto 第三季", 8))
        .expect("搜索应成功");

    assert!(outcome.releases.is_empty());
    assert!(outcome.note.expect("note").contains("已过滤其它季数"));
}

#[test]
fn filters_later_seasons_when_the_first_season_has_no_marker() {
    let server = MockServer::start();
    let feed = server.mock(|when, then| {
        when.method(GET)
            .path("/RSS/Search")
            .query_param("searchstr", "Boku no Kokoro no Yabai Yatsu");
        then.status(200).body(
            r#"<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0">
<channel><title>Mikan Project</title>
<item>
<guid isPermaLink="false">1111111111111111111111111111111111111111</guid>
<link>https://mikanani.me/Home/Episode/1111111111111111111111111111111111111111</link>
<title>[Sakurato] Boku no Kokoro no Yabai Yatsu 2nd Season [02][HEVC-10bit 1080p AAC][CHS&amp;CHT]</title>
<description>test</description>
<torrent xmlns="https://mikanani.me/0.1/">
<contentLength>600000000</contentLength>
<pubDate>2024-01-14T23:42:00</pubDate>
</torrent>
<enclosure type="application/x-bittorrent" length="600000000" url="https://mikanani.me/Download/20240114/1111111111111111111111111111111111111111.torrent" />
</item>
<item>
<guid isPermaLink="false">2222222222222222222222222222222222222222</guid>
<link>https://mikanani.me/Home/Episode/2222222222222222222222222222222222222222</link>
<title>[Sakurato] Boku no Kokoro no Yabai Yatsu [02][HEVC-10bit 1080p AAC][CHS&amp;CHT]</title>
<description>test</description>
<torrent xmlns="https://mikanani.me/0.1/">
<contentLength>600000000</contentLength>
<pubDate>2023-04-14T23:42:00</pubDate>
</torrent>
<enclosure type="application/x-bittorrent" length="600000000" url="https://mikanani.me/Download/20230414/2222222222222222222222222222222222222222.torrent" />
</item>
</channel>
</rss>"#,
        );
    });

    let outcome = site(&server, Site::Mikan)
        .search(&query("Boku no Kokoro no Yabai Yatsu", 2))
        .expect("搜索应成功");
    feed.assert();

    assert_eq!(outcome.releases.len(), 1);
    assert_eq!(
        outcome.releases[0].infohash,
        "2222222222222222222222222222222222222222"
    );
}

#[test]
fn keeps_all_seasons_when_the_query_looks_like_an_unmarked_sequel() {
    let server = MockServer::start();
    let feed = server.mock(|when, then| {
        when.method(GET)
            .path("/RSS/Search")
            .query_param("searchstr", "Kusuriya no Hitorigoto 最终季");
        then.status(200).body(season_feed(true, true));
    });

    let outcome = site(&server, Site::Mikan)
        .search(&query("Kusuriya no Hitorigoto 最终季", 8))
        .expect("搜索应成功");
    feed.assert();

    assert_eq!(outcome.releases.len(), 2);
}

#[test]
fn accepts_both_continuous_and_local_episode_numbers() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET)
            .path("/RSS/Search")
            .query_param("searchstr", "Kusuriya no Hitorigoto 第三季");
        then.status(200).body(episode_numbering_feed());
    });

    let outcome = site(&server, Site::Mikan)
        .search(&query_with_alternate(
            "Kusuriya no Hitorigoto 第三季",
            55,
            3,
        ))
        .expect("搜索应成功");

    assert_eq!(outcome.releases.len(), 4);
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
    assert!(outcome
        .releases
        .iter()
        .any(|release| release.episode_key == "1-12"));
    assert!(outcome
        .releases
        .iter()
        .any(|release| release.episode_key == "49-60"));
}

#[test]
fn batches_record_the_episode_number_they_actually_cover() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET)
            .path("/RSS/Search")
            .query_param("searchstr", "Kusuriya no Hitorigoto 第三季");
        then.status(200).body(episode_numbering_feed());
    });

    let outcome = site(&server, Site::Mikan)
        .search(&query_with_alternate(
            "Kusuriya no Hitorigoto 第三季",
            58,
            6,
        ))
        .expect("搜索应成功");

    assert_eq!(outcome.releases.len(), 2);
    let local = outcome
        .releases
        .iter()
        .find(|release| release.episode_key == "1-12")
        .expect("本季合集");
    assert_eq!(local.source_episode, Some(6));
    let continuous = outcome
        .releases
        .iter()
        .find(|release| release.episode_key == "49-60")
        .expect("连续合集");
    assert_eq!(continuous.source_episode, Some(58));
}

#[test]
fn nyaa_search_parses_info_hash_size_and_episode() {
    let server = MockServer::start();
    let feed = server.mock(|when, then| {
        when.method(GET)
            .path("/")
            .query_param("page", "rss")
            .query_param("q", "Sousou no Frieren")
            .query_param("c", "1_0")
            .query_param("f", "0");
        then.status(200).body(nyaa_feed());
    });

    let outcome = site(&server, Site::Nyaa)
        .search(&query("Sousou no Frieren", 38))
        .expect("搜索应成功");
    feed.assert();

    assert_eq!(outcome.releases.len(), 1);
    let release = &outcome.releases[0];
    assert_eq!(release.episode, Some(38));
    assert_eq!(release.infohash, "ef3e7ad1b12bdd9fc341691d8866cd1fa8374a4b");
    assert_eq!(release.group, "Erai-raws");
    assert_eq!(release.source, "Nyaa");
    assert_eq!(release.resolution, "1080p");
    assert_eq!(release.file_size, 7_086_696_038);
    assert!(release.tags.iter().any(|tag| tag == "WebRip"));
    assert!(release.torrent_url.ends_with(".torrent"));
    assert!(outcome.note.is_none());
}

#[test]
fn searches_every_title_alias_and_merges_the_results() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET)
            .path("/RSS/Search")
            .query_param("searchstr", "Alias One");
        then.status(200).body(feed_with_items(&[(
            "1111111111111111111111111111111111111111",
            "[Group] Alias One - 01 [1080p]",
        )]));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/RSS/Search")
            .query_param("searchstr", "Alias Two");
        then.status(200).body(feed_with_items(&[(
            "2222222222222222222222222222222222222222",
            "[Group] Alias Two - 01 [1080p]",
        )]));
    });

    let outcome = site(&server, Site::Mikan)
        .search(&SourceQuery {
            bgm_id: 0,
            episode: Some(1),
            alternate_episode: None,
            episode_offset: 0,
            titles: vec!["Alias One".to_owned(), "Alias Two".to_owned()],
        })
        .expect("搜索应成功");

    assert_eq!(outcome.releases.len(), 2);
    assert!(outcome
        .releases
        .iter()
        .any(|release| release.infohash == "1111111111111111111111111111111111111111"));
    assert!(outcome
        .releases
        .iter()
        .any(|release| release.infohash == "2222222222222222222222222222222222222222"));
}

#[test]
fn keeps_full_collection_without_an_episode_range() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET)
            .path("/RSS/Search")
            .query_param("searchstr", "日常");
        then.status(200).body(feed_with_items(&[(
            "1111111111111111111111111111111111111111",
            "[Group] 日常 [全集][1080p]",
        )]));
    });

    let outcome = site(&server, Site::Mikan)
        .search(&query("日常", 3))
        .expect("搜索应成功");

    assert_eq!(outcome.releases.len(), 1);
    assert!(outcome.releases[0].full_collection);
    assert_eq!(outcome.releases[0].source_episode, Some(3));
}

#[test]
fn rejects_group_name_and_sequel_prefix_false_positives() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET)
            .path("/RSS/Search")
            .query_param("searchstr", "Naruto");
        then.status(200).body(feed_with_items(&[
            (
                "1111111111111111111111111111111111111111",
                "[Naruto-Kun.Hu] Spy X Family 3 - 01 [1080p]",
            ),
            (
                "2222222222222222222222222222222222222222",
                "[Group] Naruto Shippuden - 01 [1080p]",
            ),
            (
                "3333333333333333333333333333333333333333",
                "[Group] Naruto - 01 [1080p]",
            ),
        ]));
    });

    let outcome = site(&server, Site::Mikan)
        .search(&query("Naruto", 1))
        .expect("搜索应成功");

    assert_eq!(outcome.releases.len(), 1);
    assert_eq!(
        outcome.releases[0].infohash,
        "3333333333333333333333333333333333333333"
    );
}
