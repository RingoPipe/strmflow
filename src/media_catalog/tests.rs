use super::grouping::{
    assemble_catalog_card, build_card_from_cached_meta, build_catalog_poster_url,
    build_movie_version_rows, build_season_detail, is_likely_anime, resolve_entry_overview,
    resolve_non_default_season_episodes, select_best_tmdb_grouping, tmdb_default_seasons_fit,
    CardAssemblyContext, SelectedGrouping,
};
use super::migrate::{
    apply_transfer_result, copy_season_shared_metadata_non_destructive,
    copy_show_root_metadata_non_destructive, join_confined_child,
};
use super::parser::{
    build_version_key, extract_folder_identity, extract_season_from_folder_name,
    parse_movie_version, parse_video_episode_and_version, ParsedEpisodeFile,
};
use super::poster::{
    collect_task_local_roots, find_local_poster_in_dir, read_confined_poster_under_roots,
    read_confined_poster_under_roots_for_width, LocalPosterRead,
};
use super::poster_thumb::{
    build_local_thumb_cache_key, build_remote_thumb_cache_key, clear_poster_thumb_cache,
    normalize_poster_target_width, resize_poster_bytes, thumbnail_poster_with_cache,
    PosterThumbCache, DEFAULT_POSTER_THUMB_WIDTH, MAX_POSTER_THUMB_WIDTH, MIN_POSTER_THUMB_WIDTH,
};
use super::rules::evaluate_entry_against_rule;
use super::scanner::{
    build_scanned_media_entry, group_bulk_subtree_into_raw_entries, has_explicit_tv_episode_tag,
    is_movie_library_path, is_video_name, resolve_task_root_cloud_and_local, scan_local_dir_fast,
    task_video_exts, EntryScanContext, ScannedMediaEntry, ScannedSeasonBucket,
    ScannedVersionBucket,
};
use super::types::{
    EpisodeCellState, MediaCatalogCard, MediaCatalogEntryDetail, MediaCatalogMigrateResp,
    SeasonCatalogDetail, VersionEpisodeCell, VersionProgressRow,
};
use super::version_merge::{
    detect_mergeable_clusters, normalize_joint_group_tokens, rename_local_strm_and_paired_meta,
    replace_release_group_in_filename, resolve_local_dir_for_cloud_file,
};
use crate::db::Database;
use crate::engine::media_migrate::{FmMoveMigrationSummary, LocalMoveConflictPolicy};
use crate::filemanager::FmOpResult;
use crate::integrations::media_meta::{
    BangumiEpisodeInfo, BangumiSubjectDetail, TmdbEpisodeGroupBrief, TmdbEpisodeGroupDetail,
    TmdbEpisodeGroupSeason, TmdbEpisodeInfo, TmdbMovieSummary, TmdbSeasonBrief, TmdbTvSummary,
};
use crate::metadata::parse_nfo_str;
use crate::models::{
    AppConfig, CloudNode, DriveRecord, MediaMetaCacheRecord, MediaMigrationCompletionScope,
    MediaMigrationConnectorClusterPolicy, MediaMigrationExecutionMode, MediaMigrationGranularity,
    MediaMigrationRule, MediaMigrationVersionPolicy, MediaSeriesOverrideRecord, SyncTask,
    TaskFolderMapping,
};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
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

