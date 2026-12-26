use super::super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_full_sync_releases_drive_lock_for_dedupe_snapshot_and_emby_webhook() {
    use axum::body::Body;
    use axum::http::{header, Request, StatusCode};
    use tower::ServiceExt;

    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let webhook_target = strm_dir.join("OldMovie.strm");
    std::fs::write(&webhook_target, "/mnt/media/OldMovie.mkv").unwrap();

    let (base_url, entered, release, _barrier_srv) = spawn_barrier_http_server().await;
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();

    let mut cfg = db.load_config().unwrap();
    cfg.emby_webhook.callback_secret = "test_secret_123".into();
    cfg.emby_webhook.sync_delete_enabled = true;
    db.save_config(&cfg).await.unwrap();

    let acc = make_test_sa_account_with_token_uri("sa_full_conc", String::new());
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_full_conc".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "ConcDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    let nodes = vec![
        CloudNode {
            id: "dir_movies".into(),
            drive_id: "drv_full_conc".into(),
            parent_id: "drv_full_conc".into(),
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
            id: "file_meta_1".into(),
            drive_id: "drv_full_conc".into(),
            parent_id: "dir_movies".into(),
            name: "Movie.nfo".into(),
            mime_type: "text/xml".into(),
            is_dir: false,
            size: 128,
            md5_checksum: "abc123".into(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        },
    ];
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let task = SyncTask {
        id: "task_full_conc".into(),
        name: "FullConcTask".into(),
        enabled: true,
        drive_id: "drv_full_conc".into(),
        cloud_monitor_path: "/ConcDrive/Movies".into(),
        cloud_monitor_folder_id: "dir_movies".into(),
        local_mount_root: String::new(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 1,
        meta_download_cap: 1,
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
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: ".nfo".into(),
        enable_paired_orphan_gc: false,
        protect_subtitles_on_delete: false,
        clean_empty_folders: false,
        direct_folder_delete_fastpath: false,
        circuit_breaker_enabled: false,
        max_delete_count: 200,
        max_delete_ratio: 0.5,
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_task(&task).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 20.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let api_state = crate::api::ApiState {
        coord: coord.clone(),
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        webhook_grace: Arc::new(Mutex::new(crate::api::WebhookGraceState::default())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        allowed_local_roots: Vec::new(),
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(crate::api::LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(
            crate::api::LOGIN_VERIFY_CONCURRENCY,
        )),
        metrics_handle: crate::metrics::install_prometheus_recorder().unwrap(),
        metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
        import_root: tmp_dir.clone(),
        sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
            crate::api::SYNC_ALL_INCREMENTAL_CONCURRENCY,
        )),
        workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
            crate::api::WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
        )),
        blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(
            crate::api::BLOCKING_FS_CONCURRENCY,
        )),
        archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
            crate::api::ARCHIVE_DOWNLOAD_CONCURRENCY,
        )),
        shutdown_rx,
    };
    let app = crate::api::build_router(api_state);

    // Start full sync; wait until it blocks inside the metadata download HTTP transfer.
    let entered_wait = entered.notified();
    let coord_bg = coord.clone();
    let full_sync_handle = tokio::spawn(async move {
        coord_bg
            .run_task_full_sync_core(
                "task_full_conc",
                SyncTriggerMode::FullTree,
                false,
                false,
                DuplicateStrmPolicy::Skip,
                Some("TreeRebuildReconcile"),
                true,
                None,
            )
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), entered_wait)
        .await
        .expect("full sync must reach metadata transfer network call");

    // Dedupe-style snapshot under `drive_locks` MUST complete promptly while full sync is mid-transfer,
    //    and `strm_dir_locks` MUST be released during staged metadata downloads so unrelated/concurrent
    //    local operations are not stalled across network round trips.
    assert!(
        coord.try_lock_strm_dir(&strm_dir).is_some(),
        "strm_dir_locks must be released during full sync metadata download transfers"
    );
    let dedupe_nodes = tokio::time::timeout(Duration::from_secs(2), async {
        let lock = coord.lock_for_drive("drv_full_conc");
        let _guard = lock.lock().await;
        db.list_all_drive_nodes("drv_full_conc").await.unwrap()
    })
    .await
    .expect("dedupe snapshot must acquire drive_locks immediately during full sync transfer");
    assert_eq!(dedupe_nodes.len(), 3);

    // Emby `library.deleted` webhook MUST complete promptly and delete the confined STRM file.
    let webhook_payload = serde_json::json!({
        "Event": "library.deleted",
        "Item": {
            "Name": "OldMovie",
            "Path": webhook_target.to_string_lossy().to_string()
        }
    });
    let resp = tokio::time::timeout(
        Duration::from_secs(2),
        app.oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhook/emby?token=test_secret_123")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(webhook_payload.to_string()))
                .unwrap(),
        ),
    )
    .await
    .expect("Emby delete webhook must complete promptly during full sync")
    .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        !webhook_target.exists(),
        "Emby delete webhook must delete the confined STRM file while full sync is running"
    );

    // Release the mock HTTP server barrier so full sync finishes cleanly.
    release.notify_waiters();
    let _ = tokio::time::timeout(Duration::from_secs(5), full_sync_handle)
        .await
        .expect("full sync must complete after barrier release")
        .unwrap()
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_run_task_full_sync_cancels_promptly_while_waiting_on_maintenance_lock() {
    let tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = tmp.path().join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let db = Database::open(&tmp.path().join("maint_cancel.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let acc = make_test_sa_account("acc_mc", "proj_mc", true);
    db.upsert_account(&acc).await.unwrap();
    let drive = DriveRecord {
        drive_id: "drv_mc".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "MaintCancelDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_orig".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    let task = make_test_meta_task(&drive.drive_id, &strm_dir, tmp.path());
    db.upsert_task(&task).await.unwrap();

    // Hold drive_maintenance_locks to simulate a competing full-tree pull on the same drive.
    let maint_lock = coord.maintenance_lock_for_drive(&drive.drive_id);
    let maint_guard = maint_lock.lock_owned().await;

    // Cancel via cancel_job while refresh_cloud_tree_first waits on maintenance_lock_for_drive.
    let c1 = coord.clone();
    let task_id_1 = task.id.clone();
    let handle_1 = tokio::spawn(async move {
        c1.run_task_full_sync(&task_id_1, SyncTriggerMode::FullTree, true, false)
            .await
    });
    let job_id = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Some(job) = coord
                .list_active_jobs()
                .into_iter()
                .find(|j| j.kind == "task_sync" && j.target_id == task.id)
            {
                return job.id;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("task_sync job should register while waiting on maintenance lock");

    coord.cancel_job(&job_id).unwrap();
    let res_1 = tokio::time::timeout(Duration::from_secs(1), handle_1)
        .await
        .expect("cancelled task_sync must abort promptly while maintenance lock is held")
        .unwrap();
    assert!(
        res_1.is_err(),
        "cancelled task_sync must return cancellation error"
    );

    // Cancel via cancel_all_active_jobs on the missing-tree auto-pull branch.
    let c2 = coord.clone();
    let task_id_2 = task.id.clone();
    let handle_2 = tokio::spawn(async move {
        c2.run_task_full_sync(&task_id_2, SyncTriggerMode::FullTree, false, false)
            .await
    });
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if coord
                .list_active_jobs()
                .iter()
                .any(|j| j.kind == "task_sync" && j.target_id == task.id)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("second task_sync job should register while waiting on maintenance lock");

    assert!(coord.cancel_all_active_jobs() >= 1);
    let res_2 = tokio::time::timeout(Duration::from_secs(1), handle_2)
        .await
        .expect("cancel_all_active_jobs must abort maintenance lock wait promptly")
        .unwrap();
    assert!(res_2.is_err());

    // SQLite drive state must remain untouched after aborted waits.
    let drv_after = db.get_drive(&drive.drive_id).await.unwrap().unwrap();
    assert_eq!(drv_after.start_page_token, "tok_orig");
    assert_eq!(drv_after.total_nodes, 0);
    assert!(!coord.has_active_work());

    drop(maint_guard);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_full_sync_dry_run_skips_strm_dir_locks() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("full_dry.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_full_dry");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let acc = make_test_sa_account("acc_full_dry", "proj-dry", true);
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_full_dry".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "FullDryDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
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
                drive_id: "drv_full_dry".into(),
                parent_id: "drv_full_dry".into(),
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
                id: "vid_1".into(),
                drive_id: "drv_full_dry".into(),
                parent_id: "dir_movies".into(),
                name: "Preview.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1048576,
                md5_checksum: "md5_prev".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_full_dry", &strm_dir, &mount_dir);
    task.id = "task_full_dry".into();
    task.cloud_monitor_path = "/FullDryDrive/Movies".into();
    task.cloud_monitor_folder_id = "dir_movies".into();
    task.download_missing_meta = false;
    db.upsert_task(&task).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 20.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    // Hold `strm_dir_locks` for the task's output directory.
    let _fs_guard = coord
        .try_lock_strm_dir(&strm_dir)
        .expect("must lock strm_dir");

    let stats = tokio::time::timeout(
        Duration::from_secs(3),
        coord.run_task_full_sync("task_full_dry", SyncTriggerMode::FullTree, false, true),
    )
    .await
    .expect("full sync dry_run must complete immediately while strm_dir_locks is held")
    .unwrap();

    assert!(stats.dry_run);
    assert_eq!(stats.strm_created, 1);
    assert!(!strm_dir.join("Preview.strm").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_full_sync_retains_strm_dir_lock_when_no_deferred_meta_transfers() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("lock_retain.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm_retain");
    let mount_dir = tmp_dir.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let keep_strm = strm_dir.join("Keep.strm");
    let stale_strm = strm_dir.join("Stale.strm");
    std::fs::write(&stale_strm, "/mnt/Stale.mkv").unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let acc = make_test_sa_account("acc_retain", "proj_retain", true);
    db.upsert_account(&acc).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_retain".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "RetainDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_retain_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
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
                drive_id: "drv_retain".into(),
                parent_id: "drv_retain".into(),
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
                drive_id: "drv_retain".into(),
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
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_retain", &strm_dir, &mount_dir);
    task.id = "task_retain".into();
    task.cloud_monitor_path = "/RetainDrive/Movies".into();
    task.cloud_monitor_folder_id = "dir_movies".into();
    task.download_missing_meta = false;
    task.local_only_policy = MetaLocalOnlyPolicy::KeepLocal;
    task.circuit_breaker_enabled = false;
    db.upsert_task(&task).await.unwrap();

    // Hold drive_locks so full sync acquires strm_dir_locks first and parks at snapshot load.
    let cfg = db.load_config().unwrap();
    let drive_lock = coord.lock_for_drive("drv_retain");
    let drive_guard = drive_lock.lock_owned().await;

    let coord_sync = coord.clone();
    let task_sync = task.clone();
    let sync_handle = tokio::spawn(async move {
        coord_sync
            .run_task_full_sync_body_inner(
                task_sync,
                cfg,
                SyncTriggerMode::FullTree,
                false,
                DuplicateStrmPolicy::Skip,
                None,
                false,
                None,
                None,
                false,
                None,
            )
            .await
    });

    tokio::time::timeout(Duration::from_secs(2), async {
        while coord.try_lock_strm_dir(&strm_dir).is_some() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("full sync must acquire strm_dir_locks before waiting on drive_locks");

    // Park a competing strm_dir_locks waiter before releasing drive_locks. If full sync dropped
    // strm_dir_locks before orphan cleanup, this waiter could observe the intermediate state.
    let coord_waiter = coord.clone();
    let strm_dir_waiter = strm_dir.clone();
    let keep_strm_waiter = keep_strm.clone();
    let stale_strm_waiter = stale_strm.clone();
    let waiter_handle = tokio::spawn(async move {
        let _guard = coord_waiter
            .lock_for_strm_dir_cancellable(&strm_dir_waiter, None)
            .await
            .unwrap();
        (keep_strm_waiter.exists(), stale_strm_waiter.exists())
    });

    tokio::time::sleep(Duration::from_millis(20)).await;
    drop(drive_guard);

    let (keep_exists_on_acquire, stale_exists_on_acquire) =
        tokio::time::timeout(Duration::from_secs(5), waiter_handle)
            .await
            .expect("competing strm_dir_locks waiter must acquire lock after orphan cleanup")
            .unwrap();
    let (stats, _) = tokio::time::timeout(Duration::from_secs(5), sync_handle)
        .await
        .expect("full sync must complete")
        .unwrap()
        .unwrap();

    assert_eq!(stats.strm_created, 1);
    assert_eq!(stats.strm_deleted, 1);
    assert!(
        keep_exists_on_acquire,
        "new STRM must already exist when competing waiter acquires strm_dir_locks"
    );
    assert!(
        !stale_exists_on_acquire,
        "stale STRM must already be deleted before strm_dir_locks is released"
    );
    coord.shutdown_log_writer().await;
}
