use super::super::*;
use crate::db::Database;
use crate::engine::overlay::ResolvedCloudChange;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::metadata::*;
use crate::models::*;
use chrono::Utc;

#[tokio::test]
async fn test_apply_changes_to_task_lazy_delete_guard_skips_walk_when_zero_deletes() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(strm_dir.join("ShowA")).unwrap();
    // Seed an existing STRM file
    std::fs::write(
        strm_dir.join("ShowA/Existing.strm"),
        b"/mnt/ShowA/Existing.mkv",
    )
    .unwrap();

    let db = Database::open(&tmp_dir.join("lazy.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let acc = GoogleAccount {
        id: "acc_lazy".into(),
        name: "Acc".into(),
        email: "lazy@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: String::new(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now(),
    };
    let drive = DriveRecord {
        drive_id: "drv_lazy".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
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
        total_nodes: 2,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    let mut task = SyncTask {
        id: "task_lazy".into(),
        name: "LazyTask".into(),
        enabled: true,
        drive_id: drive.drive_id.clone(),
        cloud_monitor_path: "/MediaDrive".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: "/mnt".into(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 0,
        num_threads: 0,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Local,
        cloud_link_type: CloudLinkType::Alist,
        cloud_base_url: String::new(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: false,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: String::new(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: true,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 50,
        max_delete_ratio: 0.3,
        last_run_at: None,
        last_status: String::new(),
    };
    let cfg = AppConfig::default();
    let overlay = StagedTreeOverlay::default();

    // 1) Addition-only batch (planned_strm_deletes == 0) must NOT call count_surviving_main_strms
    test_reset_count_surviving_calls_for_dir(&strm_dir);
    let add_change = ResolvedCloudChange {
        file_id: "f_new".into(),
        is_dir: false,
        old_path: None,
        new_path: Some("/MediaDrive/ShowA/NewEp.mkv".into()),
        old_name: String::new(),
        old_parent_id: String::new(),
        old_md5: String::new(),
        old_size: 0,
        new_node: Some(CloudNode {
            id: "f_new".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: "p_show".into(),
            name: "NewEp.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024 * 1024 * 100,
            md5_checksum: "abc".into(),
            modified_time: 100,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        }),
        deleted_subtree_files: 0,
    };
    let (stats, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &[add_change],
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert_eq!(stats.strm_created, 1);
    assert!(strm_dir.join("ShowA/NewEp.strm").exists());
    assert_eq!(test_count_surviving_calls_for_dir(&strm_dir), 0);

    // 2) Delete in dry_run mode must also skip count_surviving_main_strms
    let del_change = ResolvedCloudChange {
        file_id: "f_exist".into(),
        is_dir: false,
        old_path: Some("/MediaDrive/ShowA/Existing.mkv".into()),
        new_path: None,
        old_name: "Existing.mkv".into(),
        old_parent_id: String::new(),
        old_md5: String::new(),
        old_size: 100,
        new_node: None,
        deleted_subtree_files: 0,
    };
    let _ = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: std::slice::from_ref(&del_change),
                cfg: &cfg,
                mode_label: "inc",
                dry_run: true,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert_eq!(test_count_surviving_calls_for_dir(&strm_dir), 0);

    // Single-file delete under default-like limits cannot trigger circuit breaker and skips disk scan.
    let (del_stats, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: std::slice::from_ref(&del_change),
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert_eq!(del_stats.strm_deleted, 1);
    assert_eq!(test_count_surviving_calls_for_dir(&strm_dir), 0);

    // Real delete with circuit_breaker_enabled=false also skips count_surviving_main_strms.
    task.circuit_breaker_enabled = false;
    test_reset_count_surviving_calls_for_dir(&strm_dir);
    let del_new = ResolvedCloudChange {
        file_id: "f_new".into(),
        is_dir: false,
        old_path: Some("/MediaDrive/ShowA/NewEp.mkv".into()),
        new_path: None,
        old_name: "NewEp.mkv".into(),
        old_parent_id: String::new(),
        old_md5: String::new(),
        old_size: 100,
        new_node: None,
        deleted_subtree_files: 0,
    };
    let (del_stats2, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &[del_new],
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert_eq!(del_stats2.strm_deleted, 1);
    assert_eq!(test_count_surviving_calls_for_dir(&strm_dir), 0);
}

#[tokio::test]
async fn test_apply_changes_to_task_bounded_delete_guard_scans_when_threshold_reachable() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    let show_a_root = strm_dir.join("ShowA");
    let show_b_root = strm_dir.join("ShowB");
    std::fs::create_dir_all(&show_a_root).unwrap();
    std::fs::create_dir_all(&show_b_root).unwrap();

    // Seed 30 files in ShowA (more than the 21-file wipeout bound for 20 deletes)
    // and 5 files in ShowB so bounded multi-root scanning stops on ShowA.
    for i in 1..=30 {
        std::fs::write(
            show_a_root.join(format!("Ep{:02}.strm", i)),
            format!("/mnt/ShowA/Ep{:02}.mkv", i),
        )
        .unwrap();
    }
    for i in 1..=5 {
        std::fs::write(
            show_b_root.join(format!("Extra{:02}.strm", i)),
            format!("/mnt/ShowB/Extra{:02}.mkv", i),
        )
        .unwrap();
    }

    let db = Database::open(&tmp_dir.join("bounded.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let acc = GoogleAccount {
        id: "acc_bounded".into(),
        name: "Acc".into(),
        email: "bounded@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: String::new(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now(),
    };
    let drive = DriveRecord {
        drive_id: "drv_bounded".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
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
        total_nodes: 35,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    let task = SyncTask {
        id: "task_bounded".into(),
        name: "BoundedTask".into(),
        enabled: true,
        drive_id: drive.drive_id.clone(),
        cloud_monitor_path: "/MediaDrive".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: "/mnt".into(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![
            TaskFolderMapping {
                cloud_path: "/MediaDrive/ShowA".into(),
                cloud_folder_id: String::new(),
                strm_sub_dir: "ShowA".into(),
                local_mount_path: "/mnt/ShowA".into(),
            },
            TaskFolderMapping {
                cloud_path: "/MediaDrive/ShowB".into(),
                cloud_folder_id: String::new(),
                strm_sub_dir: "ShowB".into(),
                local_mount_path: "/mnt/ShowB".into(),
            },
        ],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 0,
        num_threads: 0,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Local,
        cloud_link_type: CloudLinkType::Alist,
        cloud_base_url: String::new(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: false,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: String::new(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: true,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 200,
        max_delete_ratio: 0.15,
        last_run_at: None,
        last_status: String::new(),
    };
    let cfg = AppConfig::default();
    let overlay = StagedTreeOverlay::default();

    test_reset_count_surviving_calls_for_dir(&show_a_root);
    test_reset_count_surviving_calls_for_dir(&show_b_root);

    // 20 net deletes under default limits requires Bounded(21). RootA has 30 files, so
    // the scan stops on RootA at 21 and never visits RootB; circuit breaker does not trip.
    let del_changes: Vec<ResolvedCloudChange> = (1..=20)
        .map(|i| ResolvedCloudChange {
            file_id: format!("f_ep_{}", i),
            is_dir: false,
            old_path: Some(format!("/MediaDrive/ShowA/Ep{:02}.mkv", i)),
            new_path: None,
            old_name: format!("Ep{:02}.mkv", i),
            old_parent_id: String::new(),
            old_md5: String::new(),
            old_size: 100,
            new_node: None,
            deleted_subtree_files: 0,
        })
        .collect();

    let (stats, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &del_changes,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert!(!stats.circuit_breaker_triggered);
    assert!(stats.pending_approval_id.is_none());
    assert_eq!(stats.strm_deleted, 20);
    assert_eq!(test_count_surviving_calls_for_dir(&show_a_root), 1);
    assert_eq!(test_count_surviving_calls_for_dir(&show_b_root), 0);
}
