use super::grouping::{build_season_detail, select_best_tmdb_grouping, SelectedGrouping};
use super::migrate::copy_show_root_metadata_non_destructive;
use super::parser::{
    extract_folder_identity, extract_season_from_folder_name, parse_video_episode_and_version,
    ParsedEpisodeFile,
};
use super::rules::evaluate_entry_against_rule;
use super::scanner::{ScannedSeasonBucket, ScannedVersionBucket};
use super::types::{
    EpisodeCellState, MediaCatalogCard, MediaCatalogEntryDetail, SeasonCatalogDetail,
    VersionProgressRow,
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