fn assert_movie_filename_episode_exclusions_and_posters() {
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

#[tokio::test]
async fn test_bulk_subtree_grouping_and_cache_only_fast_card_assembly() {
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
        nfo_genres: Vec::new(),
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

    assert_movie_filename_episode_exclusions_and_posters();
}

fn make_drive(drive_id: &str, drive_name: &str) -> DriveRecord {
    DriveRecord {
        drive_id: drive_id.to_string(),
        account_id: "acc1".to_string(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "manual".to_string(),
        pull_concurrency: 1,
        pull_stream_cap: 1,
        pull_calibrated_at: None,
        drive_name: drive_name.to_string(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: crate::models::CloudProviderType::GoogleDrive,
        provider_config_json: "{}".to_string(),
    }
}

fn make_cloud_node(id: &str, parent_id: &str, name: &str, is_dir: bool) -> CloudNode {
    CloudNode {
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
    }
}

fn make_scanned_entry(title: &str, is_movie: bool) -> ScannedMediaEntry {
    ScannedMediaEntry {
        series_key: "drv1:f1".to_string(),
        task_id: "t1".to_string(),
        drive_id: "drv1".to_string(),
        folder_id: "f1".to_string(),
        folder_name: title.to_string(),
        rel_path: title.to_string(),
        cloud_path: format!("/TV/{title}"),
        has_local_poster: false,
        title: title.to_string(),
        original_title: String::new(),
        year: Some(2025),
        tmdb_id: None,
        nfo_status: String::new(),
        nfo_plot: String::new(),
        nfo_genres: Vec::new(),
        is_movie,
        total_video_files: 1,
        latest_modified_at: 1_700_000_000,
        seasons: BTreeMap::new(),
        movie_versions: Vec::new(),
    }
}

#[test]
fn test_parser_season_folder_and_identity_edge_cases() {
    assert_eq!(extract_season_from_folder_name("  SP  "), Some(0));
    assert_eq!(extract_season_from_folder_name("特别篇"), Some(0));
    assert_eq!(extract_season_from_folder_name("Season 0"), Some(0));
    assert_eq!(extract_season_from_folder_name("第 12 季"), Some(12));
    assert_eq!(extract_season_from_folder_name("s99"), Some(99));
    assert_eq!(extract_season_from_folder_name("Season 100"), None);
    assert_eq!(extract_season_from_folder_name("Extras"), None);
    assert_eq!(extract_season_from_folder_name(""), None);

    let (title, year, tmdb) = extract_folder_identity("番剧名（2024）[tmdbid=456]");
    assert_eq!(title, "番剧名");
    assert_eq!(year, Some(2024));
    assert_eq!(tmdb, Some(456));

    let (title2, year2, tmdb2) = extract_folder_identity("--__ Show 【1999】 (tmdb:0) __--");
    assert_eq!(title2, "Show");
    assert_eq!(year2, Some(1999));
    assert_eq!(tmdb2, None);

    let (title3, year3, tmdb3) = extract_folder_identity("(1899) (2100) {tmdb-789}");
    assert_eq!(title3, "(1899) (2100)");
    assert_eq!(year3, None);
    assert_eq!(tmdb3, Some(789));

    // When stripping all tags leaves an empty string, preserve the trimmed original name
    let (fallback_title, fallback_year, fallback_tmdb) =
        extract_folder_identity("  (2025) {tmdb-42}  ");
    assert_eq!(fallback_title, "(2025) {tmdb-42}");
    assert_eq!(fallback_year, Some(2025));
    assert_eq!(fallback_tmdb, Some(42));
}

#[test]
fn test_parser_episode_fallbacks_movie_version_and_version_key() {
    let cfg = AppConfig::default();

    // Episode 0 is rejected
    assert!(parse_video_episode_and_version(
        "f0",
        "Show/Show S01E00.mkv",
        "Show S01E00.mkv",
        Some(1),
        100,
        100,
        &cfg,
    )
    .is_none());

    // Missing season in filename falls back to folder_season, then default 1
    let ep_folder = parse_video_episode_and_version(
        "f1",
        "Show/Season 2/Show - 03.mkv",
        "Show - 03.mkv",
        Some(2),
        500,
        1000,
        &cfg,
    )
    .expect("episode with folder season");
    assert_eq!(ep_folder.season, 2);
    assert_eq!(ep_folder.episode, 3);
    assert_eq!(ep_folder.release_group, "未标注制作组");

    let ep_default = parse_video_episode_and_version(
        "f2",
        "Show/Show - 04.mkv",
        "Show - 04.mkv",
        None,
        500,
        1000,
        &cfg,
    )
    .expect("episode with default season 1");
    assert_eq!(ep_default.season, 1);

    // Explicit season in filename overrides folder_season
    let ep_explicit = parse_video_episode_and_version(
        "f3",
        "Show/Season 1/Show S03E02.mkv",
        "Show S03E02.mkv",
        Some(1),
        500,
        1000,
        &cfg,
    )
    .expect("explicit season overrides folder");
    assert_eq!(ep_explicit.season, 3);

    // parse_movie_version always uses season 1 episode 1 and falls back to 未标注制作组
    let mv = parse_movie_version(
        "m1",
        "Movie (2025)/Movie.2025.2160p.mkv",
        "Movie.2025.2160p.mkv",
        4096,
        2000,
        &cfg,
    );
    assert_eq!(mv.season, 1);
    assert_eq!(mv.episode, 1);
    assert_eq!(mv.release_group, "未标注制作组");
    assert_eq!(mv.file_size, 4096);

    assert_eq!(build_version_key(" LoliHouse ", " "), "LoliHouse");
    assert_eq!(
        build_version_key(" LoliHouse ", " 1080p "),
        "LoliHouse · 1080p"
    );
}

#[test]
fn test_version_merge_clusters_filtering_overlap_and_tie_breakers() {
    // All supported connectors normalize identically regardless of order or duplicates
    let expected = vec!["a".to_string(), "b".to_string()];
    for sample in [
        "A&B",
        "B@A",
        "A+B",
        "A×B",
        "A＆B",
        "A、B",
        "A/B",
        " a & b & A ",
    ] {
        assert_eq!(normalize_joint_group_tokens(sample), expected);
    }

    let mk_row =
        |key: &str, group: &str, quality: &str, eps: &[u32], fids: &[&str]| VersionProgressRow {
            version_key: key.to_string(),
            release_group: group.to_string(),
            quality: quality.to_string(),
            present_count: eps.len(),
            expected_count: 12,
            file_ids: fids.iter().map(|s| s.to_string()).collect(),
            cells: eps
                .iter()
                .map(|&e| VersionEpisodeCell {
                    episode: e,
                    state: EpisodeCellState::Present,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };

    // Single-token, unknown group, different quality, and single distinct group are ignored
    let non_mergeable = vec![
        mk_row("Solo · 1080p", "Solo", "1080p", &[1], &["f1"]),
        mk_row(
            "未标注制作组 · 1080p",
            "未标注制作组",
            "1080p",
            &[1],
            &["f2"],
        ),
        mk_row("A&B · 1080p", "A&B", "1080p", &[1], &["f3"]),
        mk_row("A@B · 2160p", "A@B", "2160p", &[2], &["f4"]),
        mk_row("C&D · 1080p", "C&D", "1080p", &[1], &["f5"]),
        mk_row("C&D · 1080P", "C&D", "1080P", &[2], &["f6"]),
    ];
    assert!(detect_mergeable_clusters(1, &non_mergeable).is_empty());

    // Equal present_count breaks tie toward lexicographically smaller release_group;
    // overlapping episode marks is_complementary=false and deduplicates file_ids
    let tied_overlap = vec![
        mk_row("B@A · 1080p", "B@A", "1080p", &[1, 2], &["f1", "", "f2"]),
        mk_row("A&B · 1080P", "A&B", "1080P", &[2, 3], &["f2", "f3"]),
    ];
    let clusters = detect_mergeable_clusters(2, &tied_overlap);
    assert_eq!(clusters.len(), 1);
    assert_eq!(clusters[0].cluster_id, "s2:1080p:a+b");
    assert!(!clusters[0].is_complementary);
    assert_eq!(clusters[0].combined_episode_count, 3);
    assert_eq!(clusters[0].suggested_release_group, "A&B");
    assert_eq!(clusters[0].member_file_ids, vec!["f1", "f2", "f3"]);

    // Higher present_count wins over lexicographically smaller group name
    let count_wins = vec![
        mk_row("A&B · 1080p", "A&B", "1080p", &[1], &["f1"]),
        mk_row(
            "Z@A&B · 1080p",
            "B@A",
            "1080p",
            &[2, 3, 4],
            &["f2", "f3", "f4"],
        ),
    ];
    let clusters2 = detect_mergeable_clusters(1, &count_wins);
    assert_eq!(clusters2.len(), 1);
    assert!(clusters2[0].is_complementary);
    assert_eq!(clusters2[0].suggested_release_group, "B@A");
}

#[test]
fn test_version_merge_filename_replacement_edge_cases() {
    // Empty or invalid target group rejected
    assert!(replace_release_group_in_filename("Show [A].mkv", &["A".into()], "").is_none());
    assert!(replace_release_group_in_filename("Show [A].mkv", &["A".into()], "bad/name").is_none());
    assert!(replace_release_group_in_filename("Show [A].mkv", &["A".into()], "..").is_none());

    // Longest source group is matched before shorter prefix
    let longest = replace_release_group_in_filename(
        "Show [Group-Sub] S01E01.mkv",
        &["Group".into(), "Group-Sub".into()],
        "Unified",
    )
    .expect("longest match wins");
    assert_eq!(longest, "Show [Unified] S01E01.mkv");

    // Case-insensitive ASCII fallback when exact case is absent
    let ci = replace_release_group_in_filename(
        "Show [lolihouse] S01E01.mkv",
        &["LoliHouse".into()],
        "LoliHouse&Sub",
    )
    .expect("case-insensitive fallback");
    assert_eq!(ci, "Show [LoliHouse&Sub] S01E01.mkv");

    // Extensionless filename produces no trailing dot
    let no_ext = replace_release_group_in_filename("Show [OldGrp]", &["OldGrp".into()], "NewGrp")
        .expect("extensionless rename");
    assert_eq!(no_ext, "Show [NewGrp]");

    // No-op when source equals target or not found
    assert!(
        replace_release_group_in_filename("Show [Same].mkv", &["Same".into()], "Same").is_none()
    );
    assert!(
        replace_release_group_in_filename("Show [Other].mkv", &["Missing".into()], "New").is_none()
    );
}

#[test]
fn test_version_merge_local_dir_resolution_and_strm_meta_rename() {
    let drive = make_drive("drv1", "MyDrive");
    let mut task = SyncTask {
        cloud_monitor_path: "/Media".to_string(),
        strm_output_dir: "/local/out".to_string(),
        folder_mappings: vec![TaskFolderMapping {
            cloud_path: "/Media/Anime".to_string(),
            strm_sub_dir: "anime_sub".to_string(),
            ..Default::default()
        }],
        ..Default::default()
    };

    // Longest matching prefix wins (folder_mapping over cloud_monitor_path)
    let resolved_sub =
        resolve_local_dir_for_cloud_file(&drive, &task, "/media/anime/ShowA/Season 1/ep01.mkv")
            .expect("longest prefix match");
    assert_eq!(
        resolved_sub,
        PathBuf::from("/local/out")
            .join("anime_sub")
            .join("ShowA")
            .join("Season 1")
    );

    // Exact monitor path match returns local root directly
    let resolved_root =
        resolve_local_dir_for_cloud_file(&drive, &task, "/Media/file.mkv").expect("exact root");
    assert_eq!(resolved_root, PathBuf::from("/local/out"));

    // Fallback to /<drive_name> when monitor path and folder_mappings are empty
    task.cloud_monitor_path.clear();
    task.folder_mappings.clear();
    let fallback =
        resolve_local_dir_for_cloud_file(&drive, &task, "/MyDrive/Show/ep.mkv").expect("fallback");
    assert_eq!(fallback, PathBuf::from("/local/out").join("Show"));

    // Empty strm_output_dir returns None
    task.strm_output_dir.clear();
    assert!(resolve_local_dir_for_cloud_file(&drive, &task, "/MyDrive/Show/ep.mkv").is_none());

    // Local STRM + paired metadata rename (plain and URL-encoded .strm + conflict skip)
    let tmp = TempDir::new().unwrap();
    assert_eq!(
        rename_local_strm_and_paired_meta(&tmp.path().join("missing"), "a.mkv", "b.mkv"),
        (0, 0)
    );

    let dir = tmp.path().join("s1");
    std::fs::create_dir_all(&dir).unwrap();
    let old_vid = "Show [Old@Grp] S01E01.mkv";
    let new_vid = "Show [New&Grp] S01E01.mkv";
    let enc_old: String = url::form_urlencoded::byte_serialize(old_vid.as_bytes()).collect();
    let enc_new: String = url::form_urlencoded::byte_serialize(new_vid.as_bytes()).collect();
    std::fs::write(
        dir.join("Show [Old@Grp] S01E01.strm"),
        format!("http://127.0.0.1/d/{enc_old}"),
    )
    .unwrap();
    std::fs::write(dir.join("Show [Old@Grp] S01E01.nfo"), "<episodedetails/>").unwrap();
    std::fs::write(dir.join("Show [Old@Grp] S01E01.zh.ass"), "sub").unwrap();
    std::fs::write(dir.join("unrelated.nfo"), "keep").unwrap();

    let (strms, metas) = rename_local_strm_and_paired_meta(&dir, old_vid, new_vid);
    assert_eq!(strms, 1);
    assert_eq!(metas, 2);
    let strm_body = std::fs::read_to_string(dir.join("Show [New&Grp] S01E01.strm")).unwrap();
    assert!(strm_body.contains(&enc_new));
    assert!(dir.join("Show [New&Grp] S01E01.nfo").exists());
    assert!(dir.join("Show [New&Grp] S01E01.zh.ass").exists());
    assert!(dir.join("unrelated.nfo").exists());
}

#[test]
fn test_grouping_selection_anime_detection_and_type_bonus_tie_breakers() {
    assert_eq!(
        SelectedGrouping::LocalOnly.mode_label_and_group_id(),
        ("local".into(), "本地解析".into(), String::new())
    );
    assert_eq!(
        SelectedGrouping::TmdbDefault.mode_label_and_group_id(),
        ("tmdb_default".into(), "TMDB 默认季".into(), String::new())
    );
    assert_eq!(
        SelectedGrouping::TmdbEpisodeGroup {
            id: "g1".into(),
            name: "TV".into(),
        }
        .mode_label_and_group_id(),
        (
            "tmdb_episode_group".into(),
            "剧集组: TV".into(),
            "g1".into()
        )
    );
    assert_eq!(
        SelectedGrouping::Bangumi {
            id: 7,
            name: "B".into(),
        }
        .mode_label_and_group_id(),
        ("bangumi".into(), "Bangumi 番剧".into(), String::new())
    );

    let mut entry = make_scanned_entry("Show", false);
    entry.cloud_path = "/TV/Show".to_string();
    let us_anim = TmdbTvSummary {
        genre_ids: vec![16],
        origin_countries: vec!["US".to_string()],
        ..Default::default()
    };
    assert!(!is_likely_anime(&entry, Some(&us_anim)));

    let jp_anim = TmdbTvSummary {
        genre_ids: vec![16],
        origin_countries: vec!["JP".to_string()],
        ..Default::default()
    };
    assert!(is_likely_anime(&entry, Some(&jp_anim)));

    entry.cloud_path = "/新番/Show".to_string();
    assert!(is_likely_anime(&entry, None));

    // tmdb_default_seasons_fit ignores season 0 and checks episode_count > 0 && mx <= count
    let tv = TmdbTvSummary {
        seasons: vec![TmdbSeasonBrief {
            season_number: 1,
            episode_count: 12,
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut local = BTreeMap::new();
    local.insert(0, 50);
    local.insert(1, 12);
    assert!(tmdb_default_seasons_fit(&local, &tv));
    local.insert(1, 13);
    assert!(!tmdb_default_seasons_fit(&local, &tv));

    // When fit_seasons & matched_seasons tie, higher group_type bonus wins (6 > 1 > 3 > 2 > other)
    let mk_eg = |id: &str, group_type: u32, ep_count: u32| TmdbEpisodeGroupDetail {
        id: id.to_string(),
        name: id.to_string(),
        group_type,
        groups: vec![TmdbEpisodeGroupSeason {
            order: 1,
            name: "S1".to_string(),
            episodes: (1..=ep_count)
                .map(|n| TmdbEpisodeInfo {
                    episode_number: n,
                    ..Default::default()
                })
                .collect(),
        }],
    };
    let groups = vec![
        mk_eg("abs", 2, 13),
        mk_eg("dvd", 3, 13),
        mk_eg("air", 1, 13),
        mk_eg("tv", 6, 13),
    ];
    assert_eq!(
        select_best_tmdb_grouping(&local, &tv, &groups),
        SelectedGrouping::TmdbEpisodeGroup {
            id: "tv".to_string(),
            name: "tv".to_string(),
        }
    );

    // No matching season in any episode group falls back to TmdbDefault
    let unmatched = vec![TmdbEpisodeGroupDetail {
        id: "other".to_string(),
        name: "Other".to_string(),
        group_type: 6,
        groups: vec![TmdbEpisodeGroupSeason {
            order: 9,
            name: "S9".to_string(),
            episodes: vec![TmdbEpisodeInfo {
                episode_number: 1,
                ..Default::default()
            }],
        }],
    }];
    assert_eq!(
        select_best_tmdb_grouping(&local, &tv, &unmatched),
        SelectedGrouping::TmdbDefault
    );
}

#[test]
fn test_grouping_season_detail_and_non_default_resolution_edge_cases() {
    let eg = TmdbEpisodeGroupDetail {
        id: "g1".to_string(),
        name: "TV".to_string(),
        group_type: 6,
        groups: vec![TmdbEpisodeGroupSeason {
            order: 2,
            name: "Part 2".to_string(),
            episodes: vec![TmdbEpisodeInfo {
                episode_number: 1,
                name: "P2E1".to_string(),
                air_date: "2026-01-01".to_string(),
            }],
        }],
    };
    let (eps, cnt) = resolve_non_default_season_episodes(
        &SelectedGrouping::TmdbEpisodeGroup {
            id: "g1".into(),
            name: "TV".into(),
        },
        Some(&eg),
        None,
        2,
    );
    assert_eq!(cnt, 1);
    assert_eq!(eps.unwrap()[0].name, "P2E1");
    assert_eq!(
        resolve_non_default_season_episodes(
            &SelectedGrouping::TmdbEpisodeGroup {
                id: "g1".into(),
                name: "TV".into(),
            },
            Some(&eg),
            None,
            99,
        ),
        (None, 0)
    );

    let bgm = BangumiSubjectDetail {
        id: 100,
        name: "Orig".to_string(),
        name_cn: "中文名".to_string(),
        total_episodes: 12,
        episodes: vec![BangumiEpisodeInfo {
            ep: 1,
            sort: 1,
            name: "第一话".to_string(),
            airdate: "2025-10-01".to_string(),
        }],
        ..Default::default()
    };
    let (beps, bcnt) = resolve_non_default_season_episodes(
        &SelectedGrouping::Bangumi {
            id: 100,
            name: "中文名".into(),
        },
        None,
        Some(&bgm),
        1,
    );
    assert_eq!(bcnt, 12);
    assert_eq!(beps.unwrap().len(), 1);
    assert_eq!(
        resolve_non_default_season_episodes(&SelectedGrouping::LocalOnly, None, None, 1),
        (None, 0)
    );

    // Season 0 naming, blank/short air_date handling, and version sorting tie-breaker
    let mut versions = BTreeMap::new();
    for (k, g) in [("B · 1080p", "B"), ("A · 1080p", "A")] {
        let mut eps_map = BTreeMap::new();
        eps_map.insert(
            1,
            ParsedEpisodeFile {
                file_id: format!("id-{g}"),
                season: 0,
                episode: 1,
                release_group: g.to_string(),
                quality: "1080p".to_string(),
                language: String::new(),
                file_name: format!("{g}_S00E01.mkv"),
                file_size: 100,
                modified_time: 100,
            },
        );
        versions.insert(
            k.to_string(),
            ScannedVersionBucket {
                release_group: g.to_string(),
                quality: "1080p".to_string(),
                language: String::new(),
                latest_modified_at: 100,
                episodes: eps_map,
            },
        );
    }
    let bucket = ScannedSeasonBucket {
        season_number: 0,
        folder_id: "sp0".to_string(),
        folder_name: "Specials".to_string(),
        versions,
    };
    let official = vec![
        TmdbEpisodeInfo {
            episode_number: 0,
            name: "Ignored".to_string(),
            air_date: "2020-01-01".to_string(),
        },
        TmdbEpisodeInfo {
            episode_number: 1,
            name: "SP1".to_string(),
            air_date: String::new(),
        },
        TmdbEpisodeInfo {
            episode_number: 2,
            name: "SP2".to_string(),
            air_date: "2026".to_string(),
        },
    ];
    let ongoing = build_season_detail(&bucket, Some(&official), 0, false, "2026-01-20");
    assert_eq!(ongoing.season_name, "特别篇");
    assert_eq!(ongoing.aired_episodes, 0);
    assert!(!ongoing.season_ended);
    assert_eq!(ongoing.versions[0].version_key, "A · 1080p");
    assert_eq!(ongoing.versions[1].version_key, "B · 1080p");

    let ended = build_season_detail(&bucket, Some(&official), 0, true, "2026-01-20");
    assert_eq!(ended.aired_episodes, 1);

    // Fallback count without official episodes
    let fallback_ended = build_season_detail(&bucket, None, 3, true, "2026-01-20");
    assert_eq!(fallback_ended.expected_episodes, 3);
    assert_eq!(fallback_ended.aired_episodes, 3);
    assert!(fallback_ended.season_ended);
    assert_eq!(
        fallback_ended.versions[0].cells[2].state,
        EpisodeCellState::AiredMissing
    );

    let local_only = build_season_detail(&bucket, None, 0, true, "2026-01-20");
    assert_eq!(local_only.expected_episodes, 1);
    assert_eq!(local_only.aired_episodes, 1);
    assert!(local_only.season_ended);
    assert!(local_only.versions[0].complete);
}

#[test]
fn test_grouping_assembly_poster_url_movie_rows_and_card_fallbacks() {
    let mut empty_entry = make_scanned_entry("", false);
    empty_entry.rel_path.clear();
    assert_eq!(build_catalog_poster_url(&empty_entry, None, None), "");

    let mut movie_entry = make_scanned_entry("My Movie", true);
    movie_entry.nfo_plot = "NFO plot".to_string();
    movie_entry.movie_versions = vec![
        ParsedEpisodeFile {
            file_id: "mf1".to_string(),
            season: 1,
            episode: 1,
            release_group: "GrpA".to_string(),
            quality: "2160p".to_string(),
            language: "中字".to_string(),
            file_name: "Movie.Part1.mkv".to_string(),
            file_size: 2000,
            modified_time: 100,
        },
        ParsedEpisodeFile {
            file_id: "mf1".to_string(),
            season: 1,
            episode: 1,
            release_group: "GrpA".to_string(),
            quality: "2160p".to_string(),
            language: "中字".to_string(),
            file_name: "Movie.Part2.mkv".to_string(),
            file_size: 3000,
            modified_time: 250,
        },
    ];
    let url = build_catalog_poster_url(&movie_entry, Some(10), Some(20));
    assert!(url.contains("media_kind=movie"));
    assert!(url.contains("tmdb_id=10"));
    assert!(url.contains("bangumi_id=20"));

    let mrows = build_movie_version_rows(&movie_entry);
    assert_eq!(mrows.len(), 1);
    assert_eq!(mrows[0].file_ids, vec!["mf1"]);
    assert_eq!(mrows[0].latest_modified_at, 250);
    assert_eq!(mrows[0].cells.len(), 2);
    assert_eq!(mrows[0].cells[1].episode, 2);

    let blank_tv = TmdbTvSummary {
        overview: "   ".to_string(),
        ..Default::default()
    };
    let movie_sum = TmdbMovieSummary {
        title: "Movie Official".to_string(),
        original_title: "Movie Orig".to_string(),
        overview: "Movie overview".to_string(),
        ..Default::default()
    };
    assert_eq!(
        resolve_entry_overview(&movie_entry, Some(&blank_tv), Some(&movie_sum)),
        "Movie overview"
    );
    assert_eq!(
        resolve_entry_overview(&movie_entry, Some(&blank_tv), None),
        "NFO plot"
    );

    let card = assemble_catalog_card(&CardAssemblyContext {
        entry: &movie_entry,
        tmdb_id: Some(10),
        bangumi_id: None,
        movie_summary: Some(&movie_sum),
        tv_summary: None,
        bangumi_title_fallback: None,
        selected_grouping: &SelectedGrouping::LocalOnly,
        series_ended: true,
        seasons: &[],
        movie_version_count: mrows.len(),
    });
    assert_eq!(card.title, "Movie Official");
    assert_eq!(card.original_title, "Movie Orig");
    assert_eq!(card.status, "Released");
    assert_eq!(card.media_kind, "movie");
    assert_eq!(card.version_count, 1);
    assert!(card.ready_for_archive);

    // Bangumi title fallback when TMDB summaries are absent, and specials-only show
    let tv_entry = make_scanned_entry("LocalName", false);
    let bgm = BangumiSubjectDetail {
        id: 55,
        name: "JP Title".to_string(),
        name_cn: String::new(),
        ..Default::default()
    };
    let sp_season = SeasonCatalogDetail {
        season_number: 0,
        season_name: "特别篇".to_string(),
        expected_episodes: 2,
        aired_episodes: 2,
        season_ended: true,
        versions: vec![VersionProgressRow {
            present_count: 2,
            complete: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    let tv_card = assemble_catalog_card(&CardAssemblyContext {
        entry: &tv_entry,
        tmdb_id: None,
        bangumi_id: Some(55),
        movie_summary: None,
        tv_summary: None,
        bangumi_title_fallback: Some(&bgm),
        selected_grouping: &SelectedGrouping::Bangumi {
            id: 55,
            name: "JP Title".into(),
        },
        series_ended: true,
        seasons: &[sp_season],
        movie_version_count: 0,
    });
    assert_eq!(tv_card.title, "JP Title");
    assert!(!tv_card.any_season_ended);
    assert_eq!(tv_card.expected_episodes, 2);
    assert!(tv_card.ready_for_archive);
}

fn insert_fresh_cache_entry(
    cache: &mut HashMap<String, MediaMetaCacheRecord>,
    key: &str,
    payload: String,
) {
    cache.insert(
        key.to_string(),
        MediaMetaCacheRecord {
            cache_key: key.to_string(),
            provider: "tmdb".to_string(),
            payload_json: payload,
            fetched_at: 1,
            expires_at: 999_999_999,
        },
    );
}

#[test]
fn test_grouping_cached_meta_movie_and_episode_group_overrides() {
    let movie_entry = make_scanned_entry("FilmX", true);
    let mut cache = HashMap::new();

    // Movie search cache hit + movie detail hit
    insert_fresh_cache_entry(
        &mut cache,
        "tmdb:search:movie:filmx:2025",
        serde_json::to_string(&Some(77i64)).unwrap(),
    );
    insert_fresh_cache_entry(
        &mut cache,
        "tmdb:movie:77",
        serde_json::to_string(&TmdbMovieSummary {
            id: 77,
            title: "FilmX Official".to_string(),
            status: "Released".to_string(),
            ..Default::default()
        })
        .unwrap(),
    );
    let (mcard, mneeds) =
        build_card_from_cached_meta(&movie_entry, None, &cache, true, false, "2026-01-01");
    assert!(!mneeds);
    assert_eq!(mcard.title, "FilmX Official");
    assert_eq!(mcard.tmdb_id, Some(77));

    // Episode group override miss sets needs_remote_enrich=true; populating cache clears it
    let tv_entry = make_scanned_entry("AnimeY", false);
    insert_fresh_cache_entry(
        &mut cache,
        "tmdb:tv:88",
        serde_json::to_string(&TmdbTvSummary {
            id: 88,
            name: "AnimeY".to_string(),
            status: "Returning Series".to_string(),
            ..Default::default()
        })
        .unwrap(),
    );
    let ov_eg = MediaSeriesOverrideRecord {
        series_key: tv_entry.series_key.clone(),
        tmdb_id: Some(88),
        bangumi_id: None,
        grouping_mode: "tmdb_episode_group".to_string(),
        episode_group_id: "eg-1".to_string(),
        episode_group_name: "TV".to_string(),
        updated_at: 1,
    };
    let (_, eg_miss) =
        build_card_from_cached_meta(&tv_entry, Some(&ov_eg), &cache, true, false, "2026-01-01");
    assert!(eg_miss);

    insert_fresh_cache_entry(
        &mut cache,
        "tmdb:eg:eg-1",
        serde_json::to_string(&TmdbEpisodeGroupDetail {
            id: "eg-1".to_string(),
            name: "TV Split".to_string(),
            group_type: 6,
            groups: Vec::new(),
        })
        .unwrap(),
    );
    let (eg_card, eg_hit) =
        build_card_from_cached_meta(&tv_entry, Some(&ov_eg), &cache, true, false, "2026-01-01");
    assert!(!eg_hit);
    assert_eq!(eg_card.grouping_mode, "tmdb_episode_group");
}

#[test]
fn test_grouping_cached_meta_auto_episode_group_and_bangumi_override() {
    let mut cache = HashMap::new();
    insert_fresh_cache_entry(
        &mut cache,
        "tmdb:tv:88",
        serde_json::to_string(&TmdbTvSummary {
            id: 88,
            name: "AnimeZ".to_string(),
            status: "Returning Series".to_string(),
            ..Default::default()
        })
        .unwrap(),
    );

    // Auto mode with episode group list cache
    let mut tv_multi = make_scanned_entry("AnimeZ", false);
    tv_multi.tmdb_id = Some(88);
    let mut eps = BTreeMap::new();
    eps.insert(
        1,
        ParsedEpisodeFile {
            file_id: "f1".into(),
            season: 2,
            episode: 1,
            release_group: "G".into(),
            quality: "1080p".into(),
            language: String::new(),
            file_name: "S02E01.mkv".into(),
            file_size: 100,
            modified_time: 10,
        },
    );
    let mut vb = BTreeMap::new();
    vb.insert(
        "G · 1080p".to_string(),
        ScannedVersionBucket {
            release_group: "G".into(),
            quality: "1080p".into(),
            language: String::new(),
            latest_modified_at: 10,
            episodes: eps,
        },
    );
    tv_multi.seasons.insert(
        2,
        ScannedSeasonBucket {
            season_number: 2,
            folder_id: "s2".into(),
            folder_name: "Season 2".into(),
            versions: vb,
        },
    );
    insert_fresh_cache_entry(
        &mut cache,
        "tmdb:tv:88:eg_list",
        serde_json::to_string(&vec![TmdbEpisodeGroupBrief {
            id: "eg-missing".to_string(),
            name: "Missing".to_string(),
            description: String::new(),
            group_type: 6,
            group_count: 2,
            episode_count: 24,
        }])
        .unwrap(),
    );
    let (_, auto_eg_miss) =
        build_card_from_cached_meta(&tv_multi, None, &cache, true, false, "2026-01-01");
    assert!(auto_eg_miss);

    // Bangumi override path
    let tv_entry = make_scanned_entry("AnimeY", false);
    let ov_bgm = MediaSeriesOverrideRecord {
        series_key: tv_entry.series_key.clone(),
        tmdb_id: None,
        bangumi_id: Some(303),
        grouping_mode: "bangumi".to_string(),
        episode_group_id: String::new(),
        episode_group_name: String::new(),
        updated_at: 1,
    };
    insert_fresh_cache_entry(
        &mut cache,
        "bgm:subject:v2:303",
        serde_json::to_string(&Some(BangumiSubjectDetail {
            id: 303,
            name: "OrigBgm".to_string(),
            name_cn: "中文番".to_string(),
            platform: "TV".to_string(),
            total_episodes: 12,
            ..Default::default()
        }))
        .unwrap(),
    );
    insert_fresh_cache_entry(
        &mut cache,
        "bgm:rel:v2:303",
        serde_json::to_string(&Option::<i64>::None).unwrap(),
    );
    let (bgm_card, bgm_needs) =
        build_card_from_cached_meta(&tv_entry, Some(&ov_bgm), &cache, false, true, "2026-01-01");
    assert!(!bgm_needs);
    assert_eq!(bgm_card.grouping_mode, "bangumi");
    assert_eq!(bgm_card.bangumi_id, Some(303));
}

fn make_multi_season_test_entry(
    title: &str,
    season_eps: &[(u32, u32)],
    tmdb_id: Option<i64>,
) -> ScannedMediaEntry {
    let mut entry = make_scanned_entry(title, false);
    entry.cloud_path = format!("/EMBY/EMBY/Aniup/{}", title);
    entry.tmdb_id = tmdb_id;
    entry.seasons.clear();
    for &(sn, max_ep) in season_eps {
        let mut eps = BTreeMap::new();
        for ep in 1..=max_ep {
            eps.insert(
                ep,
                ParsedEpisodeFile {
                    file_id: format!("f-s{}-e{}", sn, ep),
                    season: sn,
                    episode: ep,
                    release_group: "SubGroup".into(),
                    quality: "1080p".into(),
                    language: String::new(),
                    file_name: format!("S{:02}E{:02}.mkv", sn, ep),
                    file_size: 100,
                    modified_time: 10,
                },
            );
        }
        let mut versions = BTreeMap::new();
        versions.insert(
            "SubGroup · 1080p".to_string(),
            ScannedVersionBucket {
                release_group: "SubGroup".into(),
                quality: "1080p".into(),
                language: String::new(),
                latest_modified_at: 10,
                episodes: eps,
            },
        );
        entry.seasons.insert(
            sn,
            ScannedSeasonBucket {
                season_number: sn,
                folder_id: format!("sf-{}", sn),
                folder_name: format!("Season {}", sn),
                versions,
            },
        );
    }
    entry
}

#[test]
fn test_pure_bangumi_multi_season_completion_and_no_enrich_loop() {
    use crate::integrations::media_meta::BangumiEpisodeInfo;

    let entry_apoth =
        make_multi_season_test_entry("药屋少女的呢喃", &[(1, 24), (2, 24), (3, 12)], None);
    let mut bgm_cache = HashMap::new();
    let search_key = crate::integrations::media_meta::build_bangumi_search_cache_key(
        &entry_apoth.title,
        &entry_apoth.original_title,
        entry_apoth.year,
    );
    insert_fresh_cache_entry(
        &mut bgm_cache,
        &search_key,
        serde_json::to_string(&Some(420628i64)).unwrap(),
    );
    let mk_bgm_subj = |id: i64, name_cn: &str, count: u32, air: &str| BangumiSubjectDetail {
        id,
        name: name_cn.to_string(),
        name_cn: name_cn.to_string(),
        platform: "TV".to_string(),
        total_episodes: count,
        episodes: (1..=count)
            .map(|ep| BangumiEpisodeInfo {
                sort: ep,
                ep,
                name: format!("E{}", ep),
                airdate: air.to_string(),
            })
            .collect(),
        ..Default::default()
    };
    insert_fresh_cache_entry(
        &mut bgm_cache,
        "bgm:subject:v2:420628",
        serde_json::to_string(&Some(mk_bgm_subj(
            420628,
            "药屋少女的呢喃",
            24,
            "2024-03-23",
        )))
        .unwrap(),
    );
    insert_fresh_cache_entry(
        &mut bgm_cache,
        "bgm:rel:v2:420628",
        serde_json::to_string(&Some(486347i64)).unwrap(),
    );
    insert_fresh_cache_entry(
        &mut bgm_cache,
        "bgm:subject:v2:486347",
        serde_json::to_string(&Some(mk_bgm_subj(
            486347,
            "药屋少女的呢喃 第二季",
            24,
            "2025-07-04",
        )))
        .unwrap(),
    );
    insert_fresh_cache_entry(
        &mut bgm_cache,
        "bgm:rel:v2:486347",
        serde_json::to_string(&Some(568244i64)).unwrap(),
    );
    insert_fresh_cache_entry(
        &mut bgm_cache,
        "bgm:subject:v2:568244",
        serde_json::to_string(&Some(mk_bgm_subj(
            568244,
            "药屋少女的呢喃 第三季",
            12,
            "2026-12-18",
        )))
        .unwrap(),
    );
    insert_fresh_cache_entry(
        &mut bgm_cache,
        "bgm:rel:v2:568244",
        serde_json::to_string(&Some(599893i64)).unwrap(),
    );
    insert_fresh_cache_entry(
        &mut bgm_cache,
        "bgm:subject:v2:599893",
        serde_json::to_string(&Some(mk_bgm_subj(
            599893,
            "药屋少女的呢喃 第三季 第2部分",
            12,
            "2027-04-02",
        )))
        .unwrap(),
    );
    insert_fresh_cache_entry(
        &mut bgm_cache,
        "bgm:rel:v2:599893",
        serde_json::to_string(&Option::<i64>::None).unwrap(),
    );

    let (bgm_card, bgm_needs) =
        build_card_from_cached_meta(&entry_apoth, None, &bgm_cache, false, true, "2026-12-27");
    assert!(
        !bgm_needs,
        "fully cached Bangumi chain must not loop enrich"
    );
    assert_eq!(bgm_card.grouping_mode, "bangumi");
    assert!(bgm_card.any_season_ended);
    let s1 = bgm_card
        .seasons_brief
        .iter()
        .find(|s| s.season_number == 1)
        .unwrap();
    let s2 = bgm_card
        .seasons_brief
        .iter()
        .find(|s| s.season_number == 2)
        .unwrap();
    let s3 = bgm_card
        .seasons_brief
        .iter()
        .find(|s| s.season_number == 3)
        .unwrap();
    assert!(s1.season_ended && s1.expected_episodes == 24);
    assert!(s2.season_ended && s2.expected_episodes == 24);
    assert!(!s3.season_ended && s3.expected_episodes == 24 && s3.aired_episodes == 12);
}

#[test]
fn test_pure_tmdb_multi_season_default_eg_and_fail_sentinel() {
    use crate::integrations::media_meta::{TmdbEpisodeInfo, TmdbSeasonBrief};

    // 1. TmdbDefault queues missing season details and marks S1 ended while S2 airing
    let entry_tanmoshi =
        make_multi_season_test_entry("侦探已死", &[(1, 12), (2, 12)], Some(117061));
    let mut tmdb_cache = HashMap::new();
    insert_fresh_cache_entry(
        &mut tmdb_cache,
        "tmdb:tv:117061",
        serde_json::to_string(&TmdbTvSummary {
            id: 117061,
            name: "侦探已死".into(),
            status: "Returning Series".into(),
            seasons: vec![
                TmdbSeasonBrief {
                    season_number: 1,
                    episode_count: 12,
                    ..Default::default()
                },
                TmdbSeasonBrief {
                    season_number: 2,
                    episode_count: 13,
                    ..Default::default()
                },
            ],
            ..Default::default()
        })
        .unwrap(),
    );
    let (_, missing_season_details) = build_card_from_cached_meta(
        &entry_tanmoshi,
        None,
        &tmdb_cache,
        true,
        false,
        "2026-12-27",
    );
    assert!(
        missing_season_details,
        "missing tmdb:tv:117061:s:1 must queue background enrich"
    );

    insert_fresh_cache_entry(
        &mut tmdb_cache,
        "tmdb:tv:117061:s:1",
        serde_json::to_string(
            &(1..=12)
                .map(|ep| TmdbEpisodeInfo {
                    episode_number: ep,
                    name: format!("E{}", ep),
                    air_date: "2021-09-19".into(),
                })
                .collect::<Vec<_>>(),
        )
        .unwrap(),
    );
    insert_fresh_cache_entry(
        &mut tmdb_cache,
        "tmdb:tv:117061:s:2",
        serde_json::to_string(
            &(1..=13)
                .map(|ep| TmdbEpisodeInfo {
                    episode_number: ep,
                    name: format!("E{}", ep),
                    air_date: if ep == 13 {
                        "2026-12-30".into()
                    } else {
                        "2026-12-23".into()
                    },
                })
                .collect::<Vec<_>>(),
        )
        .unwrap(),
    );
    let (tmdb_card, tmdb_needs) = build_card_from_cached_meta(
        &entry_tanmoshi,
        None,
        &tmdb_cache,
        true,
        false,
        "2026-12-27",
    );
    assert!(!tmdb_needs);
    assert_eq!(tmdb_card.grouping_mode, "tmdb_default");
    assert!(tmdb_card.any_season_ended);
    assert!(
        tmdb_card
            .seasons_brief
            .iter()
            .find(|s| s.season_number == 1)
            .unwrap()
            .season_ended
    );
    assert!(
        !tmdb_card
            .seasons_brief
            .iter()
            .find(|s| s.season_number == 2)
            .unwrap()
            .season_ended
    );
}

#[test]
fn test_pure_tmdb_bundled_default_eg_selection_and_fail_sentinel() {
    use crate::integrations::media_meta::{
        TmdbEpisodeGroupSeason, TmdbEpisodeInfo, TmdbSeasonBrief,
    };

    // 1. Bundled TMDB default S1=36 vs local S1=12 auto-selects Seasons episode group
    let entry_ranma_s1 = make_multi_season_test_entry("乱马½", &[(1, 12)], Some(259140));
    let mut ranma_cache = HashMap::new();
    insert_fresh_cache_entry(
        &mut ranma_cache,
        "tmdb:tv:259140",
        serde_json::to_string(&TmdbTvSummary {
            id: 259140,
            name: "乱马½".into(),
            status: "Returning Series".into(),
            seasons: vec![TmdbSeasonBrief {
                season_number: 1,
                episode_count: 36,
                ..Default::default()
            }],
            ..Default::default()
        })
        .unwrap(),
    );
    insert_fresh_cache_entry(
        &mut ranma_cache,
        "tmdb:tv:259140:eg_list",
        serde_json::to_string(&vec![TmdbEpisodeGroupBrief {
            id: "eg-seasons".into(),
            name: "Seasons".into(),
            group_type: 6,
            group_count: 3,
            episode_count: 36,
            description: String::new(),
        }])
        .unwrap(),
    );
    insert_fresh_cache_entry(
        &mut ranma_cache,
        "tmdb:eg:eg-seasons",
        serde_json::to_string(&TmdbEpisodeGroupDetail {
            id: "eg-seasons".into(),
            name: "Seasons".into(),
            group_type: 6,
            groups: vec![TmdbEpisodeGroupSeason {
                order: 1,
                name: "Season 1".into(),
                episodes: (1..=12)
                    .map(|ep| TmdbEpisodeInfo {
                        episode_number: ep,
                        name: format!("E{}", ep),
                        air_date: "2024-12-22".into(),
                    })
                    .collect(),
            }],
        })
        .unwrap(),
    );
    let (ranma_card, ranma_needs) = build_card_from_cached_meta(
        &entry_ranma_s1,
        None,
        &ranma_cache,
        true,
        false,
        "2026-12-27",
    );
    assert!(!ranma_needs);
    assert_eq!(ranma_card.grouping_mode, "tmdb_episode_group");
    assert_eq!(ranma_card.expected_episodes, 12);
    assert!(ranma_card.any_season_ended);

    // 3. TMDB failure sentinel suppresses repeated background enrichment
    let entry_fail = make_multi_season_test_entry("FailShow", &[(1, 12)], Some(999999));
    let mut fail_cache = HashMap::new();
    insert_fresh_cache_entry(&mut fail_cache, "tmdb:fail:tmdb:tv:999999", "true".into());
    let (_, fail_needs) =
        build_card_from_cached_meta(&entry_fail, None, &fail_cache, true, false, "2026-12-27");
    assert!(!fail_needs);
}

#[test]
fn test_rules_evaluate_boundary_conditions() {
    // Specials-only show produces no candidates
    let specials_only = MediaCatalogEntryDetail {
        card: MediaCatalogCard {
            folder_id: "sp-show".into(),
            title: "SpecialsOnly".into(),
            series_ended: true,
            ..Default::default()
        },
        seasons: vec![SeasonCatalogDetail {
            season_number: 0,
            folder_id: "sp0".into(),
            season_ended: true,
            versions: vec![VersionProgressRow {
                complete: true,
                file_ids: vec!["f1".into()],
                ..Default::default()
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    let base_rule = MediaMigrationRule {
        granularity: MediaMigrationGranularity::Series,
        completion_scope: MediaMigrationCompletionScope::SeriesEnded,
        version_policy: MediaMigrationVersionPolicy::AllVersions,
        ..Default::default()
    };
    assert!(evaluate_entry_against_rule(&specials_only, &base_rule, 1_000_000).is_empty());

    // Series granularity with SeriesEnded vs SeasonEnded and quiet-days exact boundary
    let now_ts = 1_000_000i64;
    let quiet_days = 3u32;
    let quiet_secs = i64::from(quiet_days) * 86_400;
    let mut detail = MediaCatalogEntryDetail {
        card: MediaCatalogCard {
            folder_id: "show-b".into(),
            title: "BoundaryShow".into(),
            series_ended: false,
            present_episodes: 12,
            ..Default::default()
        },
        seasons: vec![SeasonCatalogDetail {
            season_number: 1,
            season_name: "Season 1".into(),
            folder_id: String::new(),
            folder_name: String::new(),
            expected_episodes: 12,
            aired_episodes: 12,
            season_ended: true,
            versions: vec![VersionProgressRow {
                version_key: "SubGroup · 1080p".into(),
                release_group: "SubGroup".into(),
                present_count: 12,
                expected_count: 12,
                complete: true,
                latest_modified_at: now_ts - quiet_secs,
                file_ids: vec!["vf1".into()],
                ..Default::default()
            }],
            ..Default::default()
        }],
        ..Default::default()
    };

    // SeriesEnded requires card.series_ended == true
    assert!(evaluate_entry_against_rule(&detail, &base_rule, now_ts).is_empty());

    // SeasonEnded matches Series granularity when all non-special seasons ended
    let mut rule = base_rule.clone();
    rule.completion_scope = MediaMigrationCompletionScope::SeasonEnded;
    rule.version_policy = MediaMigrationVersionPolicy::AnyVersionQuietDays;
    rule.quiet_days = quiet_days;
    assert_eq!(evaluate_entry_against_rule(&detail, &rule, now_ts).len(), 1);
    assert!(evaluate_entry_against_rule(&detail, &rule, now_ts - 1).is_empty());

    // latest_modified_at == 0 is treated as quiet immediately
    detail.seasons[0].versions[0].latest_modified_at = 0;
    assert_eq!(evaluate_entry_against_rule(&detail, &rule, 10).len(), 1);

    // Season granularity skips seasons with empty folder_id
    rule.granularity = MediaMigrationGranularity::Season;
    assert!(evaluate_entry_against_rule(&detail, &rule, now_ts).is_empty());
    detail.seasons[0].folder_id = "sf1".into();
    assert_eq!(evaluate_entry_against_rule(&detail, &rule, now_ts).len(), 1);

    // PreferredGroups with empty list matches any complete version; whitespace-only group does not
    rule.version_policy = MediaMigrationVersionPolicy::PreferredGroups;
    rule.preferred_groups = Vec::new();
    assert_eq!(evaluate_entry_against_rule(&detail, &rule, now_ts).len(), 1);
    rule.preferred_groups = vec!["   ".into()];
    assert!(evaluate_entry_against_rule(&detail, &rule, now_ts).is_empty());
    rule.preferred_groups = vec!["1080p".into()];
    assert_eq!(evaluate_entry_against_rule(&detail, &rule, now_ts).len(), 1);

    // Version granularity skips versions with empty file_ids
    rule.granularity = MediaMigrationGranularity::Version;
    detail.seasons[0].versions[0].file_ids.clear();
    assert!(evaluate_entry_against_rule(&detail, &rule, now_ts).is_empty());
}

#[test]
fn test_scanner_classify_subtree_and_entry_builder_edge_cases() {
    let mut task = SyncTask {
        strm_exts: " .MKV ; mp4 ; ; .TS ".to_string(),
        ..Default::default()
    };
    let exts = task_video_exts(&task);
    assert!(is_video_name("ep01.MKV", &exts));
    assert!(is_video_name("ep01.ts", &exts));
    assert!(!is_video_name("ep01.srt", &exts));
    assert!(!is_video_name("README", &exts));

    assert!(has_explicit_tv_episode_tag("Show.S01E02.mkv"));
    assert!(has_explicit_tv_episode_tag("Show.s2e9.mkv"));
    assert!(has_explicit_tv_episode_tag("番剧 第03话.mkv"));
    assert!(has_explicit_tv_episode_tag("番剧 第12話.mkv"));
    assert!(!has_explicit_tv_episode_tag("Movie 1080p.mkv"));

    assert!(is_movie_library_path(r"\Media\Movies\Film (2025)"));
    assert!(is_movie_library_path("/Media/anime-movie/Film"));
    assert!(is_movie_library_path("/媒体库/电影/片名"));
    assert!(!is_movie_library_path("/Media/TV/Show"));

    // resolve_task_root_cloud_and_local fallback chain
    let drive = make_drive("d1", "TeamDrive");
    assert!(resolve_task_root_cloud_and_local(&drive, &task).is_none());
    task.folder_mappings.push(TaskFolderMapping {
        cloud_path: "/Anime".into(),
        strm_sub_dir: "/abs/anime".into(),
        ..Default::default()
    });
    assert_eq!(
        resolve_task_root_cloud_and_local(&drive, &task),
        Some(("/Anime".to_string(), PathBuf::from("/abs/anime")))
    );
    task.folder_mappings.clear();
    task.strm_output_dir = "/local/out".into();
    assert_eq!(
        resolve_task_root_cloud_and_local(&drive, &task),
        Some(("/TeamDrive".to_string(), PathBuf::from("/local/out")))
    );

    // Subtree grouping filters trashed entries, survives self-parent cycles, and ignores orphans
    let mut trashed_show = make_cloud_node("tr", "root", "TrashedShow", true);
    trashed_show.trashed = true;
    let cycle_dir = make_cloud_node("cyc", "cyc", "Cycle", true);
    let orphan_file = make_cloud_node("orph", "cyc", "orphan.mkv", false);
    let show = make_cloud_node("sh1", "root", "Show1", true);
    let deep_dir = make_cloud_node("d1", "sh1", "Season 1", true);
    let deeper_dir = make_cloud_node("d2", "d1", "Sub", true);
    let deep_file = make_cloud_node("df1", "d2", "Show1 S01E01.mkv", false);
    let grouped = group_bulk_subtree_into_raw_entries(
        "root",
        vec![
            (trashed_show, "TrashedShow".into()),
            (cycle_dir, "Cycle".into()),
            (orphan_file, "Cycle/orphan.mkv".into()),
            (show, "Show1".into()),
            (deep_dir, "Show1/Season 1".into()),
            (deeper_dir, "Show1/Season 1/Sub".into()),
            (deep_file, "Show1/Season 1/Sub/Show1 S01E01.mkv".into()),
        ],
    );
    assert_eq!(grouped.len(), 1);
    assert_eq!(grouped[0].2[0].1, "Season 1/Sub/Show1 S01E01.mkv");

    // scan_local_dir_fast prefers tvshow.nfo over movie.nfo and detects poster images
    let tmp = TempDir::new().unwrap();
    assert_eq!(
        scan_local_dir_fast(&tmp.path().join("nope")),
        (false, None, false, false)
    );
    let show_dir = tmp.path().join("MyShow (2025)");
    std::fs::create_dir_all(&show_dir).unwrap();
    std::fs::write(
        show_dir.join("tvshow.nfo"),
        "<tvshow><title>TV Title</title><year>2025</year></tvshow>",
    )
    .unwrap();
    std::fs::write(
        show_dir.join("movie.nfo"),
        "<movie><title>Movie Title</title></movie>",
    )
    .unwrap();
    std::fs::write(show_dir.join("folder.webp"), b"img").unwrap();
    let (has_poster, nfo, has_movie_nfo, has_tvshow_nfo) = scan_local_dir_fast(&show_dir);
    assert!(has_poster);
    assert!(has_movie_nfo);
    assert!(has_tvshow_nfo);
    assert_eq!(nfo.unwrap().title, "TV Title");

    // build_scanned_media_entry skips empty dirs and keeps larger file_size on duplicate episodes
    let ctx = EntryScanContext {
        task_id: "t1".into(),
        drive_id: "drv1".into(),
        root_cloud_path: "/TV".into(),
        local_strm_root: tmp.path().to_path_buf(),
        video_exts: exts,
        cfg: AppConfig::default(),
    };
    let empty_node = make_cloud_node("e0", "root", "EmptyDir", true);
    assert!(build_scanned_media_entry(&ctx, (empty_node, Vec::new(), Vec::new())).is_none());

    let mut small_ep = make_cloud_node("v1", "sh1", "[LoliHouse] Show S01E01 1080p.mkv", false);
    small_ep.size = 100;
    small_ep.modified_time = 500;
    let mut big_ep = make_cloud_node("v2", "sh1", "[LoliHouse] Show S01E01 1080p.mkv", false);
    big_ep.size = 900;
    big_ep.modified_time = 1_800_000_000;
    let entry_node = make_cloud_node("sh1", "root", "MyShow (2025)", true);
    let scanned = build_scanned_media_entry(
        &ctx,
        (
            entry_node,
            Vec::new(),
            vec![
                (small_ep, "[LoliHouse] Show S01E01 1080p.mkv".into()),
                (big_ep, "[LoliHouse] Show S01E01 1080p.mkv".into()),
            ],
        ),
    )
    .expect("built TV entry");
    assert!(!scanned.is_movie);
    assert_eq!(scanned.title, "TV Title");
    assert_eq!(scanned.latest_modified_at, 1_800_000_000);
    let ep1 = scanned.seasons[&1]
        .versions
        .values()
        .next()
        .unwrap()
        .episodes
        .get(&1)
        .unwrap();
    assert_eq!(ep1.file_id, "v2");
    assert_eq!(ep1.file_size, 900);
}

#[test]
fn test_poster_ranking_zero_byte_rejection_and_multi_root_fallback() {
    let tmp = TempDir::new().unwrap();
    assert!(find_local_poster_in_dir(&tmp.path().join("missing")).is_none());

    let dir = tmp.path().join("rank_show");
    std::fs::create_dir_all(dir.join(".hidden")).unwrap();
    std::fs::write(dir.join(".hidden").join("poster.jpg"), b"hidden").unwrap();
    std::fs::write(dir.join("notes.txt"), b"txt").unwrap();
    std::fs::write(dir.join("banner.jpg"), b"banner").unwrap();
    assert_eq!(
        find_local_poster_in_dir(&dir).unwrap().file_name().unwrap(),
        "banner.jpg"
    );

    std::fs::write(dir.join("fanart.png"), b"fanart").unwrap();
    assert_eq!(
        find_local_poster_in_dir(&dir).unwrap().file_name().unwrap(),
        "fanart.png"
    );

    // Subdir poster (rank <= 4) beats root fanart (rank 6)
    std::fs::create_dir_all(dir.join("Season 1")).unwrap();
    std::fs::write(dir.join("Season 1").join("cover.webp"), b"sub-cover").unwrap();
    assert_eq!(
        find_local_poster_in_dir(&dir).unwrap().file_name().unwrap(),
        "cover.webp"
    );

    // Same-rank tie-breaker picks lexicographically smaller name (cover.jpg < folder.jpg)
    std::fs::write(dir.join("folder.jpg"), b"folder").unwrap();
    std::fs::write(dir.join("cover.jpg"), b"cover").unwrap();
    assert_eq!(
        find_local_poster_in_dir(&dir).unwrap().file_name().unwrap(),
        "cover.jpg"
    );

    // Zero-byte poster is rejected; multi-root falls back to second root
    let root1 = tmp.path().join("r1");
    let root2 = tmp.path().join("r2");
    std::fs::create_dir_all(root1.join("ZeroShow")).unwrap();
    std::fs::write(root1.join("ZeroShow").join("poster.jpg"), b"").unwrap();
    std::fs::create_dir_all(root2.join("ZeroShow")).unwrap();
    std::fs::write(root2.join("ZeroShow").join("poster.webp"), b"valid-webp").unwrap();
    let (bytes, mime) =
        read_confined_poster_under_roots(&[root1, root2], "ZeroShow").expect("fallback to root2");
    assert_eq!(bytes, b"valid-webp");
    assert_eq!(mime, "image/webp");
}

#[test]
fn test_migrate_metadata_keep_newer_actors_season_art_and_transfer_aggregation() {
    let tmp = TempDir::new().unwrap();
    assert_eq!(
        copy_show_root_metadata_non_destructive(
            &tmp.path().join("nonexistent"),
            &tmp.path().join("dst"),
            LocalMoveConflictPolicy::Overwrite,
        ),
        0
    );

    let src = tmp.path().join("src");
    let dst = tmp.path().join("dst");
    std::fs::create_dir_all(src.join(".actors")).unwrap();
    std::fs::create_dir_all(&dst).unwrap();
    std::fs::write(src.join("tvshow.nfo"), "v1").unwrap();
    std::fs::write(src.join("season01-poster.jpg"), "s1art").unwrap();
    std::fs::write(src.join(".actors").join("actor1.jpg"), "face").unwrap();

    // Pre-populate dst tvshow.nfo with a newer mtime so KeepNewer skips it
    std::fs::write(dst.join("tvshow.nfo"), "dst-newer").unwrap();
    let older = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    let newer = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    std::fs::File::options()
        .write(true)
        .open(src.join("tvshow.nfo"))
        .unwrap()
        .set_modified(older)
        .unwrap();
    std::fs::File::options()
        .write(true)
        .open(dst.join("tvshow.nfo"))
        .unwrap()
        .set_modified(newer)
        .unwrap();

    let copied =
        copy_show_root_metadata_non_destructive(&src, &dst, LocalMoveConflictPolicy::KeepNewer);
    assert_eq!(copied, 2);
    assert_eq!(
        std::fs::read_to_string(dst.join("tvshow.nfo")).unwrap(),
        "dst-newer"
    );
    assert!(dst.join("season01-poster.jpg").exists());
    assert!(dst.join(".actors").join("actor1.jpg").exists());

    // Make src newer and verify KeepNewer now overwrites dst
    let newest = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    std::fs::File::options()
        .write(true)
        .open(src.join("tvshow.nfo"))
        .unwrap()
        .set_modified(newest)
        .unwrap();
    let copied2 =
        copy_show_root_metadata_non_destructive(&src, &dst, LocalMoveConflictPolicy::KeepNewer);
    assert_eq!(copied2, 1);
    assert_eq!(
        std::fs::read_to_string(dst.join("tvshow.nfo")).unwrap(),
        "v1"
    );

    // apply_transfer_result aggregates counts, errors, and warnings
    let mut resp = MediaCatalogMigrateResp::default();
    let ok_count = apply_transfer_result(
        &mut resp,
        FmOpResult {
            succeeded: 2,
            failed: 1,
            errors: vec!["op-err".into()],
            messages: Vec::new(),
        },
        Some(FmMoveMigrationSummary {
            moved_meta_files: 4,
            regenerated_strms: 3,
            skipped_conflicts: 1,
            warnings: vec!["mig-warn".into()],
            ..Default::default()
        }),
    );
    assert_eq!(ok_count, 2);
    assert_eq!(resp.migrated_items, 2);
    assert_eq!(resp.moved_meta_files, 4);
    assert_eq!(resp.regenerated_strms, 3);
    assert_eq!(resp.skipped_conflicts, 1);
    assert_eq!(resp.errors, vec!["op-err", "mig-warn"]);
}

fn encode_test_rgb_png(width: u32, height: u32, dark_stripe_step: u32) -> Vec<u8> {
    use image::codecs::png::PngEncoder;
    use image::{ExtendedColorType, ImageEncoder, Rgb, RgbImage};

    let mut img = RgbImage::from_pixel(width, height, Rgb([240, 244, 248]));
    if dark_stripe_step > 0 {
        for y in (0..height).step_by(dark_stripe_step as usize) {
            for x in 0..width {
                img.put_pixel(x, y, Rgb([20, 24, 30]));
            }
        }
    }
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(img.as_raw(), width, height, ExtendedColorType::Rgb8)
        .unwrap();
    out
}

fn encode_test_rgba_png(width: u32, height: u32) -> Vec<u8> {
    use image::codecs::png::PngEncoder;
    use image::{ExtendedColorType, ImageEncoder, Rgba, RgbaImage};

    let img = RgbaImage::from_pixel(width, height, Rgba([40, 140, 220, 128]));
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(img.as_raw(), width, height, ExtendedColorType::Rgba8)
        .unwrap();
    out
}

#[test]
fn test_poster_target_width_normalization_and_catmull_rom_downscale() {
    assert_eq!(
        normalize_poster_target_width(None),
        Some(DEFAULT_POSTER_THUMB_WIDTH)
    );
    assert_eq!(normalize_poster_target_width(Some(0)), None);
    assert_eq!(
        normalize_poster_target_width(Some(40)),
        Some(MIN_POSTER_THUMB_WIDTH)
    );
    assert_eq!(normalize_poster_target_width(Some(360)), Some(360));
    assert_eq!(
        normalize_poster_target_width(Some(9999)),
        Some(MAX_POSTER_THUMB_WIDTH)
    );

    // Oversized opaque poster downscales cleanly to 400x600 JPEG
    let raw_large = encode_test_rgb_png(1200, 1800, 15);
    let (thumb_bytes, thumb_mime) =
        resize_poster_bytes(&raw_large, 400).expect("1200x1800 poster should downscale");
    assert_eq!(thumb_mime, "image/jpeg");
    let decoded = image::load_from_memory(&thumb_bytes).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (400, 600));

    // Transparent PNG keeps PNG format and alpha channel after resizing
    let raw_alpha = encode_test_rgba_png(800, 1200);
    let (alpha_bytes, alpha_mime) =
        resize_poster_bytes(&raw_alpha, 300).expect("800x1200 RGBA poster should downscale");
    assert_eq!(alpha_mime, "image/png");
    let decoded_alpha = image::load_from_memory(&alpha_bytes).unwrap();
    assert_eq!((decoded_alpha.width(), decoded_alpha.height()), (300, 450));
    assert!(decoded_alpha.color().has_alpha());

    // Small poster is never upscaled
    let raw_small = encode_test_rgb_png(300, 450, 0);
    assert!(resize_poster_bytes(&raw_small, 400).is_none());

    // Invalid/non-image payloads gracefully return None so callers serve original bytes
    assert!(resize_poster_bytes(b"not-an-image", 400).is_none());
    assert!(resize_poster_bytes(b"", 400).is_none());
}

static POSTER_CACHE_TEST_LOCK: std::sync::LazyLock<tokio::sync::Mutex<()>> =
    std::sync::LazyLock::new(|| tokio::sync::Mutex::new(()));

#[tokio::test]
async fn test_poster_thumb_cache_hit_and_mtime_key_invalidation() {
    let _cache_guard = POSTER_CACHE_TEST_LOCK.lock().await;
    clear_poster_thumb_cache();
    let raw = encode_test_rgb_png(1000, 1500, 20);
    let key = "test:poster:cache:400".to_string();

    let (first_bytes, first_mime) =
        thumbnail_poster_with_cache(raw.clone(), "image/png", key.clone(), 400).await;
    assert_eq!(first_mime, "image/jpeg");
    let decoded = image::load_from_memory(&first_bytes).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (400, 600));

    // Second call with the same cache key returns the cached thumbnail without re-decoding
    let (cached_bytes, cached_mime) =
        thumbnail_poster_with_cache(b"corrupt-if-not-cached".to_vec(), "image/png", key, 400).await;
    assert_eq!(cached_mime, "image/jpeg");
    assert_eq!(cached_bytes, first_bytes);

    // Local cache key changes when mtime or file length changes
    let tmp = TempDir::new().unwrap();
    let poster_file = tmp.path().join("poster.png");
    std::fs::write(&poster_file, &raw).unwrap();
    let meta1 = std::fs::metadata(&poster_file).unwrap();
    let key1 = build_local_thumb_cache_key(&poster_file, &meta1, 400);

    std::fs::write(&poster_file, encode_test_rgb_png(900, 1350, 10)).unwrap();
    let bumped = SystemTime::UNIX_EPOCH + Duration::from_secs(1_850_000_000);
    std::fs::File::options()
        .write(true)
        .open(&poster_file)
        .unwrap()
        .set_modified(bumped)
        .unwrap();
    let meta2 = std::fs::metadata(&poster_file).unwrap();
    let key2 = build_local_thumb_cache_key(&poster_file, &meta2, 400);
    assert_ne!(key1, key2);
}

fn make_synthetic_png_header(width: u32, height: u32) -> Vec<u8> {
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::with_capacity(17);
    ihdr.extend_from_slice(b"IHDR");
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    out.extend_from_slice(&13u32.to_be_bytes());
    out.extend_from_slice(&ihdr);
    out.extend_from_slice(&crc32fast::hash(&ihdr).to_be_bytes());
    out
}

#[test]
fn test_poster_resize_dos_limits_zero_dimensions_and_corrupt_payloads() {
    // Zero-dimension headers are rejected before decoding
    assert!(resize_poster_bytes(&make_synthetic_png_header(0, 0), 400).is_none());
    assert!(resize_poster_bytes(&make_synthetic_png_header(0, 600), 400).is_none());
    assert!(resize_poster_bytes(&make_synthetic_png_header(600, 0), 400).is_none());

    // Oversized single dimension (> 8192) and oversized pixel count (> 16M) are rejected at header time
    assert!(resize_poster_bytes(&make_synthetic_png_header(8193, 200), 400).is_none());
    assert!(resize_poster_bytes(&make_synthetic_png_header(500, 8193), 400).is_none());
    assert!(resize_poster_bytes(&make_synthetic_png_header(5000, 5000), 400).is_none());

    // Exact width match and zero target_width skip resizing
    let exact = encode_test_rgb_png(400, 600, 0);
    assert!(resize_poster_bytes(&exact, 400).is_none());
    assert!(resize_poster_bytes(&exact, 0).is_none());

    // Truncated PNG, malformed JPEG header, and unsupported GIF header return None
    let valid_large = encode_test_rgb_png(800, 1200, 10);
    assert!(resize_poster_bytes(&valid_large[..40], 400).is_none());
    assert!(resize_poster_bytes(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x02, 0x00], 400).is_none());
    assert!(resize_poster_bytes(b"GIF89a\x20\x03\x20\x03\x80\x00\x00", 400).is_none());
}

#[test]
fn test_poster_resize_non_standard_formats_and_extreme_aspect_ratio() {
    use image::codecs::jpeg::JpegEncoder;
    use image::codecs::png::PngEncoder;
    use image::codecs::webp::WebPEncoder;
    use image::{
        ExtendedColorType, GrayAlphaImage, GrayImage, ImageBuffer, ImageEncoder, Luma, LumaA, Rgb,
        RgbImage, Rgba, RgbaImage,
    };

    // JPEG input downscales to JPEG
    let rgb = RgbImage::from_pixel(800, 1200, Rgb([120, 160, 200]));
    let mut jpeg_raw = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg_raw, 85)
        .write_image(rgb.as_raw(), 800, 1200, ExtendedColorType::Rgb8)
        .unwrap();
    let (jpeg_thumb, jpeg_mime) = resize_poster_bytes(&jpeg_raw, 400).expect("jpeg resize");
    assert_eq!(jpeg_mime, "image/jpeg");
    let dec = image::load_from_memory(&jpeg_thumb).unwrap();
    assert_eq!((dec.width(), dec.height()), (400, 600));

    // Opaque WebP downscales to JPEG while RGBA WebP preserves alpha as PNG
    let mut webp_rgb = Vec::new();
    WebPEncoder::new_lossless(&mut webp_rgb)
        .write_image(rgb.as_raw(), 800, 1200, ExtendedColorType::Rgb8)
        .unwrap();
    let (webp_thumb, webp_mime) = resize_poster_bytes(&webp_rgb, 400).expect("webp rgb resize");
    assert_eq!(webp_mime, "image/jpeg");
    let dec_webp = image::load_from_memory(&webp_thumb).unwrap();
    assert_eq!((dec_webp.width(), dec_webp.height()), (400, 600));

    let rgba = RgbaImage::from_pixel(800, 1200, Rgba([10, 20, 30, 128]));
    let mut webp_rgba = Vec::new();
    WebPEncoder::new_lossless(&mut webp_rgba)
        .write_image(rgba.as_raw(), 800, 1200, ExtendedColorType::Rgba8)
        .unwrap();
    let (webp_a_thumb, webp_a_mime) =
        resize_poster_bytes(&webp_rgba, 400).expect("webp rgba resize");
    assert_eq!(webp_a_mime, "image/png");
    assert!(image::load_from_memory(&webp_a_thumb)
        .unwrap()
        .color()
        .has_alpha());

    // Grayscale Luma8 -> JPEG, Grayscale+Alpha LumaA8 -> PNG, 16-bit Rgb16 -> JPEG
    let gray = GrayImage::from_pixel(800, 1200, Luma([180]));
    let mut gray_png = Vec::new();
    PngEncoder::new(&mut gray_png)
        .write_image(gray.as_raw(), 800, 1200, ExtendedColorType::L8)
        .unwrap();
    let (_, gray_mime) = resize_poster_bytes(&gray_png, 400).expect("luma8 resize");
    assert_eq!(gray_mime, "image/jpeg");

    let gray_a = GrayAlphaImage::from_pixel(800, 1200, LumaA([180, 96]));
    let mut gray_a_png = Vec::new();
    PngEncoder::new(&mut gray_a_png)
        .write_image(gray_a.as_raw(), 800, 1200, ExtendedColorType::La8)
        .unwrap();
    let (gray_a_thumb, gray_a_mime) = resize_poster_bytes(&gray_a_png, 400).expect("lumaA8 resize");
    assert_eq!(gray_a_mime, "image/png");
    assert!(image::load_from_memory(&gray_a_thumb)
        .unwrap()
        .color()
        .has_alpha());

    let rgb16: ImageBuffer<Rgb<u16>, Vec<u16>> =
        ImageBuffer::from_pixel(800, 1200, Rgb([30000, 40000, 50000]));
    let mut rgb16_png = Vec::new();
    let rgb16_bytes: Vec<u8> = rgb16
        .as_raw()
        .iter()
        .flat_map(|v| v.to_be_bytes())
        .collect();
    PngEncoder::new(&mut rgb16_png)
        .write_image(&rgb16_bytes, 800, 1200, ExtendedColorType::Rgb16)
        .unwrap();
    let (_, rgb16_mime) = resize_poster_bytes(&rgb16_png, 400).expect("rgb16 resize");
    assert_eq!(rgb16_mime, "image/jpeg");

    // Ultra-wide aspect ratio clamps target height to at least 1px
    let banner = encode_test_rgb_png(2000, 2, 0);
    let (banner_thumb, banner_mime) = resize_poster_bytes(&banner, 400).expect("banner resize");
    assert_eq!(banner_mime, "image/jpeg");
    let dec_banner = image::load_from_memory(&banner_thumb).unwrap();
    assert_eq!((dec_banner.width(), dec_banner.height()), (400, 1));
}

#[test]
fn test_poster_thumb_cache_eviction_lru_and_capacity_boundaries() {
    let mut cache = PosterThumbCache::with_limits(3, 100, 60);

    // Empty payloads and payloads exceeding the single-entry limit are ignored
    cache.insert_slice("empty".into(), b"", "image/jpeg");
    cache.insert_slice("too-big".into(), &[1u8; 61], "image/jpeg");
    assert_eq!(cache.len(), 0);
    assert_eq!(cache.total_bytes(), 0);

    // Zero-capacity caches safely ignore inserts
    let mut zero_entries = PosterThumbCache::with_limits(0, 100, 60);
    zero_entries.insert_slice("k".into(), &[1u8; 10], "image/jpeg");
    assert_eq!(zero_entries.len(), 0);
    let mut zero_bytes = PosterThumbCache::with_limits(3, 0, 60);
    zero_bytes.insert_slice("k".into(), &[1u8; 10], "image/jpeg");
    assert_eq!(zero_bytes.len(), 0);

    // Entry-count eviction removes least recently accessed key after get() refresh
    cache.insert_slice("k1".into(), &[1u8; 20], "image/jpeg");
    cache.insert_slice("k2".into(), &[2u8; 20], "image/jpeg");
    cache.insert_slice("k3".into(), &[3u8; 20], "image/jpeg");
    assert!(cache.get("k1").is_some());
    cache.insert_slice("k4".into(), &[4u8; 20], "image/jpeg");
    assert_eq!(cache.len(), 3);
    assert_eq!(cache.total_bytes(), 60);
    assert!(cache.get("k2").is_none());
    assert!(cache.get("k1").is_some());

    // Byte-budget eviction frees multiple entries until new payload fits
    cache.insert_slice("k5".into(), &[5u8; 55], "image/png");
    assert!(cache.total_bytes() <= 100);
    assert!(cache.get("k5").is_some());

    // Overwriting an existing key updates total_bytes accurately
    let before_bytes = cache.total_bytes();
    cache.insert_slice("k5".into(), &[6u8; 15], "image/png");
    assert_eq!(cache.total_bytes(), before_bytes - 40);
    assert_eq!(cache.get("k5").unwrap().0, vec![6u8; 15]);

    // Remote cache keys are deterministic and vary by bytes and target_width
    let rk1 = build_remote_thumb_cache_key(b"payload-a", 400);
    let rk2 = build_remote_thumb_cache_key(b"payload-a", 400);
    let rk3 = build_remote_thumb_cache_key(b"payload-a", 600);
    let rk4 = build_remote_thumb_cache_key(b"payload-b", 400);
    assert_eq!(rk1, rk2);
    assert_ne!(rk1, rk3);
    assert_ne!(rk1, rk4);
}

#[tokio::test]
async fn test_poster_thumb_cache_concurrent_access_and_fallback_paths() {
    let _cache_guard = POSTER_CACHE_TEST_LOCK.lock().await;
    let shared_raw = encode_test_rgb_png(800, 1200, 20);
    let shared_key = "test:concurrent:shared:400".to_string();

    let mut handles = Vec::new();
    for _ in 0..6 {
        let raw = shared_raw.clone();
        let key = shared_key.clone();
        handles.push(tokio::spawn(async move {
            thumbnail_poster_with_cache(raw, "image/png", key, 400).await
        }));
    }
    for idx in 0..4 {
        let raw = encode_test_rgb_png(600, 900, 15);
        let key = format!("test:concurrent:distinct:{idx}:300");
        handles.push(tokio::spawn(async move {
            thumbnail_poster_with_cache(raw, "image/png", key, 300).await
        }));
    }
    for idx in 0..2 {
        let key = format!("test:concurrent:corrupt:{idx}:400");
        handles.push(tokio::spawn(async move {
            thumbnail_poster_with_cache(b"not-a-valid-image".to_vec(), "image/webp", key, 400).await
        }));
    }

    let results = futures::future::join_all(handles).await;
    let first_shared = results[0].as_ref().unwrap().clone();
    assert_eq!(first_shared.1, "image/jpeg");
    let dec_shared = image::load_from_memory(&first_shared.0).unwrap();
    assert_eq!((dec_shared.width(), dec_shared.height()), (400, 600));
    for res in &results[1..6] {
        let pair = res.as_ref().unwrap();
        assert_eq!(pair.1, "image/jpeg");
        assert_eq!(pair.0, first_shared.0);
    }
    for res in &results[6..10] {
        let (bytes, mime) = res.as_ref().unwrap();
        assert_eq!(*mime, "image/jpeg");
        let dec = image::load_from_memory(bytes).unwrap();
        assert_eq!((dec.width(), dec.height()), (300, 450));
    }
    for res in &results[10..12] {
        let (bytes, mime) = res.as_ref().unwrap();
        assert_eq!(*mime, "image/webp");
        assert_eq!(bytes, b"not-a-valid-image");
    }
}

#[tokio::test]
async fn test_poster_local_size_limits_root_dedup_width_zero_and_confinement() {
    let _cache_guard = POSTER_CACHE_TEST_LOCK.lock().await;

    // collect_task_local_roots deduplicates identical roots and supports absolute sub_dir fallback
    let task_with_dupes = SyncTask {
        strm_output_dir: "/strm/base".to_string(),
        folder_mappings: vec![
            TaskFolderMapping {
                cloud_path: "/A".to_string(),
                strm_sub_dir: String::new(),
                ..Default::default()
            },
            TaskFolderMapping {
                cloud_path: "/B".to_string(),
                strm_sub_dir: "sub".to_string(),
                ..Default::default()
            },
            TaskFolderMapping {
                cloud_path: "/C".to_string(),
                strm_sub_dir: "sub".to_string(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let deduped = collect_task_local_roots(&task_with_dupes);
    assert_eq!(
        deduped,
        vec![PathBuf::from("/strm/base"), PathBuf::from("/strm/base/sub")]
    );

    let task_abs_mapping = SyncTask {
        strm_output_dir: String::new(),
        folder_mappings: vec![
            TaskFolderMapping {
                cloud_path: "/A".to_string(),
                strm_sub_dir: "relative-ignored".to_string(),
                ..Default::default()
            },
            TaskFolderMapping {
                cloud_path: "/B".to_string(),
                strm_sub_dir: "/abs/mapping/root".to_string(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    assert_eq!(
        collect_task_local_roots(&task_abs_mapping),
        vec![PathBuf::from("/abs/mapping/root")]
    );

    // target_width=Some(0) opts out of resizing and caching; Some(400) transitions NeedsResize -> Ready
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("strm");
    let show_dir = root.join("ThumbShow");
    std::fs::create_dir_all(&show_dir).unwrap();
    let raw_png = encode_test_rgb_png(800, 1200, 15);
    std::fs::write(show_dir.join("poster.png"), &raw_png).unwrap();

    match read_confined_poster_under_roots_for_width(
        std::slice::from_ref(&root),
        "ThumbShow",
        Some(0),
    )
    .expect("width 0 should read raw poster")
    {
        LocalPosterRead::Ready((bytes, mime)) => {
            assert_eq!(bytes, raw_png);
            assert_eq!(mime, "image/png");
        }
        LocalPosterRead::NeedsResize { .. } => panic!("width 0 must not request resize"),
    }

    let cache_key = match read_confined_poster_under_roots_for_width(
        std::slice::from_ref(&root),
        "ThumbShow",
        Some(400),
    )
    .expect("width 400 should read poster")
    {
        LocalPosterRead::NeedsResize {
            raw,
            mime,
            cache_key,
        } => {
            let (thumb, thumb_mime) =
                thumbnail_poster_with_cache(raw, mime, cache_key.clone(), 400).await;
            assert_eq!(thumb_mime, "image/jpeg");
            assert_eq!(image::load_from_memory(&thumb).unwrap().width(), 400);
            cache_key
        }
        LocalPosterRead::Ready(_) => panic!("cold cache should return NeedsResize"),
    };
    assert!(!cache_key.is_empty());

    match read_confined_poster_under_roots_for_width(
        std::slice::from_ref(&root),
        "ThumbShow",
        Some(400),
    )
    .expect("warm cache should hit")
    {
        LocalPosterRead::Ready((_, mime)) => assert_eq!(mime, "image/jpeg"),
        LocalPosterRead::NeedsResize { .. } => panic!("warm cache should return Ready"),
    }

    // Oversized local poster (> 12 MiB) is rejected
    let huge_dir = root.join("HugeShow");
    std::fs::create_dir_all(&huge_dir).unwrap();
    let huge_file = std::fs::File::create(huge_dir.join("poster.jpg")).unwrap();
    huge_file.set_len(12 * 1024 * 1024 + 1).unwrap();
    assert!(read_confined_poster_under_roots(std::slice::from_ref(&root), "HugeShow").is_none());

    // Symlink escaping root must be rejected on Unix
    #[cfg(unix)]
    {
        let outside = tmp.path().join("outside.jpg");
        std::fs::write(&outside, b"secret-outside").unwrap();
        let sym_dir = root.join("SymlinkShow");
        std::fs::create_dir_all(&sym_dir).unwrap();
        std::os::unix::fs::symlink(&outside, sym_dir.join("poster.jpg")).unwrap();
        assert!(read_confined_poster_under_roots(&[root], "SymlinkShow").is_none());
    }
}

#[test]
fn test_openlist_drive_media_catalog_root_resolution_and_subtree_scan() {
    let mut drive = make_drive("openlist-drv-1", "OpenListMedia");
    drive.account_id = String::new();
    drive.is_team_drive = false;
    drive.provider_type = crate::models::CloudProviderType::OpenList;
    drive.provider_config_json =
        r#"{"base_url":"https://alist.example.com","root_path":"/Media"}"#.to_string();

    let tmp = TempDir::new().unwrap();
    let local_root = tmp.path().join("openlist_strm");
    std::fs::create_dir_all(local_root.join("OpenListShow (2026)")).unwrap();
    std::fs::write(
        local_root.join("OpenListShow (2026)").join("poster.jpg"),
        b"ol-poster",
    )
    .unwrap();

    // Explicit monitor path and fallback drive root both resolve cleanly for OpenList drives
    let task = SyncTask {
        id: "t-openlist".to_string(),
        drive_id: drive.drive_id.clone(),
        cloud_monitor_path: "/Media/Anime".to_string(),
        strm_output_dir: local_root.to_string_lossy().to_string(),
        ..Default::default()
    };
    let (cloud_root, resolved_local) =
        resolve_task_root_cloud_and_local(&drive, &task).expect("openlist root");
    assert_eq!(cloud_root, "/Media/Anime");
    assert_eq!(resolved_local, local_root);

    let fallback_task = SyncTask {
        id: "t-openlist-fallback".to_string(),
        drive_id: drive.drive_id.clone(),
        cloud_monitor_path: String::new(),
        strm_output_dir: local_root.to_string_lossy().to_string(),
        ..Default::default()
    };
    let (fallback_cloud, _) =
        resolve_task_root_cloud_and_local(&drive, &fallback_task).expect("openlist fallback root");
    assert_eq!(fallback_cloud, "/OpenListMedia");

    // Subtree grouping and entry building work identically for OpenList virtual node IDs
    let mut show_node = make_cloud_node(
        "ol:/Media/Anime/OpenListShow (2026)",
        "ol:/Media/Anime",
        "OpenListShow (2026)",
        true,
    );
    show_node.drive_id = drive.drive_id.clone();
    let mut s1_node = make_cloud_node(
        "ol:/Media/Anime/OpenListShow (2026)/Season 1",
        &show_node.id,
        "Season 1",
        true,
    );
    s1_node.drive_id = drive.drive_id.clone();
    let mut ep_node = make_cloud_node(
        "ol:/Media/Anime/OpenListShow (2026)/Season 1/OpenListShow S01E01.mkv",
        &s1_node.id,
        "OpenListShow S01E01.mkv",
        false,
    );
    ep_node.drive_id = drive.drive_id.clone();

    let grouped = group_bulk_subtree_into_raw_entries(
        "ol:/Media/Anime",
        vec![
            (show_node, "OpenListShow (2026)".to_string()),
            (s1_node, "OpenListShow (2026)/Season 1".to_string()),
            (
                ep_node,
                "OpenListShow (2026)/Season 1/OpenListShow S01E01.mkv".to_string(),
            ),
        ],
    );
    assert_eq!(grouped.len(), 1);

    let ctx = EntryScanContext {
        task_id: task.id.clone(),
        drive_id: drive.drive_id.clone(),
        root_cloud_path: cloud_root,
        local_strm_root: resolved_local,
        video_exts: task_video_exts(&task),
        cfg: AppConfig::default(),
    };
    let entry = build_scanned_media_entry(&ctx, grouped.into_iter().next().unwrap())
        .expect("openlist scanned entry");
    assert_eq!(entry.drive_id, "openlist-drv-1");
    assert_eq!(entry.title, "OpenListShow");
    assert_eq!(entry.year, Some(2026));
    assert!(entry.has_local_poster);
    assert!(!entry.is_movie);
    assert_eq!(entry.total_video_files, 1);
}

#[test]
fn test_nfo_genres_and_is_likely_anime_signals() {
    let xml = r#"<tvshow>
      <title>铁旅！邂逅铁道少女</title>
      <originaltitle>てつりょー！ meet with 鉄道むすめ</originaltitle>
      <genre>Animation</genre>
      <genre>动画</genre>
    </tvshow>"#;
    let parsed = parse_nfo_str(xml);
    assert_eq!(parsed.genres, vec!["Animation", "动画"]);

    // Japanese kana in original_title detects anime even under generic /TV path.
    let mut kana_entry = make_scanned_entry("铁旅", false);
    kana_entry.original_title = "てつりょー！".to_string();
    assert!(is_likely_anime(&kana_entry, None));

    // NFO Animation genre detects anime regardless of folder path.
    let mut genre_entry = make_scanned_entry("Western Cartoon", false);
    genre_entry.nfo_genres = vec!["Animation".to_string()];
    assert!(is_likely_anime(&genre_entry, None));

    // Aniup and Chinese anime library paths detect anime.
    let mut aniup_entry = make_scanned_entry("My Show", false);
    aniup_entry.cloud_path = "/Media/Aniup/My Show (2026)".to_string();
    assert!(is_likely_anime(&aniup_entry, None));

    // Ordinary live-action TV show is not classified as anime.
    let mut live_action = make_scanned_entry("Severance", false);
    live_action.original_title = "Severance".to_string();
    live_action.nfo_genres = vec!["Drama".to_string(), "Sci-Fi".to_string()];
    assert!(!is_likely_anime(&live_action, None));
}

#[test]
fn test_bangumi_partial_official_episodes_does_not_mark_season_ended() {
    let mut local_ep_map = BTreeMap::new();
    for ep in 1..=10 {
        local_ep_map.insert(
            ep,
            ParsedEpisodeFile {
                file_id: format!("f{ep}"),
                file_name: format!("Show S01E{ep:02} [GroupA].mkv"),
                season: 1,
                episode: ep,
                release_group: "GroupA".to_string(),
                quality: "1080p".to_string(),
                language: String::new(),
                file_size: 1024,
                modified_time: 1_700_000_000,
            },
        );
    }
    let mut versions = BTreeMap::new();
    versions.insert(
        "GroupA · 1080p".to_string(),
        ScannedVersionBucket {
            release_group: "GroupA".to_string(),
            quality: "1080p".to_string(),
            language: String::new(),
            episodes: local_ep_map,
            latest_modified_at: 1_700_000_000,
        },
    );
    let bucket = ScannedSeasonBucket {
        season_number: 1,
        folder_id: "s1".to_string(),
        folder_name: "Season 1".to_string(),
        versions,
    };

    // Official expects 12 episodes, but only 1..=10 are populated with past air dates.
    let official_10: Vec<TmdbEpisodeInfo> = (1..=10)
        .map(|ep| TmdbEpisodeInfo {
            episode_number: ep,
            name: format!("Ep {ep}"),
            air_date: "2026-01-10".to_string(),
        })
        .collect();
    let partial = build_season_detail(&bucket, Some(&official_10), 12, false, "2026-04-01");
    assert_eq!(partial.expected_episodes, 12);
    assert_eq!(partial.aired_episodes, 10);
    assert!(!partial.season_ended);
    assert_eq!(
        partial.versions[0].cells[10].state,
        EpisodeCellState::Unaired
    );
    assert_eq!(
        partial.versions[0].cells[11].state,
        EpisodeCellState::Unaired
    );

    // Once all 12 official episodes have aired, the season is ended.
    let mut official_12 = official_10;
    official_12.push(TmdbEpisodeInfo {
        episode_number: 11,
        name: "Ep 11".to_string(),
        air_date: "2026-03-10".to_string(),
    });
    official_12.push(TmdbEpisodeInfo {
        episode_number: 12,
        name: "Ep 12".to_string(),
        air_date: "2026-03-17".to_string(),
    });
    let ended = build_season_detail(&bucket, Some(&official_12), 12, false, "2026-04-01");
    assert_eq!(ended.expected_episodes, 12);
    assert_eq!(ended.aired_episodes, 12);
    assert!(ended.season_ended);
}

#[test]
fn test_connector_cluster_policy_all_four_modes() {
    let make_row = |group: &str, present: &[u32]| {
        let cells = (1..=4)
            .map(|ep| VersionEpisodeCell {
                episode: ep,
                state: if present.contains(&ep) {
                    EpisodeCellState::Present
                } else {
                    EpisodeCellState::AiredMissing
                },
                file_id: if present.contains(&ep) {
                    format!("{group}-e{ep}")
                } else {
                    String::new()
                },
                file_name: if present.contains(&ep) {
                    format!("Show S01E{ep:02} [{group}].mkv")
                } else {
                    String::new()
                },
                file_size: if present.contains(&ep) { 1024 } else { 0 },
                air_date: "2026-01-01".to_string(),
                ep_title: format!("Ep {ep}"),
            })
            .collect();
        VersionProgressRow {
            version_key: format!("{group} · 1080p"),
            release_group: group.to_string(),
            quality: "1080p".to_string(),
            language: String::new(),
            present_count: present.len(),
            aired_count: 4,
            expected_count: 4,
            complete: present.len() == 4,
            latest_modified_at: 1_700_000_000,
            file_ids: present.iter().map(|ep| format!("{group}-e{ep}")).collect(),
            cells,
        }
    };

    let row_a = make_row("Nekomoe&LoliHouse", &[3, 4]);
    let row_b = make_row("Nekomoe@LoliHouse", &[1, 2]);
    let clusters = detect_mergeable_clusters(1, &[row_a.clone(), row_b.clone()]);
    assert_eq!(clusters.len(), 1);

    let season = SeasonCatalogDetail {
        season_number: 1,
        season_name: "Season 1".to_string(),
        folder_id: "s1".to_string(),
        folder_name: "Season 1".to_string(),
        expected_episodes: 4,
        aired_episodes: 4,
        season_ended: true,
        latest_air_date: "2026-01-22".to_string(),
        versions: vec![row_a, row_b],
        mergeable_clusters: clusters,
    };
    let card = MediaCatalogCard {
        series_key: "drv1:show1".to_string(),
        task_id: "t1".to_string(),
        folder_id: "show1".to_string(),
        folder_name: "Ranma (2024)".to_string(),
        title: "Ranma".to_string(),
        series_ended: true,
        any_season_ended: true,
        latest_modified_at: 1_700_000_000,
        ..Default::default()
    };
    let detail = MediaCatalogEntryDetail {
        card,
        seasons: vec![season],
        ..Default::default()
    };

    let base_rule = MediaMigrationRule {
        id: "r1".to_string(),
        name: "Auto Anime".to_string(),
        enabled: true,
        src_task_id: "t1".to_string(),
        dst_task_id: "t2".to_string(),
        granularity: MediaMigrationGranularity::Season,
        completion_scope: MediaMigrationCompletionScope::SeasonEnded,
        version_policy: MediaMigrationVersionPolicy::AllVersions,
        execution_mode: MediaMigrationExecutionMode::Auto,
        quiet_days: 0,
        ..Default::default()
    };

    // FallbackApproval keeps the candidate, populates recommended merge target, and flags requires_approval.
    let mut r_fallback = base_rule.clone();
    r_fallback.connector_cluster_policy = MediaMigrationConnectorClusterPolicy::FallbackApproval;
    let c_fallback = evaluate_entry_against_rule(&detail, &r_fallback, 1_700_000_100);
    assert_eq!(c_fallback.len(), 1);
    assert!(c_fallback[0].has_connector_cluster);
    assert!(c_fallback[0].requires_approval);
    assert!(!c_fallback[0].merge_target_group.is_empty());
    assert_eq!(c_fallback[0].merge_source_groups.len(), 2);

    // AutoMerge sets merge fields and runs without requiring approval.
    let mut r_auto = base_rule.clone();
    r_auto.connector_cluster_policy = MediaMigrationConnectorClusterPolicy::AutoMerge;
    let c_auto = evaluate_entry_against_rule(&detail, &r_auto, 1_700_000_100);
    assert_eq!(c_auto.len(), 1);
    assert!(c_auto[0].has_connector_cluster);
    assert!(!c_auto[0].requires_approval);
    assert!(!c_auto[0].merge_target_group.is_empty());

    // MigrateAsIs clears merge target and runs without requiring approval.
    let mut r_asis = base_rule.clone();
    r_asis.connector_cluster_policy = MediaMigrationConnectorClusterPolicy::MigrateAsIs;
    let c_asis = evaluate_entry_against_rule(&detail, &r_asis, 1_700_000_100);
    assert_eq!(c_asis.len(), 1);
    assert!(c_asis[0].has_connector_cluster);
    assert!(!c_asis[0].requires_approval);
    assert!(c_asis[0].merge_target_group.is_empty());

    // Strict rejects split connector clusters when no single version row is complete.
    let mut r_strict = base_rule;
    r_strict.connector_cluster_policy = MediaMigrationConnectorClusterPolicy::Strict;
    let c_strict = evaluate_entry_against_rule(&detail, &r_strict, 1_700_000_100);
    assert!(c_strict.is_empty());
}

#[test]
fn test_hardening_cjk_air_dates_and_episode_matrix_caps() {
    let bucket = ScannedSeasonBucket {
        season_number: 1,
        folder_id: "sf-cjk".to_string(),
        folder_name: "Season 1".to_string(),
        versions: BTreeMap::new(),
    };
    let official = vec![
        TmdbEpisodeInfo {
            episode_number: 1,
            name: "CJK Date".to_string(),
            air_date: "2026年01月01日".to_string(),
        },
        TmdbEpisodeInfo {
            episode_number: 2,
            name: "Malformed".to_string(),
            air_date: "---unknown---".to_string(),
        },
        TmdbEpisodeInfo {
            episode_number: 3,
            name: "Valid Aired".to_string(),
            air_date: "2026-01-05".to_string(),
        },
    ];
    let season = build_season_detail(&bucket, Some(&official), 3, false, "2026-01-20");
    assert_eq!(season.expected_episodes, 3);
    assert_eq!(season.aired_episodes, 1);
    assert!(!season.season_ended);

    // Pathological fallback_expected_count must be capped to prevent OOM allocations.
    let capped = build_season_detail(&bucket, None, u32::MAX, false, "2026-01-20");
    assert_eq!(capped.expected_episodes, 5_000);
}

#[test]
fn test_hardening_parser_cjk_tags_separators_and_episode_cap() {
    assert_eq!(extract_season_from_folder_name("Season_02"), Some(2));
    assert_eq!(extract_season_from_folder_name("Season.03"), Some(3));
    assert_eq!(extract_season_from_folder_name("Season-4"), Some(4));
    assert_eq!(extract_season_from_folder_name("第05季"), Some(5));

    let (title, year, tmdb) = extract_folder_identity("葬送的芙莉莲 （2023）【tmdb-209867】");
    assert_eq!(title, "葬送的芙莉莲");
    assert_eq!(year, Some(2023));
    assert_eq!(tmdb, Some(209867));

    let (empty_title, empty_year, empty_tmdb) = extract_folder_identity("   ");
    assert!(empty_title.is_empty());
    assert_eq!(empty_year, None);
    assert_eq!(empty_tmdb, None);

    let cfg = AppConfig::default();
    assert!(parse_video_episode_and_version(
        "huge-ep",
        "Show/Show - S01E999999.mkv",
        "Show - S01E999999.mkv",
        Some(1),
        1024,
        1_700_000_000,
        &cfg,
    )
    .is_none());
}

#[test]
fn test_hardening_cjk_cloud_path_and_filename_validation() {
    let drive = make_drive("drv-cjk", "Media");
    let task = SyncTask {
        id: "t-cjk".to_string(),
        drive_id: drive.drive_id.clone(),
        cloud_monitor_path: "/a".to_string(),
        strm_output_dir: "/tmp/strm_cjk".to_string(),
        ..Default::default()
    };
    // Prefix length 3 ("/a/") falls inside multi-byte UTF-8 char in "/动画/剧集.mkv" and must not panic.
    assert!(resolve_local_dir_for_cloud_file(&drive, &task, "/动画/剧集.mkv").is_none());

    // Path separators in input filename must be rejected by replace_release_group_in_filename.
    assert!(replace_release_group_in_filename(
        "../Show [GroupA] S01E01.mkv",
        &["GroupA".to_string()],
        "GroupB",
    )
    .is_none());
}

#[test]
fn test_hardening_confined_paths_symlinks_and_deterministic_duplicates() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("strm_root");
    std::fs::create_dir_all(&root).unwrap();

    // Traversal segments must be rejected by join_confined_child.
    assert!(join_confined_child(&root, "..").is_none());
    assert!(join_confined_child(&root, "../outside").is_none());
    assert!(join_confined_child(&root, ".").is_none());
    assert!(join_confined_child(&root, "Season 1").is_some());

    // Traversal folder names in build_scanned_media_entry must not read outside local_strm_root.
    std::fs::write(
        tmp.path().join("tvshow.nfo"),
        "<tvshow><title>LEAKED</title></tvshow>",
    )
    .unwrap();
    let ctx = EntryScanContext {
        task_id: "t1".to_string(),
        drive_id: "drv1".to_string(),
        root_cloud_path: "/TV".to_string(),
        local_strm_root: root.clone(),
        video_exts: task_video_exts(&SyncTask {
            strm_exts: ".mkv".to_string(),
            ..Default::default()
        }),
        cfg: AppConfig::default(),
    };
    let traversal_show = make_cloud_node("show-bad", "root", "..", true);
    let ep_a = CloudNode {
        id: "fid-b".to_string(),
        size: 1000,
        modified_time: 100,
        ..make_cloud_node("fid-b", "show-bad", "Show S01E01 [GroupA].mkv", false)
    };
    let ep_b = CloudNode {
        id: "fid-a".to_string(),
        size: 1000,
        modified_time: 100,
        ..make_cloud_node("fid-a", "show-bad", "Show S01E01 [GroupA].mkv", false)
    };
    let built = build_scanned_media_entry(
        &ctx,
        (
            traversal_show,
            Vec::new(),
            vec![
                (ep_a, "Show S01E01 [GroupA].mkv".to_string()),
                (ep_b, "Show S01E01 [GroupA].mkv".to_string()),
            ],
        ),
    )
    .expect("entry builds without reading escaped nfo");
    assert_ne!(built.title, "LEAKED");
    // Equal size and mtime tie-break deterministically selects lexicographically smaller file_id.
    let s1 = built.seasons.get(&1).expect("season 1");
    let v = s1.versions.values().next().expect("version");
    assert_eq!(v.episodes.get(&1).expect("ep 1").file_id, "fid-a");

    // Local STRM rename rejects traversal names and rewrites atomically.
    let strm_dir = root.join("RenameShow");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::write(
        strm_dir.join("Show [A] S01E01.strm"),
        "http://example/Show [A] S01E01.mkv",
    )
    .unwrap();
    assert_eq!(
        rename_local_strm_and_paired_meta(&strm_dir, "../escape.mkv", "Show [B] S01E01.mkv"),
        (0, 0)
    );
    let (renamed_strms, _) =
        rename_local_strm_and_paired_meta(&strm_dir, "Show [A] S01E01.mkv", "Show [B] S01E01.mkv");
    assert_eq!(renamed_strms, 1);
    assert!(!strm_dir.join("Show [A] S01E01.strm").exists());
    assert_eq!(
        std::fs::read_to_string(strm_dir.join("Show [B] S01E01.strm")).unwrap(),
        "http://example/Show [B] S01E01.mkv"
    );

    #[cfg(unix)]
    {
        // Symlinked poster must not shadow a valid non-symlink poster in the same directory.
        let outside_img = tmp.path().join("outside_secret.jpg");
        std::fs::write(&outside_img, b"secret").unwrap();
        let mixed_dir = root.join("MixedPoster");
        std::fs::create_dir_all(&mixed_dir).unwrap();
        std::os::unix::fs::symlink(&outside_img, mixed_dir.join("poster.jpg")).unwrap();
        std::fs::write(mixed_dir.join("folder.jpg"), b"safe-folder").unwrap();
        let (bytes, mime) =
            read_confined_poster_under_roots(std::slice::from_ref(&root), "MixedPoster")
                .expect("falls back to safe folder.jpg");
        assert_eq!(bytes, b"safe-folder");
        assert_eq!(mime, "image/jpeg");

        // Symlinked tvshow.nfo must be ignored by scan_local_dir_fast.
        let sym_nfo_dir = root.join("SymNfo");
        std::fs::create_dir_all(&sym_nfo_dir).unwrap();
        std::os::unix::fs::symlink(
            tmp.path().join("tvshow.nfo"),
            sym_nfo_dir.join("tvshow.nfo"),
        )
        .unwrap();
        let (_, nfo, _, has_tvshow) = scan_local_dir_fast(&sym_nfo_dir);
        assert!(nfo.is_none());
        assert!(!has_tvshow);

        // Symlinked source/destination metadata files must not be copied or overwritten.
        let meta_src = tmp.path().join("meta_src");
        let meta_dst = tmp.path().join("meta_dst");
        std::fs::create_dir_all(&meta_src).unwrap();
        std::fs::create_dir_all(&meta_dst).unwrap();
        std::os::unix::fs::symlink(&outside_img, meta_src.join("poster.jpg")).unwrap();
        std::fs::write(meta_src.join("tvshow.nfo"), "<tvshow/>").unwrap();
        std::os::unix::fs::symlink(&outside_img, meta_dst.join("tvshow.nfo")).unwrap();
        let copied = copy_show_root_metadata_non_destructive(
            &meta_src,
            &meta_dst,
            LocalMoveConflictPolicy::Overwrite,
        );
        assert_eq!(copied, 0);
        assert_eq!(std::fs::read(&outside_img).unwrap(), b"secret");
    }
}
