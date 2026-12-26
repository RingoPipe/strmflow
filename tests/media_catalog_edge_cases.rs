mod common;

use chrono::Utc;
use common::TestHarness;
use strmflow::media_catalog::{
    approve_media_migration_batch, execute_catalog_migration,
    execute_pending_media_migration_items, get_media_catalog_entry_detail, list_task_media_catalog,
    merge_version_filenames, resolve_catalog_poster_bytes, run_media_migration_rule,
    save_media_series_override, CatalogPosterLookup, MediaCatalogMigrateItemReq,
    MediaCatalogMigrateReq, MediaSeriesOverrideReq, MergeVersionsReq,
};
use strmflow::models::{
    CloudNode, MediaMetaCacheRecord, MediaMigrationCompletionScope, MediaMigrationExecutionMode,
    MediaMigrationGranularity, MediaMigrationRule, MediaMigrationVersionPolicy,
    PendingApprovalBatch,
};

fn mk_node(drive_id: &str, id: &str, parent_id: &str, name: &str, is_dir: bool) -> CloudNode {
    CloudNode {
        id: id.to_string(),
        drive_id: drive_id.to_string(),
        parent_id: parent_id.to_string(),
        name: name.to_string(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".to_string()
        } else {
            "video/x-matroska".to_string()
        },
        is_dir,
        size: if is_dir { 0 } else { 1_048_576 },
        md5_checksum: String::new(),
        modified_time: 1_700_000_000,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

async fn seed_catalog_fixture(h: &TestHarness) -> String {
    h.seed_account("acc1").await;
    h.seed_drive("drv1", "acc1", "1").await;
    let mut task = h.seed_task("t1", "drv1", "/MediaDrive/Anime").await;
    task.strm_exts = ".mkv;.mp4".to_string();
    h.db.upsert_task(&task).await.expect("upsert task");

    let nodes = vec![
        mk_node("drv1", "anime_root", "drv1", "Anime", true),
        mk_node("drv1", "show1", "anime_root", "Frieren (2023)", true),
        mk_node("drv1", "s1", "show1", "Season 1", true),
        mk_node(
            "drv1",
            "ep1",
            "s1",
            "[LoliHouse] Frieren - S01E01 [1080p].mkv",
            false,
        ),
    ];
    h.db.upsert_nodes_batch(&nodes)
        .await
        .expect("seed cloud nodes");
    task.id
}

#[tokio::test]
async fn test_list_and_detail_error_paths_and_tmdb_source_variants() {
    let h = TestHarness::new().await;

    // Missing task errors cleanly
    let err = list_task_media_catalog(&h.coord, "no-such-task", false)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("no-such-task"));

    // Task pointing to a missing drive errors cleanly
    let orphan_task = h.seed_task("orphan", "missing-drv", "/").await;
    let drv_err = list_task_media_catalog(&h.coord, &orphan_task.id, false)
        .await
        .unwrap_err();
    assert!(drv_err.to_string().contains("missing-drv"));

    let task_id = seed_catalog_fixture(&h).await;
    let mut cfg = h.db.load_config().expect("load config");
    cfg.strm_defaults.tmdb_api_key.clear();
    cfg.telegram.tmdb_api_key.clear();
    cfg.strm_defaults.enable_bangumi_fallback = false;
    h.db.save_config(&cfg).await.expect("save config");

    let list_none = list_task_media_catalog(&h.coord, &task_id, false)
        .await
        .expect("list catalog without keys");
    assert_eq!(list_none.tmdb_source, "none");
    assert!(!list_none.has_tmdb_key);
    assert!(!list_none.enriching);
    assert_eq!(list_none.items.len(), 1);
    assert_eq!(list_none.items[0].title, "Frieren");
    assert_eq!(list_none.items[0].year, Some(2023));

    // Telegram TMDB fallback key is reported as telegram_fallback; seed a fresh
    // negative search cache entry so listing stays offline and spawns no enrichment task.
    let now = Utc::now().timestamp();
    h.db.upsert_media_meta_cache(MediaMetaCacheRecord {
        cache_key: "tmdb:search:tv:frieren:2023".to_string(),
        provider: "tmdb".to_string(),
        payload_json: "null".to_string(),
        fetched_at: now,
        expires_at: now + 3600,
    })
    .await
    .expect("seed negative tmdb search cache");
    cfg.telegram.tmdb_api_key = "tg-key".to_string();
    h.db.save_config(&cfg)
        .await
        .expect("save telegram fallback key");
    let list_tg = list_task_media_catalog(&h.coord, &task_id, false)
        .await
        .expect("list with telegram fallback");
    assert_eq!(list_tg.tmdb_source, "telegram_fallback");
    assert!(list_tg.has_tmdb_key);
    assert!(!list_tg.enriching);
    assert_eq!(list_tg.pending_enrich_count, 0);

    // Missing folder_id in get_media_catalog_entry_detail returns an error
    let missing_entry = get_media_catalog_entry_detail(&h.coord, &task_id, "missing-folder", false)
        .await
        .unwrap_err();
    assert!(missing_entry.to_string().contains("missing-folder"));
}

#[tokio::test]
async fn test_save_override_normalization_and_local_poster_lookup() {
    let h = TestHarness::new().await;
    let task_id = seed_catalog_fixture(&h).await;

    let mut cfg = h.db.load_config().expect("load config");
    cfg.strm_defaults.tmdb_api_key.clear();
    cfg.telegram.tmdb_api_key.clear();
    cfg.strm_defaults.enable_bangumi_fallback = false;
    h.db.save_config(&cfg).await.expect("save config");

    // Unknown grouping_mode normalizes to "auto"; non-positive IDs become None
    let detail = save_media_series_override(
        &h.coord,
        &MediaSeriesOverrideReq {
            task_id: task_id.clone(),
            folder_id: "show1".to_string(),
            tmdb_id: Some(0),
            bangumi_id: Some(-5),
            grouping_mode: "invalid_mode".to_string(),
            episode_group_id: "  eg-trim  ".to_string(),
            episode_group_name: "  TV  ".to_string(),
        },
    )
    .await
    .expect("save override");
    assert_eq!(detail.card.folder_id, "show1");

    let stored =
        h.db.get_media_series_override("drv1:show1")
            .await
            .expect("read override")
            .expect("override persisted");
    assert_eq!(stored.grouping_mode, "auto");
    assert_eq!(stored.tmdb_id, None);
    assert_eq!(stored.bangumi_id, None);
    assert_eq!(stored.episode_group_id, "eg-trim");
    assert_eq!(stored.episode_group_name, "TV");

    // Local poster lookup returns confined bytes; empty lookup returns None without network
    let show_dir = h.strm_dir.join("Frieren (2023)");
    std::fs::create_dir_all(&show_dir).expect("create show dir");
    std::fs::write(show_dir.join("poster.png"), b"png-bytes").expect("write poster");

    let (bytes, mime) = resolve_catalog_poster_bytes(
        &h.coord,
        &cfg,
        &CatalogPosterLookup {
            task_id: &task_id,
            rel_path: "Frieren (2023)",
            ..Default::default()
        },
    )
    .await
    .expect("resolve local poster");
    assert_eq!(bytes, b"png-bytes");
    assert_eq!(mime, "image/png");

    assert!(resolve_catalog_poster_bytes(
        &h.coord,
        &cfg,
        &CatalogPosterLookup {
            task_id: "",
            rel_path: "",
            ..Default::default()
        },
    )
    .await
    .is_none());
}

#[tokio::test]
async fn test_merge_version_filenames_and_migration_validation_boundaries() {
    let h = TestHarness::new().await;
    let task_id = seed_catalog_fixture(&h).await;

    // Invalid target release group rejected before touching DB or Drive
    assert!(merge_version_filenames(
        &h.coord,
        &MergeVersionsReq {
            task_id: task_id.clone(),
            target_release_group: "bad/group".to_string(),
            file_ids: vec!["ep1".to_string()],
            ..Default::default()
        },
    )
    .await
    .is_err());

    // Empty file_ids short-circuits cleanly
    let empty_merge = merge_version_filenames(
        &h.coord,
        &MergeVersionsReq {
            task_id: task_id.clone(),
            target_release_group: "Unified".to_string(),
            file_ids: Vec::new(),
            ..Default::default()
        },
    )
    .await
    .expect("empty merge");
    assert_eq!(empty_merge.renamed_cloud_files, 0);
    assert_eq!(empty_merge.skipped, 0);

    // Missing/unmatched/duplicate file IDs are skipped without calling Drive rename
    let skipped_merge = merge_version_filenames(
        &h.coord,
        &MergeVersionsReq {
            task_id: task_id.clone(),
            target_release_group: "Unified".to_string(),
            source_release_groups: vec!["NonMatchingGroup".to_string()],
            file_ids: vec![
                " ".to_string(),
                "missing-node".to_string(),
                "ep1".to_string(),
                "ep1".to_string(),
            ],
            ..Default::default()
        },
    )
    .await
    .expect("skipped merge");
    assert_eq!(skipped_merge.renamed_cloud_files, 0);
    assert_eq!(skipped_merge.skipped, 2);

    // execute_catalog_migration: empty items short-circuits
    let empty_mig = execute_catalog_migration(&h.coord, &MediaCatalogMigrateReq::default())
        .await
        .expect("empty migration");
    assert_eq!(empty_mig.migrated_items, 0);
    assert!(empty_mig.errors.is_empty());

    // Missing node, missing season_folder_id, and missing version file_ids collect per-item errors
    let mig_resp = execute_catalog_migration(
        &h.coord,
        &MediaCatalogMigrateReq {
            src_task_id: task_id.clone(),
            dst_task_id: task_id.clone(),
            items: vec![
                MediaCatalogMigrateItemReq {
                    folder_id: "   ".to_string(),
                    ..Default::default()
                },
                MediaCatalogMigrateItemReq {
                    folder_id: "no-such-node".to_string(),
                    granularity: MediaMigrationGranularity::Series,
                    ..Default::default()
                },
                MediaCatalogMigrateItemReq {
                    folder_id: "show1".to_string(),
                    granularity: MediaMigrationGranularity::Season,
                    season_folder_id: String::new(),
                    ..Default::default()
                },
                MediaCatalogMigrateItemReq {
                    folder_id: "show1".to_string(),
                    granularity: MediaMigrationGranularity::Version,
                    file_ids: vec!["  ".to_string()],
                    ..Default::default()
                },
            ],
            ..Default::default()
        },
    )
    .await
    .expect("validation errors collected");
    assert_eq!(mig_resp.migrated_items, 0);
    assert_eq!(mig_resp.errors.len(), 3);
}

#[tokio::test]
async fn test_rules_runner_and_approval_batch_edge_cases() {
    let h = TestHarness::new().await;
    let task_id = seed_catalog_fixture(&h).await;

    let mut cfg = h.db.load_config().expect("load config");
    cfg.strm_defaults.tmdb_api_key.clear();
    cfg.telegram.tmdb_api_key.clear();
    cfg.strm_defaults.enable_bangumi_fallback = false;
    h.db.save_config(&cfg).await.expect("save config");

    // Missing rule returns error
    assert!(run_media_migration_rule(&h.coord, "missing-rule", true)
        .await
        .is_err());

    // Rule matching nothing: dry_run leaves last_run_at untouched, live run updates it
    let rule = MediaMigrationRule {
        id: "rule-empty".to_string(),
        name: "Ended Archive".to_string(),
        src_task_id: task_id.clone(),
        dst_task_id: task_id.clone(),
        granularity: MediaMigrationGranularity::Series,
        completion_scope: MediaMigrationCompletionScope::SeriesEnded,
        version_policy: MediaMigrationVersionPolicy::AllVersions,
        execution_mode: MediaMigrationExecutionMode::Approval,
        ..Default::default()
    };
    h.db.upsert_media_migration_rule(&rule)
        .await
        .expect("save rule");

    let dry_report = run_media_migration_rule(&h.coord, "rule-empty", true)
        .await
        .expect("dry run");
    assert_eq!(dry_report.matched_count, 0);
    assert!(h
        .db
        .get_media_migration_rule("rule-empty")
        .await
        .unwrap()
        .unwrap()
        .last_run_at
        .is_none());

    let live_report = run_media_migration_rule(&h.coord, "rule-empty", false)
        .await
        .expect("live run");
    assert_eq!(live_report.matched_count, 0);
    assert!(h
        .db
        .get_media_migration_rule("rule-empty")
        .await
        .unwrap()
        .unwrap()
        .last_run_at
        .is_some());

    // execute_pending_media_migration_items with empty slice succeeds cleanly
    let empty_pending = execute_pending_media_migration_items(&h.coord, &[])
        .await
        .expect("empty pending items");
    assert_eq!(empty_pending.migrated_items, 0);

    // approve_media_migration_batch: missing batch errors; empty-match selection consumes batch
    assert!(
        approve_media_migration_batch(&h.coord, "missing-batch", None, None)
            .await
            .is_err()
    );

    let batch = PendingApprovalBatch {
        id: "batch-empty".to_string(),
        task_id: task_id.clone(),
        task_name: "Archive Batch".to_string(),
        ..Default::default()
    };
    h.db.save_pending_approval(&batch)
        .await
        .expect("save approval batch");
    let stats = approve_media_migration_batch(&h.coord, "batch-empty", None, None)
        .await
        .expect("approve empty batch");
    assert_eq!(stats.task_id, task_id);
    assert!(h
        .db
        .get_pending_approval("batch-empty")
        .await
        .unwrap()
        .is_none());
}
