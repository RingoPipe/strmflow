use super::grouping::{
    build_card_from_cached_meta, build_season_detail, select_best_tmdb_grouping, SelectedGrouping,
};
use super::migrate::{
    copy_season_shared_metadata_non_destructive, copy_show_root_metadata_non_destructive,
};
use super::parser::{
    extract_folder_identity, extract_season_from_folder_name, parse_video_episode_and_version,
    ParsedEpisodeFile,
};
use super::poster::read_confined_poster_under_roots;
use super::rules::evaluate_entry_against_rule;
use super::scanner::{
    group_bulk_subtree_into_raw_entries, is_movie_library_path, ScannedMediaEntry,
    ScannedSeasonBucket, ScannedVersionBucket,
};
use super::types::{
    EpisodeCellState, MediaCatalogCard, MediaCatalogEntryDetail, SeasonCatalogDetail,
    VersionEpisodeCell, VersionProgressRow,
};
use super::version_merge::{
    detect_mergeable_clusters, normalize_joint_group_tokens, replace_release_group_in_filename,
};
use crate::db::Database;
use crate::engine::media_migrate::LocalMoveConflictPolicy;
use crate::integrations::media_meta::{
    TmdbEpisodeGroupDetail, TmdbEpisodeGroupSeason, TmdbEpisodeInfo, TmdbSeasonBrief, TmdbTvSummary,
};
use crate::metadata::parse_nfo_str;
use crate::models::{
    AppConfig, MediaMetaCacheRecord, MediaMigrationCompletionScope, MediaMigrationGranularity,
    MediaMigrationRule, MediaMigrationVersionPolicy, MediaSeriesOverrideRecord,
};
use std::collections::BTreeMap;
use tempfile::TempDir;

#[test]
fn test_nfo_parser_extracts_tmdb_uniqueid_title_year_and_status() {
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
    <tvshow>
      <title><![CDATA[葬送的芙莉莲 &amp; 番外]]></title>
      <originaltitle>葬送のフリーレン</originaltitle>
      <year>2023</year>
      <status>Continuing</status>
      <uniqueid type="imdb">tt22248376</uniqueid>
      <uniqueid type="tmdb" default="true">209867</uniqueid>
      <plot>勇者一行打倒魔王之后的故事。</plot>
    </tvshow>"#;
    let parsed = parse_nfo_str(xml);
    assert_eq!(parsed.tmdb_id, Some(209867));
    assert_eq!(parsed.title, "葬送的芙莉莲 & 番外");
    assert_eq!(parsed.original_title, "葬送のフリーレン");
    assert_eq!(parsed.year, Some(2023));
    assert_eq!(parsed.status, "Continuing");
    assert!(parsed.plot.contains("勇者一行"));
}

#[test]
fn test_folder_and_episode_version_parsing() {
    assert_eq!(extract_season_from_folder_name("Season 2"), Some(2));
    assert_eq!(extract_season_from_folder_name("S01"), Some(1));
    assert_eq!(extract_season_from_folder_name("Specials"), Some(0));
    let (title, year, tmdb) = extract_folder_identity("世界最强的魔女 (2026) {tmdb-12345}");
    assert_eq!(title, "世界最强的魔女");
    assert_eq!(year, Some(2026));
    assert_eq!(tmdb, Some(12345));

    let cfg = AppConfig::default();
    let ep = parse_video_episode_and_version(
        "fid-5",
        "Show/Season 1/[LoliHouse] Show - S01E05 - 1080p WEB-DL 简繁日内封.mkv",
        "[LoliHouse] Show - S01E05 - 1080p WEB-DL 简繁日内封.mkv",
        Some(1),
        1_200_000_000,
        1_700_000_000,
        &cfg,
    )
    .expect("should parse episode");
    assert_eq!(ep.season, 1);
    assert_eq!(ep.episode, 5);
    assert_eq!(ep.release_group, "LoliHouse");
}

