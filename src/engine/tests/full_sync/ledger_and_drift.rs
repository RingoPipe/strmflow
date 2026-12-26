use super::super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use std::time::Duration;

#[tokio::test]
async fn test_full_sync_circuit_breaker_preserves_local_metadata_and_approval_deletes_it() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fs_meta_cb.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_dir = tmp.path().join("strm");
    let show_dir = strm_dir.join("Show");
    std::fs::create_dir_all(&show_dir).unwrap();
    let stale1 = show_dir.join("stale1.strm");
    let stale2 = show_dir.join("stale2.strm");
    let nfo = show_dir.join("stale1.nfo");
    let poster = show_dir.join("poster.jpg");
    let sub = show_dir.join("stale1.zh.srt");
    std::fs::write(&stale1, "/mnt/Show/stale1.mkv").unwrap();
    std::fs::write(&stale2, "/mnt/Show/stale2.mkv").unwrap();
    std::fs::write(&nfo, "<movie/>").unwrap();
    std::fs::write(&poster, b"poster-data").unwrap();
    std::fs::write(&sub, "1\n00:00:01,000 --> 00:00:02,000\nhi\n").unwrap();

    let acc = make_test_sa_account("acc_fs_meta_cb", "proj_fs_meta_cb", true);
    db.upsert_account(&acc).await.unwrap();
    let drive = DriveRecord {
        drive_id: "drv_fs_meta_cb".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "FsMetaCbDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 1,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[CloudNode {
            id: "root_fs_meta_cb".into(),
            drive_id: "drv_fs_meta_cb".into(),
            parent_id: "drv_fs_meta_cb".into(),
            name: "Shows".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1000,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        }],
    )
    .await
    .unwrap();

    let task = SyncTask {
        id: "task_fs_meta_cb".into(),
        name: "FsMetaCbTask".into(),
        enabled: true,
        drive_id: "drv_fs_meta_cb".into(),
        cloud_monitor_path: "/FsMetaCbDrive/Shows".into(),
        cloud_monitor_folder_id: "root_fs_meta_cb".into(),
        local_mount_root: tmp.path().to_string_lossy().to_string(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: true,
        poll_interval_seconds: 0,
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
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: false,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo;.jpg;.srt".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::DeleteLocal,
        upload_meta_whitelist: ".nfo".into(),
        enable_paired_orphan_gc: false,
        protect_subtitles_on_delete: true,
        clean_empty_folders: false,
        direct_folder_delete_fastpath: false,
        circuit_breaker_enabled: true,
        max_delete_count: 1,
        max_delete_ratio: 0.5,
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_task(&task).await.unwrap();

    let stats = coord
        .run_task_full_sync_locked(crate::engine::full_sync::FullSyncLockedReq {
            task_id: "task_fs_meta_cb",
            mode: SyncTriggerMode::FullTree,
            refresh_cloud_tree_first: false,
            dry_run: false,
            duplicate_policy: DuplicateStrmPolicy::Skip,
            mode_override: Some("TreeRebuildReconcile"),
            skip_empty_history: false,
        })
        .await
        .unwrap();

    assert!(stats.circuit_breaker_triggered);
    assert_eq!(stats.strm_deleted, 0);
    assert_eq!(stats.meta_deleted_or_gc, 0);
    assert!(stale1.exists());
    assert!(stale2.exists());
    assert!(
        nfo.exists(),
        "local .nfo must be preserved when breaker triggers"
    );
    assert!(
        poster.exists(),
        "local artwork must be preserved when breaker triggers"
    );
    assert!(
        sub.exists(),
        "local subtitle must be preserved when breaker triggers"
    );

    let batch_id = stats
        .pending_approval_id
        .expect("pending approval id must be set");
    let batch = db
        .get_pending_approval(&batch_id)
        .await
        .unwrap()
        .expect("pending approval batch must exist");
    assert_eq!(batch.delete_strm_paths.len(), 2);
    assert_eq!(batch.delete_meta_paths.len(), 3);
    assert!(batch
        .delete_meta_paths
        .contains(&nfo.to_string_lossy().to_string()));
    assert!(batch
        .delete_meta_paths
        .contains(&poster.to_string_lossy().to_string()));
    assert!(batch
        .delete_meta_paths
        .contains(&sub.to_string_lossy().to_string()));

    let approved = coord.approve_pending_batch(&batch_id).await.unwrap();
    assert_eq!(approved.strm_deleted, 2);
    assert_eq!(approved.meta_deleted_or_gc, 3);
    assert!(!stale1.exists());
    assert!(!stale2.exists());
    assert!(!nfo.exists());
    assert!(!poster.exists());
    assert!(!sub.exists());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_full_sync_and_incremental_share_sqlite_delete_ledger_budget() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("shared_budget.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let strm_dir = tmp.path().join("strm");
    let mount_dir = tmp.path().join("mount");
    let show_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    // Create 1 surviving STRM plus 16 local STRMs (10 for incremental delete, 6 for full-sync orphan cleanup)
    std::fs::write(
        show_dir.join("Keep01.strm"),
        "/mnt/SharedDrive/Movies/ShowA/Keep01.mkv",
    )
    .unwrap();
    for i in 1..=16 {
        std::fs::write(
            show_dir.join(format!("Ep{:02}.strm", i)),
            format!("/mnt/SharedDrive/Movies/ShowA/Ep{:02}.mkv", i),
        )
        .unwrap();
    }

    let acc = make_test_sa_account("acc_shared", "proj-shared", true);
    db.upsert_account(&acc).await.unwrap();
    let drive = DriveRecord {
        drive_id: "drv_shared".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "SharedDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 3,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir_movies".into(),
                drive_id: "drv_shared".into(),
                parent_id: "drv_shared".into(),
                name: "Movies".into(),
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
                id: "dir_show".into(),
                drive_id: "drv_shared".into(),
                parent_id: "dir_movies".into(),
                name: "ShowA".into(),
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
                id: "f_keep".into(),
                drive_id: "drv_shared".into(),
                parent_id: "dir_show".into(),
                name: "Keep01.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024 * 100,
                md5_checksum: "md5_keep".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_shared", &strm_dir, &mount_dir);
    task.id = "task_shared".into();
    task.cloud_monitor_path = "/SharedDrive/Movies".into();
    task.cloud_monitor_folder_id = "dir_movies".into();
    task.strm_mode = StrmMode::Local;
    task.local_mount_root = "/mnt".into();
    task.download_missing_meta = false;
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 15;
    task.max_delete_ratio = 0.99;
    db.upsert_task(&task).await.unwrap();

    // Incremental sync deletes 10 STRMs and records 10 in SQLite task_delete_events
    let inc_changes: Vec<ResolvedCloudChange> = (1..=10)
        .map(|i| ResolvedCloudChange {
            file_id: format!("ep_{}", i),
            is_dir: false,
            old_path: Some(format!("/SharedDrive/Movies/ShowA/Ep{:02}.mkv", i)),
            new_path: None,
            old_name: format!("Ep{:02}.mkv", i),
            old_parent_id: "dir_show".into(),
            old_md5: String::new(),
            old_size: 0,
            new_node: None,
            deleted_subtree_files: 0,
        })
        .collect();
    let (inc_stats, _) = coord
        .apply_changes_to_task(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &inc_changes,
                cfg: &cfg,
                mode_label: "inc",
                dry_run: false,
            },
            &StagedTreeOverlay::default(),
        )
        .await
        .unwrap();
    assert!(!inc_stats.circuit_breaker_triggered);
    assert_eq!(inc_stats.strm_deleted, 10);
    assert_eq!(coord.recent_task_delete_count(&task.id).await.unwrap(), 10);

    // Full sync encounters 6 remaining orphan STRMs; 10 + 6 = 16 > 15 must trigger full-sync breaker
    let full_stats = coord
        .run_task_full_sync(&task.id, SyncTriggerMode::FullTree, false, false)
        .await
        .unwrap();
    assert!(
        full_stats.circuit_breaker_triggered,
        "full sync orphan cleanup must combine SQLite 15-minute ledger with current orphans"
    );
    assert_eq!(full_stats.strm_deleted, 0);
    assert!(show_dir.join("Ep11.strm").exists());
    assert!(show_dir.join("Ep16.strm").exists());
    assert_eq!(coord.recent_task_delete_count(&task.id).await.unwrap(), 10);

    // Raise threshold so full sync deletes the 6 orphans and records them into the shared SQLite ledger
    task.max_delete_count = 20;
    db.upsert_task(&task).await.unwrap();
    let full_stats_ok = coord
        .run_task_full_sync(&task.id, SyncTriggerMode::FullTree, false, false)
        .await
        .unwrap();
    assert!(!full_stats_ok.circuit_breaker_triggered);
    assert_eq!(full_stats_ok.strm_deleted, 6);
    assert!(!show_dir.join("Ep11.strm").exists());
    assert_eq!(coord.recent_task_delete_count(&task.id).await.unwrap(), 16);

    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_full_sync_refreshes_expected_sets_on_token_drift_during_meta_transfer() {
    use axum::{
        extract::State,
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct DownloadBarrierState {
        dl_entered_tx: tokio::sync::watch::Sender<bool>,
        dl_release_rx: tokio::sync::watch::Receiver<bool>,
    }

    let (dl_entered_tx, mut dl_entered_rx) = tokio::sync::watch::channel(false);
    let (dl_release_tx, dl_release_rx) = tokio::sync::watch::channel(false);

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_drift", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/files/file_dl_nfo",
            get(|State(st): State<DownloadBarrierState>| async move {
                let _ = st.dl_entered_tx.send(true);
                let mut release_rx = st.dl_release_rx.clone();
                let _ = release_rx.wait_for(|&released| released).await;
                "<downloaded_nfo/>"
            }),
        )
        .with_state(DownloadBarrierState {
            dl_entered_tx,
            dl_release_rx,
        });

    struct AbortOnDrop(tokio::task::JoinHandle<()>);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let _srv = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("token_drift.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_drift");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    // Seed genuine orphans to confirm orphan cleanup still removes truly stale files.
    let stale_strm = strm_dir.join("Stale.strm");
    let stale_nfo = strm_dir.join("Stale.nfo");
    std::fs::write(&stale_strm, "/mnt/Stale.mkv").unwrap();
    std::fs::write(&stale_nfo, "<stale/>").unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let acc = make_test_sa_account_with_token_uri("acc_drift", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_drift".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "DriftDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 3,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir_movies".into(),
                drive_id: "drv_drift".into(),
                parent_id: "drv_drift".into(),
                name: "Movies".into(),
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
                id: "vid_keep".into(),
                drive_id: "drv_drift".into(),
                parent_id: "dir_movies".into(),
                name: "Keep.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024,
                md5_checksum: "md5_keep".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "file_dl_nfo".into(),
                drive_id: "drv_drift".into(),
                parent_id: "dir_movies".into(),
                name: "MovieA.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 17,
                md5_checksum: "md5_dl_a".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_drift", &strm_dir, &mount_dir);
    task.id = "task_drift".into();
    task.cloud_monitor_path = "/DriftDrive/Movies".into();
    task.cloud_monitor_folder_id = "dir_movies".into();
    task.download_missing_meta = true;
    task.local_only_policy = MetaLocalOnlyPolicy::DeleteLocal;
    task.circuit_breaker_enabled = false;
    task.num_threads = 1;
    db.upsert_task(&task).await.unwrap();

    let coord_bg = coord.clone();
    let full_handle = tokio::spawn(async move {
        coord_bg
            .run_task_full_sync("task_drift", SyncTriggerMode::FullTree, false, false)
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), dl_entered_rx.wait_for(|&v| v))
        .await
        .expect("full sync must reach deferred metadata download barrier")
        .unwrap();

    // Simulate a concurrent incremental sync committing new nodes, advancing start_page_token,
    // and writing the corresponding STRM and metadata files during the transfer lock gap.
    let new_strm = strm_dir.join("NewEp.strm");
    let new_nfo = strm_dir.join("NewEp.nfo");
    {
        let _inc_fs_guard = coord
            .lock_for_strm_dir_cancellable(&strm_dir, None)
            .await
            .expect("strm_dir_locks must be free during deferred metadata transfer");
        let drive_lock = coord.lock_for_drive("drv_drift");
        let _inc_drive_guard = drive_lock.lock().await;

        db.upsert_nodes_batch(&[
            CloudNode {
                id: "vid_inc_new".into(),
                drive_id: "drv_drift".into(),
                parent_id: "dir_movies".into(),
                name: "NewEp.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 2 * 1024 * 1024,
                md5_checksum: "md5_inc_vid".into(),
                modified_time: 200,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "meta_inc_new".into(),
                drive_id: "drv_drift".into(),
                parent_id: "dir_movies".into(),
                name: "NewEp.nfo".into(),
                mime_type: "text/xml".into(),
                is_dir: false,
                size: 16,
                md5_checksum: "md5_inc_nfo".into(),
                modified_time: 200,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ])
        .await
        .unwrap();

        let mut drifted_drive = db.get_drive("drv_drift").await.unwrap().unwrap();
        drifted_drive.start_page_token = "tok_2".into();
        drifted_drive.total_nodes = 5;
        db.upsert_drive(&drifted_drive).await.unwrap();

        std::fs::write(&new_strm, "/mnt/NewEp.mkv").unwrap();
        std::fs::write(&new_nfo, "<inc_new_nfo/>").unwrap();
    }

    let _ = dl_release_tx.send(true);
    let stats = tokio::time::timeout(Duration::from_secs(5), full_handle)
        .await
        .expect("full sync must finish after download barrier release")
        .unwrap()
        .unwrap();

    assert!(stats.errors.is_empty(), "errors: {:?}", stats.errors);
    assert_eq!(stats.meta_downloaded, 1);
    assert_eq!(stats.strm_deleted, 1);
    assert_eq!(stats.meta_deleted_or_gc, 1);
    assert!(
        new_strm.exists(),
        "concurrent incremental STRM must be preserved after token-drift refresh"
    );
    assert!(
        new_nfo.exists(),
        "concurrent incremental metadata must be preserved after token-drift refresh"
    );
    assert!(strm_dir.join("Keep.strm").exists());
    assert!(strm_dir.join("MovieA.nfo").exists());
    assert!(!stale_strm.exists(), "genuine stale STRM must be deleted");
    assert!(
        !stale_nfo.exists(),
        "genuine local-only metadata must be deleted"
    );
    coord.shutdown_log_writer().await;
}
