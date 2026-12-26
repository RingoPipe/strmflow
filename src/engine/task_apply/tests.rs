use super::super::full_sync::StagedMetaDownloadBatch;
use super::super::overlay::{IncrementalApplySnapshot, ResolvedCloudChange};
use super::super::SyncCoordinator;
use super::deletes::run_blocking_local_deletes;
use super::state::{LocalDeleteConfig, PendingStrmDelete};
use super::strm_stage::record_strm_write_outcome;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use crate::strm::StrmWriteOutcome;
use std::collections::HashSet;
use tempfile::TempDir;

#[tokio::test]
async fn test_probe_prunes_already_deleted_strms_before_circuit_breaker_on_retry() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("probe_cb.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 5.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_root = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_root).unwrap();
    // Only one of the two planned STRM deletes still exists on disk; the other was already
    // deleted before a deferred retry.
    let existing_strm = strm_root.join("StillHere.strm");
    std::fs::write(&existing_strm, "/mnt/Movies/StillHere.mkv").unwrap();
    // Keep enough surviving STRMs so max_delete_ratio does not trip for 1 delete.
    for i in 0..10 {
        std::fs::write(strm_root.join(format!("Keep{}.strm", i)), "x").unwrap();
    }

    let drive = DriveRecord {
        drive_id: "drv_probe".into(),
        account_id: "acc_probe".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "Movies".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    let task = SyncTask {
        id: "task_probe_cb".into(),
        name: "ProbeCB".into(),
        enabled: true,
        drive_id: drive.drive_id.clone(),
        cloud_monitor_path: "/Movies".into(),
        cloud_monitor_folder_id: drive.drive_id.clone(),
        local_mount_root: String::new(),
        strm_output_dir: strm_root.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 24,
        num_threads: 2,
        meta_download_cap: 2,
        meta_upload_streams: 1,
        meta_upload_cap: 1,
        strm_mode: StrmMode::Cloud,
        cloud_link_type: CloudLinkType::Custom,
        cloud_base_url: "https://example.com".into(),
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
        enable_paired_orphan_gc: false,
        protect_subtitles_on_delete: false,
        clean_empty_folders: false,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        // Threshold is 2: without probing first, 2 deleted cloud nodes would falsely trip
        // the circuit breaker even though only 1 STRM remains on disk.
        max_delete_count: 2,
        max_delete_ratio: 0.99,
        last_run_at: None,
        last_status: String::new(),
    };

    let changes = vec![
        ResolvedCloudChange {
            file_id: "f_gone_removed".into(),
            is_dir: false,
            old_path: Some("/Movies/AlreadyGone.mkv".into()),
            new_path: None,
            old_parent_id: "drv_probe".into(),
            old_name: "AlreadyGone.mkv".into(),
            old_md5: String::new(),
            old_size: 1024,
            new_node: None,
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "f_gone_moved".into(),
            is_dir: false,
            old_path: Some("/Movies/AlreadyMovedGone.mkv".into()),
            new_path: Some("/Movies/RenamedTarget.mkv".into()),
            old_parent_id: "drv_probe".into(),
            old_name: "AlreadyMovedGone.mkv".into(),
            old_md5: String::new(),
            old_size: 1024,
            new_node: Some(CloudNode {
                id: "f_gone_moved".into(),
                drive_id: "drv_probe".into(),
                parent_id: "drv_probe".into(),
                name: "RenamedTarget.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024,
                md5_checksum: String::new(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }),
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "f_here".into(),
            is_dir: false,
            old_path: Some("/Movies/StillHere.mkv".into()),
            new_path: None,
            old_parent_id: "drv_probe".into(),
            old_name: "StillHere.mkv".into(),
            old_md5: String::new(),
            old_size: 1024,
            new_node: None,
            deleted_subtree_files: 0,
        },
    ];
    let snapshot = IncrementalApplySnapshot::default();

    let planned = coord
        .plan_task_local_changes_snapshot(
            &task,
            &drive,
            &changes,
            &snapshot,
            "ManualIncremental",
            false,
        )
        .await
        .unwrap();

    assert!(
        !planned.stats.circuit_breaker_triggered,
        "already-deleted local STRMs (removed or moved) must not count toward delete circuit breaker"
    );
    assert!(planned.deferred_pending_approval.is_none());
    assert_eq!(
        planned.plan.pending_strm_deletes.len(),
        1,
        "only the existing local STRM must remain in pending_strm_deletes"
    );
    assert_eq!(
        planned.plan.pending_strm_deletes[0].local_path,
        existing_strm
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_unprobeable_and_permission_denied_strms_do_not_bypass_circuit_breaker() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("probe_eacces_cb.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 5.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_root = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_root).unwrap();
    let normal_strm = strm_root.join("Normal.strm");
    std::fs::write(&normal_strm, "/mnt/Movies/Normal.mkv").unwrap();
    // Directory at a .strm path fails probe_deletable_file with IsADirectory on all platforms.
    let dir_obstruction_strm = strm_root.join("DirBlocked.strm");
    std::fs::create_dir_all(&dir_obstruction_strm).unwrap();

    #[cfg(unix)]
    let (locked_dir, locked_strm) = {
        use std::os::unix::fs::PermissionsExt;
        let dir = strm_root.join("Locked");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Denied.strm");
        std::fs::write(&file, "/mnt/Movies/Locked/Denied.mkv").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        (dir, file)
    };

    for i in 0..10 {
        std::fs::write(strm_root.join(format!("Keep{}.strm", i)), "x").unwrap();
    }

    let drive = DriveRecord {
        drive_id: "drv_eacces".into(),
        account_id: "acc_eacces".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "Movies".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut expected_count = 2usize;
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut changes = vec![
        ResolvedCloudChange {
            file_id: "f_norm".into(),
            is_dir: false,
            old_path: Some("/Movies/Normal.mkv".into()),
            new_path: None,
            old_parent_id: "drv_eacces".into(),
            old_name: "Normal.mkv".into(),
            old_md5: String::new(),
            old_size: 1024,
            new_node: None,
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "f_dir".into(),
            is_dir: false,
            old_path: Some("/Movies/DirBlocked.mkv".into()),
            new_path: None,
            old_parent_id: "drv_eacces".into(),
            old_name: "DirBlocked.mkv".into(),
            old_md5: String::new(),
            old_size: 1024,
            new_node: None,
            deleted_subtree_files: 0,
        },
    ];
    #[cfg(unix)]
    {
        expected_count += 1;
        changes.push(ResolvedCloudChange {
            file_id: "f_denied".into(),
            is_dir: false,
            old_path: Some("/Movies/Locked/Denied.mkv".into()),
            new_path: None,
            old_parent_id: "drv_eacces".into(),
            old_name: "Denied.mkv".into(),
            old_md5: String::new(),
            old_size: 1024,
            new_node: None,
            deleted_subtree_files: 0,
        });
    }

    let task = SyncTask {
        id: "task_eacces_cb".into(),
        name: "EaccesCB".into(),
        enabled: true,
        drive_id: drive.drive_id.clone(),
        cloud_monitor_path: "/Movies".into(),
        cloud_monitor_folder_id: drive.drive_id.clone(),
        local_mount_root: String::new(),
        strm_output_dir: strm_root.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 24,
        num_threads: 2,
        meta_download_cap: 2,
        meta_upload_streams: 1,
        meta_upload_cap: 1,
        strm_mode: StrmMode::Cloud,
        cloud_link_type: CloudLinkType::Custom,
        cloud_base_url: "https://example.com".into(),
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
        enable_paired_orphan_gc: false,
        protect_subtitles_on_delete: false,
        clean_empty_folders: false,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        // Threshold is expected_count - 1 (breaker triggers on > max_delete_count): dropping
        // any PermissionDenied / IsADirectory entry before circuit-breaker evaluation would
        // shrink the count to <= max_delete_count and bypass the breaker.
        max_delete_count: expected_count - 1,
        max_delete_ratio: 0.99,
        last_run_at: None,
        last_status: String::new(),
    };

    let snapshot = IncrementalApplySnapshot::default();
    let planned = coord
        .plan_task_local_changes_snapshot(
            &task,
            &drive,
            &changes,
            &snapshot,
            "ManualIncremental",
            false,
        )
        .await
        .unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&locked_dir, std::fs::Permissions::from_mode(0o755));
        let _ = std::fs::set_permissions(&locked_strm, std::fs::Permissions::from_mode(0o644));
    }

    assert!(
        planned.stats.circuit_breaker_triggered,
        "PermissionDenied and unprobeable paths must still count toward delete circuit breaker"
    );
    assert!(
        planned.stats.errors.is_empty(),
        "probe_pending_file_deletes must not run or pollute stats.errors when circuit breaker triggers: {:?}",
        planned.stats.errors
    );
    let batch = planned
        .deferred_pending_approval
        .expect("circuit breaker must produce a PendingApprovalBatch");
    assert_eq!(batch.delete_strm_paths.len(), expected_count);
    assert!(batch
        .delete_strm_paths
        .contains(&normal_strm.to_string_lossy().to_string()));
    assert!(batch
        .delete_strm_paths
        .contains(&dir_obstruction_strm.to_string_lossy().to_string()));
    #[cfg(unix)]
    assert!(batch
        .delete_strm_paths
        .contains(&locked_strm.to_string_lossy().to_string()));

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_deferred_skip_local_deletes_cleans_up_staged_meta_downloads() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("defer_stage_cleanup.db")).unwrap();
    let cfg = db.load_config().unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 5.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_root = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_root).unwrap();
    let old_strm = strm_root.join("Old.strm");
    std::fs::write(&old_strm, "old").unwrap();

    let stage_dir = strm_root.join(".stage_test_cleanup");
    std::fs::create_dir_all(&stage_dir).unwrap();
    let staged_file = stage_dir.join("0.tmp");
    std::fs::write(&staged_file, "<movie/>").unwrap();
    let target_meta = strm_root.join("New.nfo");

    let drive = DriveRecord {
        drive_id: "drv_stage".into(),
        account_id: "acc_stage".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "Movies".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    let task = SyncTask {
        id: "task_stage".into(),
        name: "StageCleanup".into(),
        enabled: true,
        drive_id: drive.drive_id.clone(),
        cloud_monitor_path: "/Movies".into(),
        cloud_monitor_folder_id: drive.drive_id.clone(),
        local_mount_root: String::new(),
        strm_output_dir: strm_root.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 24,
        num_threads: 2,
        meta_download_cap: 2,
        meta_upload_streams: 1,
        meta_upload_cap: 1,
        strm_mode: StrmMode::Cloud,
        cloud_link_type: CloudLinkType::Custom,
        cloud_base_url: "https://example.com".into(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 0,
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
        upload_meta_whitelist: String::new(),
        enable_paired_orphan_gc: false,
        protect_subtitles_on_delete: false,
        clean_empty_folders: false,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: false,
        max_delete_count: 10,
        max_delete_ratio: 0.99,
        last_run_at: None,
        last_status: String::new(),
    };

    let changes = vec![ResolvedCloudChange {
        file_id: "f_old".into(),
        is_dir: false,
        old_path: Some("/Movies/Old.mkv".into()),
        new_path: None,
        old_parent_id: "drv_stage".into(),
        old_name: "Old.mkv".into(),
        old_md5: String::new(),
        old_size: 1024,
        new_node: None,
        deleted_subtree_files: 0,
    }];
    let mut planned = coord
        .plan_task_local_changes_snapshot(
            &task,
            &drive,
            &changes,
            &IncrementalApplySnapshot::default(),
            "ManualIncremental",
            false,
        )
        .await
        .unwrap();
    assert!(
        !planned.strms_applied_pre_commit,
        "pending delete must defer STRM creates"
    );
    planned.staged_meta_downloads = Some(StagedMetaDownloadBatch::new_for_test(
        stage_dir.clone(),
        vec![(
            0,
            staged_file,
            target_meta.clone(),
            "New.nfo".into(),
            DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "metadata".into(),
                is_dir: false,
                cloud_rel_path: "/Movies/New.nfo".into(),
                local_path: target_meta.to_string_lossy().to_string(),
                file_size: 8,
            },
        )],
    ));

    let (stats, _pd, actual_net_deletes, _telemetry) = coord
        .apply_committed_task_local_changes(&task, &drive, &cfg, false, true, planned)
        .await
        .unwrap();

    assert_eq!(actual_net_deletes, 0);
    assert_eq!(stats.meta_downloaded, 0);
    assert!(old_strm.exists(), "deferred skip must keep old STRM");
    assert!(
        !target_meta.exists(),
        "deferred skip with pending deletes must not move staged metadata into place"
    );
    assert!(
        !stage_dir.exists(),
        "deferred skip must clean up temp staging directory"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_execute_local_deletes_and_strm_update_enforce_max_sample_actions() {
    let tmp = tempfile::TempDir::new().unwrap();
    let strm_root = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_root).unwrap();

    let total = crate::engine::MAX_SAMPLE_ACTIONS + 25;
    let mut pending_strm_deletes = Vec::with_capacity(total);
    for idx in 0..total {
        let p = strm_root.join(format!("ep_{idx:03}.strm"));
        std::fs::write(&p, "http://example/video.mkv").unwrap();
        pending_strm_deletes.push(PendingStrmDelete {
            local_path: p,
            rel_label: format!("Show/ep_{idx:03}.strm"),
            mapping_strm_root: strm_root.clone(),
            cloud_full_path: format!("/Shows/Show/ep_{idx:03}.mkv"),
        });
    }

    let outcome = run_blocking_local_deletes(
        Vec::new(),
        pending_strm_deletes,
        Vec::new(),
        LocalDeleteConfig {
            meta_exts: HashSet::new(),
            protect_subs: false,
            direct_fastpath: false,
            enable_gc: false,
            clean_empty: false,
            dry_run: false,
        },
    )
    .await
    .unwrap();

    assert_eq!(outcome.strm_deleted, total);
    assert_eq!(
        outcome.sample_actions.len(),
        crate::engine::MAX_SAMPLE_ACTIONS
    );
    assert!(outcome
        .sample_actions
        .iter()
        .all(|line| line.starts_with("[-STRM] ")));

    let mut stats = SyncExecutionStats::default();
    let mut candidate_events = Vec::new();
    for idx in 0..total {
        record_strm_write_outcome(
            StrmWriteOutcome::Updated,
            format!("/Movies/Movie_{idx:03}.mkv"),
            format!("Movies/Movie_{idx:03}.strm"),
            strm_root.join(format!("Movie_{idx:03}.strm")),
            1024,
            &mut stats,
            &mut candidate_events,
        );
    }
    assert_eq!(stats.strm_updated, total);
    assert_eq!(
        stats.sample_actions.len(),
        crate::engine::MAX_SAMPLE_ACTIONS
    );
    assert_eq!(stats.sample_actions[0], "[~STRM] Movies/Movie_000.strm");
}