#[test]
fn test_select_best_tmdb_grouping_prefers_episode_group_when_default_mismatches() {
    let tv = TmdbTvSummary {
        id: 99,
        name: "MultiCour Anime".to_string(),
        seasons: vec![TmdbSeasonBrief {
            season_number: 1,
            episode_count: 24,
            ..Default::default()
        }],
        ..Default::default()
    };
    let eg = TmdbEpisodeGroupDetail {
        id: "eg-tv-split".to_string(),
        name: "TV 分季".to_string(),
        group_type: 6,
        groups: vec![
            TmdbEpisodeGroupSeason {
                order: 1,
                name: "Part 1".to_string(),
                episodes: (1..=12)
                    .map(|n| TmdbEpisodeInfo {
                        episode_number: n,
                        ..Default::default()
                    })
                    .collect(),
            },
            TmdbEpisodeGroupSeason {
                order: 2,
                name: "Part 2".to_string(),
                episodes: (1..=12)
                    .map(|n| TmdbEpisodeInfo {
                        episode_number: n,
                        ..Default::default()
                    })
                    .collect(),
            },
        ],
    };

    let mut local_default = BTreeMap::new();
    local_default.insert(1, 20);
    assert_eq!(
        select_best_tmdb_grouping(&local_default, &tv, std::slice::from_ref(&eg)),
        SelectedGrouping::TmdbDefault
    );

    let mut local_split = BTreeMap::new();
    local_split.insert(1, 12);
    local_split.insert(2, 11);
    assert_eq!(
        select_best_tmdb_grouping(&local_split, &tv, std::slice::from_ref(&eg)),
        SelectedGrouping::TmdbEpisodeGroup {
            id: "eg-tv-split".to_string(),
            name: "TV 分季".to_string(),
        }
    );
}

