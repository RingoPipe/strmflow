use super::super::*;
use crate::db::Database;
use crate::gdrive::{DriveChangeEntry, GoogleDriveHub};
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;

#[test]
fn test_apply_window_changes_to_db_handles_create_rename_and_unresolved_delete() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();

    let drive = DriveRecord {
        drive_id: "drv1".into(),
        account_id: "acc1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "pilipili2".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.blocking().upsert_drive(&drive).unwrap();
    let initial_nodes = vec![
        CloudNode {
            id: "sb".into(),
            drive_id: "drv1".into(),
            parent_id: "drv1".into(),
            name: "_strmflow_e2e_test".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "ep_old".into(),
            drive_id: "drv1".into(),
            parent_id: "sb".into(),
            name: "E01.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 100,
            md5_checksum: "m1".into(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.blocking()
        .replace_drive_tree(&drive, &initial_nodes)
        .unwrap();

    // Simulate window changes: child before new parent folder + rename + delete of already-vanished node
    let window_changes = vec![
        DriveChangeEntry {
            file_id: "new_ep".into(),
            removed_or_trashed: false,
            node: Some(CloudNode {
                id: "new_ep".into(),
                drive_id: "drv1".into(),
                parent_id: "new_dir".into(),
                name: "E13.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 200,
                md5_checksum: "m2".into(),
                modified_time: 2,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
        },
        DriveChangeEntry {
            file_id: "new_dir".into(),
            removed_or_trashed: false,
            node: Some(CloudNode {
                id: "new_dir".into(),
                drive_id: "drv1".into(),
                parent_id: "sb".into(),
                name: "NewShow".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 2,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
        },
        DriveChangeEntry {
            file_id: "ep_old".into(),
            removed_or_trashed: false,
            node: Some(CloudNode {
                id: "ep_old".into(),
                drive_id: "drv1".into(),
                parent_id: "sb".into(),
                name: "E01_2160p.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 100,
                md5_checksum: "m1".into(),
                modified_time: 3,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
        },
        DriveChangeEntry {
            file_id: "vanished_before_list".into(),
            removed_or_trashed: true,
            node: None,
        },
    ];

    let bdb = db.blocking();
    let (hints, paths, unresolved_del) = SyncCoordinator::apply_window_changes_to_db(
        &bdb,
        "drv1",
        window_changes,
        Some("tok_after_window"),
    )
    .unwrap();
    assert!(unresolved_del);
    assert_eq!(
        bdb.resolve_node_path("new_ep").unwrap().as_deref(),
        Some("/pilipili2/_strmflow_e2e_test/NewShow/E13.mkv")
    );
    assert_eq!(
        bdb.resolve_node_path("ep_old").unwrap().as_deref(),
        Some("/pilipili2/_strmflow_e2e_test/E01_2160p.mkv")
    );
    assert!(paths
        .iter()
        .any(|p| p == "/pilipili2/_strmflow_e2e_test/E01.mkv"));
    assert!(hints
        .iter()
        .any(|h| h.path == "/pilipili2/_strmflow_e2e_test/NewShow" && h.is_dir && !h.is_deleted));
}

#[test]
fn test_select_affected_tasks_for_window_changes_scopes_precisely() {
    let mk_task = |id: &str, cloud_path: &str| SyncTask {
        id: id.into(),
        name: id.into(),
        enabled: true,
        drive_id: "drv1".into(),
        cloud_monitor_path: cloud_path.into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: "/mnt".into(),
        strm_output_dir: "/strm".into(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: true,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 0,
        num_threads: 4,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Local,
        cloud_link_type: CloudLinkType::Cd2,
        cloud_base_url: String::new(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 10,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: ".nfo".into(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: false,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 200,
        max_delete_ratio: 0.15,
        last_run_at: None,
        last_status: String::new(),
    };
    let tasks = vec![
        mk_task("anime", "/pilipili2/pilipili/动漫"),
        mk_task("sandbox", "/pilipili2/_strmflow_e2e_test"),
    ];

    let affected = SyncCoordinator::select_affected_tasks_for_window_changes(
        &tasks,
        "pilipili2",
        &["/pilipili2/_strmflow_e2e_test/Show/E01.mkv".to_string()],
        false,
    );
    assert_eq!(affected.len(), 1);
    assert_eq!(affected[0].id, "sandbox");

    let affected_all =
        SyncCoordinator::select_affected_tasks_for_window_changes(&tasks, "pilipili2", &[], true);
    assert_eq!(affected_all.len(), 2);
}

#[tokio::test]
async fn test_stage_window_changes_is_read_only_and_cas_prevents_backwards_token_overwrite() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();

    let drive = DriveRecord {
        drive_id: "drv_win".into(),
        drive_name: "WinDrive".into(),
        account_id: "acc1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    let initial_nodes = vec![
        CloudNode {
            id: "dir_movies".into(),
            drive_id: "drv_win".into(),
            parent_id: "drv_win".into(),
            name: "Movies".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "file_old".into(),
            drive_id: "drv_win".into(),
            parent_id: "dir_movies".into(),
            name: "Old.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1000,
            md5_checksum: "md5old".into(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(&drive, &initial_nodes).await.unwrap();

    let deferred = vec![
        DriveChangeEntry {
            file_id: "file_new".into(),
            removed_or_trashed: false,
            node: Some(CloudNode {
                id: "file_new".into(),
                drive_id: "drv_win".into(),
                parent_id: "dir_movies".into(),
                name: "New.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 2000,
                md5_checksum: "md5new".into(),
                modified_time: 2000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
        },
        DriveChangeEntry {
            file_id: "file_old".into(),
            removed_or_trashed: true,
            node: None,
        },
    ];

    // Read-only staging must compute hints/paths WITHOUT mutating `gd_nodes` or `start_page_token`
    let (_overlay, hints, changed_paths, unresolved_del) =
        SyncCoordinator::stage_window_changes(&db.blocking(), deferred.clone()).unwrap();
    assert!(!unresolved_del);
    assert_eq!(hints.len(), 2);
    assert!(changed_paths.iter().any(|p| p.ends_with("/Movies/New.mkv")));
    assert!(changed_paths.iter().any(|p| p.ends_with("/Movies/Old.mkv")));
    assert!(db.get_node("file_new").await.unwrap().is_none());
    assert!(db.get_node("file_old").await.unwrap().is_some());
    assert_eq!(
        db.get_drive("drv_win")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_100"
    );

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    // If a concurrent incremental sync advanced cursor to `tok_200` during the unlocked gap,
    //    CAS commit must refuse to overwrite `start_page_token` backwards to `tok_150` or re-apply stale changes.
    db.refresh_drive_stats_and_token("drv_win", "tok_200")
        .await
        .unwrap();
    let applied_when_advanced = coord
        .commit_deferred_window_changes_cas_locked(
            "drv_win",
            "WinDrive",
            "tok_100",
            deferred.clone(),
            Some("tok_150"),
        )
        .await
        .unwrap();
    assert!(!applied_when_advanced);
    assert_eq!(
        db.get_drive("drv_win")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_200"
    );
    assert!(db.get_node("file_new").await.unwrap().is_none());

    // When cursor still matches `token_before`, CAS commit atomically applies `gd_nodes` + `tok_150`.
    db.refresh_drive_stats_and_token("drv_win", "tok_100")
        .await
        .unwrap();
    let applied_when_matching = coord
        .commit_deferred_window_changes_cas_locked(
            "drv_win",
            "WinDrive",
            "tok_100",
            deferred,
            Some("tok_150"),
        )
        .await
        .unwrap();
    assert!(applied_when_matching);
    assert_eq!(
        db.get_drive("drv_win")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_150"
    );
    assert!(db.get_node("file_new").await.unwrap().is_some());
    assert!(db.get_node("file_old").await.unwrap().is_none());
}

#[tokio::test]
async fn test_resolve_drive_read_pool_uses_o1_sqlite_queries_and_preserves_order() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("pool.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 100.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let mut pool_ids = Vec::new();
    for i in 0..20 {
        let acc = make_test_sa_account(
            &format!("sa_{:02}", i),
            &format!("proj_{}", i % 4),
            i != 3 && i != 11,
        );
        db.upsert_account(&acc).await.unwrap();
        pool_ids.push(acc.id);
    }
    // Include a duplicate entry to verify deduplication preserves first-seen order.
    pool_ids.push("sa_00".to_string());

    let pool = AccountPool {
        id: "pool_20".into(),
        name: "Pool 20".into(),
        description: String::new(),
        account_ids: pool_ids,
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 12,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let primary = make_test_sa_account("sa_primary", "proj_0", true);
    let drive = DriveRecord {
        drive_id: "drv_pool_20".into(),
        account_id: primary.id.clone(),
        watch_account_id: String::new(),
        pool_id: pool.id.clone(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "MediaDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };

    db.reset_query_stats();
    let (resolved, pkey, strat, conc, cd) = coord.resolve_drive_read_pool(&drive, &primary).await;
    assert_eq!(pkey, "pool_20");
    assert_eq!(strat, PoolScheduleStrategy::RoundRobin);
    assert_eq!(conc, 12);
    assert_eq!(cd, 15);
    assert_eq!(resolved.len(), 18, "2 disabled accounts must be excluded");
    let resolved_ids: Vec<&str> = resolved.iter().map(|a| a.id.as_str()).collect();
    let expected_ids: Vec<String> = (0..20)
        .filter(|&i| i != 3 && i != 11)
        .map(|i| format!("sa_{:02}", i))
        .collect();
    let expected_refs: Vec<&str> = expected_ids.iter().map(|s| s.as_str()).collect();
    assert_eq!(resolved_ids, expected_refs);

    let qstats = db.query_stats();
    assert_eq!(qstats.get_pool_calls, 1);
    assert_eq!(
        qstats.get_accounts_by_ids_calls, 1,
        "resolve_drive_read_pool must load all pool accounts in O(1) SQLite queries"
    );
    assert_eq!(
        qstats.get_account_calls, 0,
        "resolve_drive_read_pool must not loop per-account db.get_account()"
    );
    assert_eq!(qstats.get_drive_calls, 0);
    assert_eq!(qstats.list_drives_calls, 0);
}

#[test]
fn test_stage_window_changes_skips_pure_attribute_touch_and_marks_deleted_dir() {
    let tmp_dir = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp_dir.path().join("stage_attr_dir.db")).unwrap();

    let drive = DriveRecord {
        drive_id: "drv_attr".into(),
        drive_name: "AttrDrive".into(),
        account_id: "acc1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    let initial_nodes = vec![
        CloudNode {
            id: "dir_show".into(),
            drive_id: "drv_attr".into(),
            parent_id: "drv_attr".into(),
            name: "Show".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "dir_obsolete".into(),
            drive_id: "drv_attr".into(),
            parent_id: "drv_attr".into(),
            name: "Obsolete".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
        CloudNode {
            id: "file_same".into(),
            drive_id: "drv_attr".into(),
            parent_id: "dir_show".into(),
            name: "Ep01.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 4096,
            md5_checksum: "md5_same".into(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    let bdb = db.blocking();
    bdb.upsert_drive(&drive).unwrap();
    bdb.replace_drive_tree(&drive, &initial_nodes).unwrap();

    let changes = vec![
        // Pure attribute touch: only modified_time changed, path/md5/size identical.
        DriveChangeEntry {
            file_id: "file_same".into(),
            removed_or_trashed: false,
            node: Some(CloudNode {
                id: "file_same".into(),
                drive_id: "drv_attr".into(),
                parent_id: "dir_show".into(),
                name: "Ep01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 4096,
                md5_checksum: "md5_same".into(),
                modified_time: 999,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
        },
        // Deleting a known directory marks deleted_dir_ids and emits is_dir=true hint.
        DriveChangeEntry {
            file_id: "dir_obsolete".into(),
            removed_or_trashed: true,
            node: None,
        },
    ];

    let (overlay, hints, changed_paths, unresolved_del) =
        SyncCoordinator::stage_window_changes(&bdb, changes).unwrap();
    assert!(!unresolved_del);
    assert_eq!(overlay.deleted_dir_ids, vec!["dir_obsolete".to_string()]);
    assert!(overlay.deleted_file_ids.is_empty());
    assert_eq!(changed_paths, vec!["/AttrDrive/Obsolete".to_string()]);
    assert_eq!(hints.len(), 1);
    assert_eq!(hints[0].path, "/AttrDrive/Obsolete");
    assert!(hints[0].is_dir);
    assert!(hints[0].is_deleted);
}

#[test]
fn test_select_affected_tasks_supports_multiple_folder_mappings_and_non_matching_paths() {
    let mut multi_task = SyncTask {
        id: "multi".into(),
        name: "Multi".into(),
        enabled: true,
        drive_id: "drv1".into(),
        ..Default::default()
    };
    multi_task.folder_mappings = vec![
        TaskFolderMapping {
            cloud_path: "/DriveA/Movies".into(),
            cloud_folder_id: String::new(),
            local_mount_path: "/mnt/movies".into(),
            strm_sub_dir: "/strm/movies".into(),
        },
        TaskFolderMapping {
            cloud_path: "/DriveA/Series".into(),
            cloud_folder_id: String::new(),
            local_mount_path: "/mnt/series".into(),
            strm_sub_dir: "/strm/series".into(),
        },
    ];

    let matched = SyncCoordinator::select_affected_tasks_for_window_changes(
        std::slice::from_ref(&multi_task),
        "DriveA",
        &["/DriveA/Series/S01/E01.mkv".to_string()],
        false,
    );
    assert_eq!(matched.len(), 1);
    assert_eq!(matched[0].id, "multi");

    let unmatched = SyncCoordinator::select_affected_tasks_for_window_changes(
        &[multi_task],
        "DriveA",
        &["/DriveA/Music/Track01.flac".to_string()],
        false,
    );
    assert!(unmatched.is_empty());
}
