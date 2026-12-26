use super::super::*;
use super::*;
use crate::db::Database;
use crate::engine::overlay::ResolvedCloudChange;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;

#[tokio::test]
async fn test_apply_changes_to_task_overlapping_roots_count_existing_strms_once() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let strm_dir = tmp_dir.path().join("strm");
    let show_a_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_a_dir).unwrap();
    for i in 1..=25 {
        std::fs::write(
            show_a_dir.join(format!("Ep{:02}.strm", i)),
            format!("/mnt/ShowA/Ep{:02}.mkv", i),
        )
        .unwrap();
    }

    let db = Database::open(&tmp_dir.path().join("overlap.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let (acc, drive, mut task) = make_hardening_test_fixture("overlap", &strm_dir);
    task.folder_mappings = vec![
        TaskFolderMapping {
            cloud_path: "/MediaDrive/ShowA".into(),
            cloud_folder_id: String::new(),
            strm_sub_dir: "ShowA".into(),
            local_mount_path: String::new(),
        },
        TaskFolderMapping {
            cloud_path: "/MediaDrive/ShowB".into(),
            cloud_folder_id: String::new(),
            strm_sub_dir: String::new(),
            local_mount_path: String::new(),
        },
    ];
    let cfg = AppConfig::default();
    let overlay = StagedTreeOverlay::default();

    let changes: Vec<ResolvedCloudChange> = (1..=25)
        .map(|i| ResolvedCloudChange {
            file_id: format!("f_ov_{}", i),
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
                changes: &changes,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert!(
        stats.circuit_breaker_triggered,
        "overlapping parent/child strm roots must not double-count existing files and bypass wipeout guard"
    );
    assert_eq!(stats.strm_deleted, 0);
    assert!(show_a_dir.join("Ep01.strm").exists());
    assert!(show_a_dir.join("Ep25.strm").exists());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_apply_changes_to_task_excluded_and_bdmv_creates_do_not_offset_deletes() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let strm_dir = tmp_dir.path().join("strm");
    let show_a_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_a_dir).unwrap();
    for i in 1..=25 {
        std::fs::write(
            show_a_dir.join(format!("Ep{:02}.strm", i)),
            format!("/mnt/ShowA/Ep{:02}.mkv", i),
        )
        .unwrap();
    }

    let db = Database::open(&tmp_dir.path().join("offset.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let (acc, drive, mut task) = make_hardening_test_fixture("offset", &strm_dir);
    task.exclude_keywords = "sample;trailer".into();
    task.skip_bdmv_fragments = true;
    let cfg = AppConfig::default();
    let overlay = StagedTreeOverlay::default();

    let mut changes: Vec<ResolvedCloudChange> = (1..=25)
        .map(|i| ResolvedCloudChange {
            file_id: format!("f_del_{}", i),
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

    // Add excluded-keyword and BDMV fragment candidates that cannot produce STRM files.
    for i in 1..=10 {
        let name = format!("sample_{:02}.mkv", i);
        changes.push(ResolvedCloudChange {
            file_id: format!("f_ex_{}", i),
            is_dir: false,
            old_path: None,
            new_path: Some(format!("/MediaDrive/ShowA/{}", name)),
            old_name: String::new(),
            old_parent_id: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(CloudNode {
                id: format!("f_ex_{}", i),
                drive_id: drive.drive_id.clone(),
                parent_id: "p_show".into(),
                name,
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
        });
    }
    for i in 1..=10 {
        let name = format!("{:05}.m2ts", i);
        changes.push(ResolvedCloudChange {
            file_id: format!("f_bdmv_{}", i),
            is_dir: false,
            old_path: None,
            new_path: Some(format!("/MediaDrive/ShowA/BDMV/STREAM/{}", name)),
            old_name: String::new(),
            old_parent_id: String::new(),
            old_md5: String::new(),
            old_size: 0,
            new_node: Some(CloudNode {
                id: format!("f_bdmv_{}", i),
                drive_id: drive.drive_id.clone(),
                parent_id: "p_stream".into(),
                name,
                mime_type: "video/mp2t".into(),
                is_dir: false,
                size: 1024 * 1024 * 100,
                md5_checksum: "def".into(),
                modified_time: 100,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            }),
            deleted_subtree_files: 0,
        });
    }

    let (stats, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &changes,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert!(
        stats.circuit_breaker_triggered,
        "excluded keyword and BDMV fragment create candidates must not offset planned deletes"
    );
    assert_eq!(stats.strm_deleted, 0);
    assert!(show_a_dir.join("Ep01.strm").exists());
    assert!(show_a_dir.join("Ep25.strm").exists());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_apply_changes_to_task_rolling_delete_window_catches_drip_deletions() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let strm_dir = tmp_dir.path().join("strm");
    let show_a_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_a_dir).unwrap();
    for i in 1..=25 {
        std::fs::write(
            show_a_dir.join(format!("Ep{:02}.strm", i)),
            format!("/mnt/ShowA/Ep{:02}.mkv", i),
        )
        .unwrap();
    }

    let db = Database::open(&tmp_dir.path().join("drip.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let (acc, drive, mut task) = make_hardening_test_fixture("drip", &strm_dir);
    task.max_delete_count = 15;
    let cfg = AppConfig::default();
    let overlay = StagedTreeOverlay::default();

    let mk_del = |i: usize| ResolvedCloudChange {
        file_id: format!("f_drip_{}", i),
        is_dir: false,
        old_path: Some(format!("/MediaDrive/ShowA/Ep{:02}.mkv", i)),
        new_path: None,
        old_name: format!("Ep{:02}.mkv", i),
        old_parent_id: String::new(),
        old_md5: String::new(),
        old_size: 100,
        new_node: None,
        deleted_subtree_files: 0,
    };

    let first_batch: Vec<ResolvedCloudChange> = (1..=10).map(mk_del).collect();

    // Dry run must neither delete files nor record deletes into the rolling window.
    let (dry_stats, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &first_batch,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: true,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert!(!dry_stats.circuit_breaker_triggered);
    assert_eq!(coord.recent_task_delete_count(&task.id).await.unwrap(), 0);
    assert!(show_a_dir.join("Ep01.strm").exists());

    // First real batch of 10 deletes succeeds and is recorded in the rolling window.
    let (batch1_stats, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &first_batch,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert!(!batch1_stats.circuit_breaker_triggered);
    assert_eq!(batch1_stats.strm_deleted, 10);
    assert_eq!(coord.recent_task_delete_count(&task.id).await.unwrap(), 10);

    // Addition-only batch has zero net deletes and must not trip the rolling window.
    let add_only = ResolvedCloudChange {
        file_id: "f_extra".into(),
        is_dir: false,
        old_path: None,
        new_path: Some("/MediaDrive/ShowA/Extra.mkv".into()),
        old_name: String::new(),
        old_parent_id: String::new(),
        old_md5: String::new(),
        old_size: 0,
        new_node: Some(CloudNode {
            id: "f_extra".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: "p_show".into(),
            name: "Extra.mkv".into(),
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
    let (add_stats, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &[add_only],
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert!(!add_stats.circuit_breaker_triggered);
    assert_eq!(add_stats.strm_created, 1);

    // Rename-only batch has zero net deletes and must not trigger or add to the rolling window.
    let rename_batch = vec![ResolvedCloudChange {
        file_id: "f_extra".into(),
        is_dir: false,
        old_path: Some("/MediaDrive/ShowA/Extra.mkv".into()),
        new_path: Some("/MediaDrive/ShowA/ExtraRenamed.mkv".into()),
        old_name: "Extra.mkv".into(),
        old_parent_id: "p_show".into(),
        old_md5: "abc".into(),
        old_size: 1024 * 1024 * 100,
        new_node: Some(CloudNode {
            id: "f_extra".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: "p_show".into(),
            name: "ExtraRenamed.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024 * 1024 * 100,
            md5_checksum: "abc".into(),
            modified_time: 101,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        }),
        deleted_subtree_files: 0,
    }];
    let (rename_stats, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &rename_batch,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert!(!rename_stats.circuit_breaker_triggered);
    assert_eq!(coord.recent_task_delete_count(&task.id).await.unwrap(), 10);

    // Second real delete batch of 6 brings the 15-minute window to 16 (> max_delete_count 15).
    let second_batch: Vec<ResolvedCloudChange> = (11..=16).map(mk_del).collect();
    let (batch2_stats, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &second_batch,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert!(
        batch2_stats.circuit_breaker_triggered,
        "cumulative drip deletions within 15 minutes must trigger circuit breaker"
    );
    assert_eq!(batch2_stats.strm_deleted, 0);
    assert!(show_a_dir.join("Ep11.strm").exists());
    assert!(show_a_dir.join("Ep16.strm").exists());
    assert_eq!(
        coord.recent_task_delete_count(&task.id).await.unwrap(),
        10,
        "blocked delete batch must not be recorded in the rolling window"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_incremental_circuit_breaker_defers_deleted_and_moved_metadata() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("inc_meta_guard.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_root = tmp.path().join("strm");
    let show_dir = strm_root.join("Show");
    std::fs::create_dir_all(&show_dir).unwrap();

    let ep1_strm = show_dir.join("Ep01.strm");
    let ep2_strm = show_dir.join("Ep02.strm");
    let del_nfo = show_dir.join("Ep01.nfo");
    let moved_jpg = show_dir.join("poster.jpg");
    std::fs::write(&ep1_strm, "/mnt/Show/Ep01.mkv").unwrap();
    std::fs::write(&ep2_strm, "/mnt/Show/Ep02.mkv").unwrap();
    std::fs::write(&del_nfo, "<episodedetails/>").unwrap();
    std::fs::write(&moved_jpg, b"jpg-bytes").unwrap();

    let drive = DriveRecord {
        drive_id: "drv_meta_cb".into(),
        account_id: "acc_meta_cb".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "MetaCbDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[CloudNode {
            id: "root_meta_cb".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: drive.drive_id.clone(),
            name: "Shows".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1_700_000_000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }],
    )
    .await
    .unwrap();
    db.refresh_drive_stats_and_token(&drive.drive_id, "100")
        .await
        .unwrap();
    let acc = make_test_sa_account("acc_meta_cb", "proj_meta_cb", true);
    let mut task = make_test_meta_task(&drive.drive_id, &strm_root, tmp.path());
    task.id = "task_inc_meta_cb".into();
    task.name = "IncMetaCb".into();
    task.cloud_monitor_path = "/MetaCbDrive/Shows".into();
    task.cloud_monitor_folder_id = "root_meta_cb".into();
    task.download_missing_meta = false;
    task.meta_exts = ".nfo;.jpg;.srt".into();
    task.conflict_policy = MetaConflictPolicy::KeepLocal;
    task.local_only_policy = MetaLocalOnlyPolicy::DeleteLocal;
    task.enable_paired_orphan_gc = false;
    task.clean_empty_folders = false;
    task.direct_folder_delete_fastpath = false;
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 1;
    task.max_delete_ratio = 0.5;
    db.upsert_task(&task).await.unwrap();

    let changes = vec![
        ResolvedCloudChange {
            file_id: "f_ep1".into(),
            is_dir: false,
            old_path: Some("/MetaCbDrive/Shows/Show/Ep01.mkv".into()),
            new_path: None,
            old_parent_id: "p_show".into(),
            old_name: "Ep01.mkv".into(),
            old_md5: String::new(),
            old_size: 100,
            new_node: None,
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "f_ep2".into(),
            is_dir: false,
            old_path: Some("/MetaCbDrive/Shows/Show/Ep02.mkv".into()),
            new_path: None,
            old_parent_id: "p_show".into(),
            old_name: "Ep02.mkv".into(),
            old_md5: String::new(),
            old_size: 100,
            new_node: None,
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "f_nfo".into(),
            is_dir: false,
            old_path: Some("/MetaCbDrive/Shows/Show/Ep01.nfo".into()),
            new_path: None,
            old_parent_id: "p_show".into(),
            old_name: "Ep01.nfo".into(),
            old_md5: String::new(),
            old_size: 16,
            new_node: None,
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "f_jpg".into(),
            is_dir: false,
            old_path: Some("/MetaCbDrive/Shows/Show/poster.jpg".into()),
            new_path: Some("/MetaCbDrive/Shows/Show/poster_renamed.jpg".into()),
            old_parent_id: "p_show".into(),
            old_name: "poster.jpg".into(),
            old_md5: String::new(),
            old_size: 9,
            new_node: None,
            deleted_subtree_files: 0,
        },
    ];

    let overlay = StagedTreeOverlay::default();
    let (stats, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &changes,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();

    assert!(stats.circuit_breaker_triggered);
    assert_eq!(stats.strm_deleted, 0);
    assert_eq!(stats.meta_deleted_or_gc, 0);
    assert!(ep1_strm.exists());
    assert!(ep2_strm.exists());
    assert!(
        del_nfo.exists(),
        "deleted cloud metadata must remain on disk when circuit breaker triggers"
    );
    assert!(
        moved_jpg.exists(),
        "moved cloud metadata old location must remain on disk when circuit breaker triggers"
    );

    let batch_id = stats
        .pending_approval_id
        .expect("pending approval batch id must be recorded");
    let batch = db
        .get_pending_approval(&batch_id)
        .await
        .unwrap()
        .expect("pending approval batch must be persisted");
    assert_eq!(batch.delete_strm_paths.len(), 2);
    assert!(batch
        .delete_meta_paths
        .contains(&del_nfo.to_string_lossy().to_string()));
    assert!(batch
        .delete_meta_paths
        .contains(&moved_jpg.to_string_lossy().to_string()));

    let approved = coord.approve_pending_batch(&batch_id).await.unwrap();
    assert_eq!(approved.strm_deleted, 2);
    assert_eq!(approved.meta_deleted_or_gc, 2);
    assert!(!ep1_strm.exists());
    assert!(!ep2_strm.exists());
    assert!(!del_nfo.exists());
    assert!(!moved_jpg.exists());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_circuit_breaker_trip_and_subsequent_recovery_on_safe_batch() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let strm_dir = tmp_dir.path().join("strm");
    let show_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    for i in 1..=6 {
        std::fs::write(
            show_dir.join(format!("Ep{:02}.strm", i)),
            format!("/mnt/ShowA/Ep{:02}.mkv", i),
        )
        .unwrap();
    }

    let db = Database::open(&tmp_dir.path().join("cb_trip_recover.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let (acc, drive, mut task) = make_hardening_test_fixture("cb_recover", &strm_dir);
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 2;
    task.max_delete_ratio = 0.90;
    db.upsert_task(&task).await.unwrap();

    let cfg = AppConfig::default();
    let overlay = StagedTreeOverlay::default();

    // First batch deletes 3 files (> max_delete_count=2): must trip breaker and leave files intact.
    let trip_changes: Vec<ResolvedCloudChange> = (1..=3)
        .map(|i| ResolvedCloudChange {
            file_id: format!("f_trip_{}", i),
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

    let (trip_stats, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &trip_changes,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert!(trip_stats.circuit_breaker_triggered);
    assert_eq!(trip_stats.strm_deleted, 0);
    assert!(trip_stats.pending_approval_id.is_some());
    assert!(show_dir.join("Ep01.strm").exists());
    assert!(show_dir.join("Ep02.strm").exists());
    assert!(show_dir.join("Ep03.strm").exists());

    // Subsequent safe batch deletes only 1 file (<= max_delete_count=2): must recover and apply.
    let safe_changes = vec![ResolvedCloudChange {
        file_id: "f_safe_6".into(),
        is_dir: false,
        old_path: Some("/MediaDrive/ShowA/Ep06.mkv".into()),
        new_path: None,
        old_name: "Ep06.mkv".into(),
        old_parent_id: String::new(),
        old_md5: String::new(),
        old_size: 100,
        new_node: None,
        deleted_subtree_files: 0,
    }];

    let (recover_stats, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &safe_changes,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &overlay,
        )
        .await
        .unwrap();
    assert!(!recover_stats.circuit_breaker_triggered);
    assert_eq!(recover_stats.strm_deleted, 1);
    assert!(!show_dir.join("Ep06.strm").exists());
    assert!(show_dir.join("Ep01.strm").exists());

    coord.shutdown_log_writer().await;
}