#[test]
fn test_build_season_matrix_three_states_and_rule_evaluation() {
    let mut eps_loli = BTreeMap::new();
    for ep in 1..=2 {
        eps_loli.insert(
            ep,
            ParsedEpisodeFile {
                file_id: format!("fid-{}", ep),
                season: 1,
                episode: ep,
                release_group: "LoliHouse".to_string(),
                quality: "1080p".to_string(),
                language: "简繁".to_string(),
                file_name: format!("S01E{:02}.mkv", ep),
                file_size: 500_000_000,
                modified_time: 1_700_000_000,
            },
        );
    }
    let mut versions = BTreeMap::new();
    versions.insert(
        "LoliHouse · 1080p".to_string(),
        ScannedVersionBucket {
            release_group: "LoliHouse".to_string(),
            quality: "1080p".to_string(),
            language: "简繁".to_string(),
            latest_modified_at: 1_700_000_000,
            episodes: eps_loli,
        },
    );
    let bucket = ScannedSeasonBucket {
        season_number: 1,
        folder_id: "sf-1".to_string(),
        folder_name: "Season 1".to_string(),
        versions,
    };
    let official = vec![
        TmdbEpisodeInfo {
            episode_number: 1,
            name: "Ep 1".to_string(),
            air_date: "2026-01-01".to_string(),
        },
        TmdbEpisodeInfo {
            episode_number: 2,
            name: "Ep 2".to_string(),
            air_date: "2026-01-08".to_string(),
        },
        TmdbEpisodeInfo {
            episode_number: 3,
            name: "Ep 3".to_string(),
            air_date: "2026-01-15".to_string(),
        },
        TmdbEpisodeInfo {
            episode_number: 4,
            name: "Ep 4".to_string(),
            air_date: "2026-02-01".to_string(),
        },
    ];
    let season = build_season_detail(&bucket, Some(&official), 4, false, "2026-01-20");
    assert_eq!(season.expected_episodes, 4);
    assert_eq!(season.aired_episodes, 3);
    assert!(!season.season_ended);
    let cells = &season.versions[0].cells;
    assert_eq!(cells[0].state, EpisodeCellState::Present);
    assert_eq!(cells[1].state, EpisodeCellState::Present);
    assert_eq!(cells[2].state, EpisodeCellState::AiredMissing);
    assert_eq!(cells[3].state, EpisodeCellState::Unaired);

    let ended_detail = MediaCatalogEntryDetail {
        card: MediaCatalogCard {
            folder_id: "show-1".to_string(),
            title: "TestShow".to_string(),
            series_ended: false,
            present_episodes: 12,
            ..Default::default()
        },
        seasons: vec![SeasonCatalogDetail {
            season_number: 1,
            season_name: "Season 1".to_string(),
            folder_id: "sf-1".to_string(),
            folder_name: "Season 1".to_string(),
            expected_episodes: 12,
            aired_episodes: 12,
            season_ended: true,
            latest_air_date: "2026-03-01".to_string(),
            mergeable_clusters: Vec::new(),
            versions: vec![
                VersionProgressRow {
                    version_key: "LoliHouse · 1080p".to_string(),
                    release_group: "LoliHouse".to_string(),
                    present_count: 12,
                    expected_count: 12,
                    aired_count: 12,
                    complete: true,
                    latest_modified_at: 1_700_000_000,
                    ..Default::default()
                },
                VersionProgressRow {
                    version_key: "ANi · 1080p".to_string(),
                    release_group: "ANi".to_string(),
                    present_count: 11,
                    expected_count: 12,
                    aired_count: 12,
                    complete: false,
                    latest_modified_at: 1_700_000_000,
                    ..Default::default()
                },
            ],
        }],
        ..Default::default()
    };

    let mut rule = MediaMigrationRule {
        granularity: MediaMigrationGranularity::Season,
        completion_scope: MediaMigrationCompletionScope::SeasonEnded,
        version_policy: MediaMigrationVersionPolicy::AllVersions,
        ..Default::default()
    };
    assert!(evaluate_entry_against_rule(&ended_detail, &rule, 1_701_000_000).is_empty());

    rule.version_policy = MediaMigrationVersionPolicy::PreferredGroups;
    rule.preferred_groups = vec!["LoliHouse".to_string()];
    assert_eq!(
        evaluate_entry_against_rule(&ended_detail, &rule, 1_701_000_000).len(),
        1
    );

    rule.version_policy = MediaMigrationVersionPolicy::AnyVersionQuietDays;
    rule.quiet_days = 7;
    assert!(evaluate_entry_against_rule(&ended_detail, &rule, 1_700_100_000).is_empty());
    assert_eq!(
        evaluate_entry_against_rule(&ended_detail, &rule, 1_701_000_000).len(),
        1
    );
}

#[test]
fn test_copy_show_root_metadata_non_destructive_and_sqlite_v7_crud() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("src_show");
    let dst = tmp.path().join("dst_show");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("tvshow.nfo"), "<tvshow/>").unwrap();
    std::fs::write(src.join("poster.jpg"), "img").unwrap();
    std::fs::write(src.join("other.txt"), "skip").unwrap();

    let copied =
        copy_show_root_metadata_non_destructive(&src, &dst, LocalMoveConflictPolicy::SkipExisting);
    assert_eq!(copied, 2);
    assert!(src.join("tvshow.nfo").exists());
    assert!(dst.join("tvshow.nfo").exists());
    assert!(dst.join("poster.jpg").exists());
    assert!(!dst.join("other.txt").exists());

    let db = Database::open(&tmp.path().join("v7.db")).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        db.upsert_media_meta_cache(MediaMetaCacheRecord {
            cache_key: "tmdb:tv:1".to_string(),
            provider: "tmdb".to_string(),
            payload_json: "{}".to_string(),
            fetched_at: 100,
            expires_at: 200,
        })
        .await
        .unwrap();
        assert!(db
            .get_media_meta_cache("tmdb:tv:1", 150)
            .await
            .unwrap()
            .is_some());
        assert!(db
            .get_media_meta_cache("tmdb:tv:1", 250)
            .await
            .unwrap()
            .is_none());

        db.upsert_media_series_override(MediaSeriesOverrideRecord {
            series_key: "drv:f1".to_string(),
            tmdb_id: Some(209867),
            bangumi_id: None,
            grouping_mode: "tmdb_episode_group".to_string(),
            episode_group_id: "eg1".to_string(),
            episode_group_name: "TV".to_string(),
            updated_at: 150,
        })
        .await
        .unwrap();
        let ov = db
            .get_media_series_override("drv:f1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ov.tmdb_id, Some(209867));

        let rule = MediaMigrationRule {
            id: "r1".to_string(),
            name: "完结番自动归档".to_string(),
            src_task_id: "t1".to_string(),
            dst_task_id: "t2".to_string(),
            ..Default::default()
        };
        db.upsert_media_migration_rule(&rule).await.unwrap();
        assert_eq!(db.list_media_migration_rules().await.unwrap().len(), 1);
        assert!(db.delete_media_migration_rule("r1").await.unwrap());
    });
}

#[test]
fn test_poster_direct_dir_and_season_fallback_and_confinement() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("strm");
    let show_dir = root.join("ShowPoster");
    std::fs::create_dir_all(show_dir.join("Season 1")).unwrap();
    std::fs::write(show_dir.join("Season 1").join("poster.jpg"), b"season-img").unwrap();

    let (bytes, mime) = read_confined_poster_under_roots(std::slice::from_ref(&root), "ShowPoster")
        .expect("season poster");
    assert_eq!(bytes, b"season-img");
    assert_eq!(mime, "image/jpeg");

    std::fs::write(show_dir.join("poster.png"), b"show-img").unwrap();
    let (bytes2, mime2) =
        read_confined_poster_under_roots(std::slice::from_ref(&root), "ShowPoster")
            .expect("show poster");
    assert_eq!(bytes2, b"show-img");
    assert_eq!(mime2, "image/png");

    // Traversal must be rejected
    assert!(read_confined_poster_under_roots(&[root], "../outside").is_none());
}

#[test]
fn test_connector_version_cluster_detection_and_safe_filename_rename() {
    assert_eq!(
        normalize_joint_group_tokens("喵萌奶茶屋&LoliHouse"),
        normalize_joint_group_tokens("LoliHouse@喵萌奶茶屋")
    );
    let versions = vec![
        VersionProgressRow {
            version_key: "喵萌奶茶屋&LoliHouse · 1080p".to_string(),
            release_group: "喵萌奶茶屋&LoliHouse".to_string(),
            quality: "1080p".to_string(),
            present_count: 6,
            expected_count: 12,
            file_ids: vec!["f1".into(), "f2".into()],
            cells: (1..=6)
                .map(|ep| VersionEpisodeCell {
                    episode: ep,
                    state: EpisodeCellState::Present,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        },
        VersionProgressRow {
            version_key: "喵萌奶茶屋@LoliHouse · 1080p".to_string(),
            release_group: "喵萌奶茶屋@LoliHouse".to_string(),
            quality: "1080p".to_string(),
            present_count: 6,
            expected_count: 12,
            file_ids: vec!["f7".into(), "f8".into()],
            cells: (7..=12)
                .map(|ep| VersionEpisodeCell {
                    episode: ep,
                    state: EpisodeCellState::Present,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        },
    ];
    let clusters = detect_mergeable_clusters(1, &versions);
    assert_eq!(clusters.len(), 1);
    assert!(clusters[0].is_complementary);
    assert_eq!(clusters[0].combined_episode_count, 12);
    assert_eq!(clusters[0].member_file_ids.len(), 4);

    let renamed = replace_release_group_in_filename(
        "药屋少女 S01E07 1080p 喵萌奶茶屋@LoliHouse.mkv",
        &["喵萌奶茶屋@LoliHouse".to_string()],
        "喵萌奶茶屋&LoliHouse",
    )
    .expect("should rename");
    assert_eq!(renamed, "药屋少女 S01E07 1080p 喵萌奶茶屋&LoliHouse.mkv");

    // Season shared metadata copy honors SkipExisting vs Overwrite
    let tmp = TempDir::new().unwrap();
    let src_s = tmp.path().join("src_s1");
    let dst_s = tmp.path().join("dst_s1");
    std::fs::create_dir_all(&src_s).unwrap();
    std::fs::create_dir_all(&dst_s).unwrap();
    std::fs::write(src_s.join("season.nfo"), "new-season").unwrap();
    std::fs::write(dst_s.join("season.nfo"), "old-season").unwrap();
    assert_eq!(
        copy_season_shared_metadata_non_destructive(
            &src_s,
            &dst_s,
            LocalMoveConflictPolicy::SkipExisting
        ),
        0
    );
    assert_eq!(
        std::fs::read_to_string(dst_s.join("season.nfo")).unwrap(),
        "old-season"
    );
    assert_eq!(
        copy_season_shared_metadata_non_destructive(
            &src_s,
            &dst_s,
            LocalMoveConflictPolicy::Overwrite
        ),
        1
    );
    assert_eq!(
        std::fs::read_to_string(dst_s.join("season.nfo")).unwrap(),
        "new-season"
    );

    // Version-granularity rule matches only complete individual versions
    let version_rule = MediaMigrationRule {
        granularity: MediaMigrationGranularity::Version,
        completion_scope: MediaMigrationCompletionScope::SeasonEnded,
        version_policy: MediaMigrationVersionPolicy::PreferredGroups,
        preferred_groups: vec!["LoliHouse".to_string()],
        ..Default::default()
    };
    let mut entry_for_version = MediaCatalogEntryDetail {
        card: MediaCatalogCard {
            folder_id: "show-v".to_string(),
            title: "Version Show".to_string(),
            any_season_ended: true,
            ..Default::default()
        },
        seasons: vec![SeasonCatalogDetail {
            season_number: 1,
            season_name: "Season 1".to_string(),
            folder_id: "s1-v".to_string(),
            folder_name: "Season 1".to_string(),
            expected_episodes: 12,
            aired_episodes: 12,
            season_ended: true,
            versions: vec![
                VersionProgressRow {
                    version_key: "LoliHouse · 1080p".to_string(),
                    release_group: "LoliHouse".to_string(),
                    quality: "1080p".to_string(),
                    present_count: 12,
                    expected_count: 12,
                    complete: true,
                    file_ids: vec!["vf1".to_string(), "vf2".to_string()],
                    ..Default::default()
                },
                VersionProgressRow {
                    version_key: "ANi · 1080p".to_string(),
                    release_group: "ANi".to_string(),
                    quality: "1080p".to_string(),
                    present_count: 12,
                    expected_count: 12,
                    complete: true,
                    file_ids: vec!["vf3".to_string()],
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    let matched_v = evaluate_entry_against_rule(&entry_for_version, &version_rule, 2_000_000);
    assert_eq!(matched_v.len(), 1);
    assert_eq!(matched_v[0].granularity, MediaMigrationGranularity::Version);
    assert_eq!(matched_v[0].version_key, "LoliHouse · 1080p");
    assert_eq!(matched_v[0].file_ids, vec!["vf1", "vf2"]);

    // Incomplete version must not match
    entry_for_version.seasons[0].versions[0].complete = false;
    let matched_none = evaluate_entry_against_rule(&entry_for_version, &version_rule, 2_000_000);
    assert!(matched_none.is_empty());
}

#[tokio::test]
async fn test_bulk_subtree_grouping_and_cache_only_fast_card_assembly() {
    use crate::models::CloudNode;
    use std::collections::HashMap;

    let mk_node = |id: &str, parent_id: &str, name: &str, is_dir: bool| CloudNode {
        id: id.to_string(),
        drive_id: "drv1".to_string(),
        parent_id: parent_id.to_string(),
        name: name.to_string(),
        mime_type: String::new(),
        is_dir,
        size: if is_dir { 0 } else { 1024 },
        md5_checksum: String::new(),
        modified_time: 1_700_000_000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    let all_nodes = vec![
        (
            mk_node("show1", "root", "ShowA (2026)", true),
            "ShowA (2026)".to_string(),
        ),
        (
            mk_node("s1", "show1", "Season 1", true),
            "ShowA (2026)/Season 1".to_string(),
        ),
        (
            mk_node("f1", "s1", "ShowA S01E01.mkv", false),
            "ShowA (2026)/Season 1/ShowA S01E01.mkv".to_string(),
        ),
        (
            mk_node("show2", "root", "MovieB (2025)", true),
            "MovieB (2025)".to_string(),
        ),
        (
            mk_node("f2", "show2", "MovieB.mkv", false),
            "MovieB (2025)/MovieB.mkv".to_string(),
        ),
    ];

    let grouped = group_bulk_subtree_into_raw_entries("root", all_nodes);
    assert_eq!(grouped.len(), 2);
    let show1 = grouped.iter().find(|(n, _, _)| n.id == "show1").unwrap();
    assert_eq!(show1.1.len(), 1);
    assert_eq!(show1.1[0].name, "Season 1");
    assert_eq!(show1.2.len(), 1);
    assert_eq!(show1.2[0].1, "Season 1/ShowA S01E01.mkv");

    // Verify bulk fresh cache listing excludes expired entries
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_bulk.db")).unwrap();
    db.upsert_media_meta_cache(MediaMetaCacheRecord {
        cache_key: "fresh-k".to_string(),
        provider: "tmdb".to_string(),
        payload_json: "{}".to_string(),
        fetched_at: 100,
        expires_at: 500,
    })
    .await
    .unwrap();
    db.upsert_media_meta_cache(MediaMetaCacheRecord {
        cache_key: "expired-k".to_string(),
        provider: "tmdb".to_string(),
        payload_json: "{}".to_string(),
        fetched_at: 100,
        expires_at: 200,
    })
    .await
    .unwrap();
    let fresh_map = db.list_fresh_media_meta_cache(300).await.unwrap();
    assert!(fresh_map.contains_key("fresh-k"));
    assert!(!fresh_map.contains_key("expired-k"));

    // Cache-only assembly with empty cache marks needs_remote_enrich=true without blocking
    let scanned_entry = ScannedMediaEntry {
        series_key: "drv1:show1".to_string(),
        task_id: "t1".to_string(),
        drive_id: "drv1".to_string(),
        folder_id: "show1".to_string(),
        folder_name: "ShowA (2026)".to_string(),
        rel_path: "ShowA (2026)".to_string(),
        cloud_path: "/Anime/ShowA (2026)".to_string(),
        has_local_poster: false,
        title: "ShowA".to_string(),
        original_title: String::new(),
        year: Some(2026),
        tmdb_id: Some(999),
        nfo_status: "Ended".to_string(),
        nfo_plot: String::new(),
        is_movie: false,
        total_video_files: 1,
        latest_modified_at: 1_700_000_000,
        seasons: BTreeMap::new(),
        movie_versions: Vec::new(),
    };
    let empty_cache: HashMap<String, MediaMetaCacheRecord> = HashMap::new();
    let (card_miss, needs_miss) =
        build_card_from_cached_meta(&scanned_entry, None, &empty_cache, true, true, "2026-04-01");
    assert!(needs_miss);
    assert!(card_miss.series_ended);
    assert!(card_miss.poster_url.contains("tmdb_id=999"));

    // Populating fresh cache eliminates remote enrich need
    let summary = TmdbTvSummary {
        id: 999,
        name: "ShowA Official".to_string(),
        status: "Ended".to_string(),
        ..Default::default()
    };
    let mut populated = HashMap::new();
    populated.insert(
        "tmdb:tv:999".to_string(),
        MediaMetaCacheRecord {
            cache_key: "tmdb:tv:999".to_string(),
            provider: "tmdb".to_string(),
            payload_json: serde_json::to_string(&summary).unwrap(),
            fetched_at: 100,
            expires_at: 999_999_999,
        },
    );
    let (card_hit, needs_hit) =
        build_card_from_cached_meta(&scanned_entry, None, &populated, true, true, "2026-04-01");
    assert!(!needs_hit);
    assert_eq!(card_hit.title, "ShowA Official");
    assert_eq!(card_hit.grouping_mode, "tmdb_default");
    assert!(card_hit.poster_url.contains("title="));
    assert!(card_hit.poster_url.contains("year=2026"));

    // Movie filenames with - 1080p / - 2160p / - 10bit must NEVER be parsed as episode 1080
    let cfg = AppConfig::default();
    assert!(parse_video_episode_and_version(
        "m1",
        "高校舰队 剧场版 (2020)/高校舰队 剧场版 (2020) - 1080p BluRay x265-LoliHouse.mkv",
        "高校舰队 剧场版 (2020) - 1080p BluRay x265-LoliHouse.mkv",
        None,
        5_000_000_000,
        1_700_000_000,
        &cfg,
    )
    .is_none());
    assert!(parse_video_episode_and_version(
        "m2",
        "Movie (2025)/Movie - 2160p HDR.mkv",
        "Movie - 2160p HDR.mkv",
        None,
        8_000_000_000,
        1_700_000_000,
        &cfg,
    )
    .is_none());
    assert!(parse_video_episode_and_version(
        "m3",
        "Movie (2025)/Movie - 10bit.mkv",
        "Movie - 10bit.mkv",
        None,
        2_000_000_000,
        1_700_000_000,
        &cfg,
    )
    .is_none());
    // Legitimate generic episode numbers still parse cleanly
    let valid_ep = parse_video_episode_and_version(
        "e5",
        "Show/Show - 05 [1080p].mkv",
        "Show - 05 [1080p].mkv",
        None,
        1_000_000_000,
        1_700_000_000,
        &cfg,
    )
    .expect("legitimate - 05 episode must still parse");
    assert_eq!(valid_ep.episode, 5);
    assert!(is_movie_library_path(
        "/EMBY/EMBY/Movie/高校舰队 剧场版 (2020)"
    ));
    assert!(!is_movie_library_path("/EMBY/EMBY/Anime/高校舰队 (2016)"));

    // Enhanced local poster discovery covers uppercase Poster.JPG, 第1季 subdir, and backdrop.jpg fallback
    let p_tmp = TempDir::new().unwrap();
    let p_root = p_tmp.path().join("out");
    let show_bd = p_root.join("BackdropShow");
    std::fs::create_dir_all(&show_bd).unwrap();
    std::fs::write(show_bd.join("backdrop.jpg"), b"bd-img").unwrap();
    let (bd_bytes, _) =
        read_confined_poster_under_roots(std::slice::from_ref(&p_root), "BackdropShow")
            .expect("backdrop fallback");
    assert_eq!(bd_bytes, b"bd-img");

    let show_cn = p_root.join("CnSeasonShow");
    std::fs::create_dir_all(show_cn.join("第1季")).unwrap();
    std::fs::write(show_cn.join("第1季").join("Poster.JPG"), b"cn-poster").unwrap();
    let (cn_bytes, _) =
        read_confined_poster_under_roots(std::slice::from_ref(&p_root), "CnSeasonShow")
            .expect("cn season poster");
    assert_eq!(cn_bytes, b"cn-poster");
}
