use super::super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::time::Instant;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_pull_drive_full_tree_two_phase_concurrent_sync_applies_window_atomically_or_aborts() {
    use axum::{routing::get, routing::post, Json, Router};

    async fn run_scenario(fail_phase_1b: bool) {
        let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
        let tmp_dir = _tmp_dir_guard.path().to_path_buf();
        let db = Database::open(&tmp_dir.join("test.db")).unwrap();
        let drive_id = if fail_phase_1b {
            "drv_conc_err"
        } else {
            "drv_conc_ok"
        };
        let acc = make_test_sa_account_with_token_uri("sa_conc_pull", String::new());
        db.upsert_account(&acc).await.unwrap();
        let initial_drive = DriveRecord {
            drive_id: drive_id.into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "manual".into(),
            pull_concurrency: 1,
            pull_stream_cap: 1,
            pull_calibrated_at: None,
            drive_name: "ConcDrive".into(),
            remark: String::new(),
            is_team_drive: false,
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
        db.upsert_drive(&initial_drive).await.unwrap();
        db.replace_drive_tree(
            &initial_drive,
            &[
                CloudNode {
                    id: drive_id.into(),
                    drive_id: drive_id.into(),
                    parent_id: String::new(),
                    name: "ConcDrive".into(),
                    mime_type: "application/vnd.google-apps.folder".into(),
                    is_dir: true,
                    size: 0,
                    md5_checksum: String::new(),
                    modified_time: 0,
                    trashed: false,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                },
                CloudNode {
                    id: "existing_file".into(),
                    drive_id: drive_id.into(),
                    parent_id: drive_id.into(),
                    name: "Old.mkv".into(),
                    mime_type: "video/x-matroska".into(),
                    is_dir: false,
                    size: 2048,
                    md5_checksum: "md5old".into(),
                    modified_time: 0,
                    trashed: false,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                },
            ],
        )
        .await
        .unwrap();

        let db_for_files = db.clone();
        let drive_id_owned = drive_id.to_string();
        let drive_id_changes = drive_id.to_string();
        let app = Router::new()
            .route(
                "/token",
                post(|| async {
                    Json(serde_json::json!({
                        "access_token": "mock_access_token",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    }))
                }),
            )
            .route(
                "/changes/startPageToken",
                get(|| async { Json(serde_json::json!({ "startPageToken": "tok_100" })) }),
            )
            .route(
                "/files",
                get(move || {
                    let db_c = db_for_files.clone();
                    let did = drive_id_owned.clone();
                    async move {
                        // Simulate a concurrent incremental sync advancing `start_page_token`
                        // from `tok_100` -> `tok_150` and inserting `concurrent_file` during Phase 1a
                        db_c.upsert_node(&CloudNode {
                            id: "concurrent_file".into(),
                            drive_id: did.clone(),
                            parent_id: did.clone(),
                            name: "Concurrent.mkv".into(),
                            mime_type: "video/x-matroska".into(),
                            is_dir: false,
                            size: 4096,
                            md5_checksum: "md5conc".into(),
                            modified_time: 0,
                            trashed: false,
                            shortcut_target_id: String::new(),
                            shortcut_target_mime: String::new(),
                        })
                        .await
                        .unwrap();
                        db_c.refresh_drive_stats_and_token(&did, "tok_150")
                            .await
                            .unwrap();
                        // Full-tree listing reflects snapshot @ tok_100 (lacks `concurrent_file`).
                        Json(serde_json::json!({
                            "files": [{
                                "id": "listed_file",
                                "name": "Listed.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": [did],
                                "size": "1024",
                                "md5Checksum": "md5listed",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }]
                        }))
                    }
                }),
            )
            .route(
                "/changes",
                get(move || {
                    let did = drive_id_changes.clone();
                    async move {
                        if fail_phase_1b {
                            return (
                                axum::http::StatusCode::BAD_REQUEST,
                                Json(serde_json::json!({ "error": "simulated phase 1b failure" })),
                            );
                        }
                        (
                            axum::http::StatusCode::OK,
                            Json(serde_json::json!({
                                "newStartPageToken": "tok_160",
                                "changes": [{
                                    "fileId": "concurrent_file",
                                    "removed": false,
                                    "file": {
                                        "id": "concurrent_file",
                                        "name": "Concurrent.mkv",
                                        "mimeType": "video/x-matroska",
                                        "parents": [did],
                                        "size": "4096",
                                        "md5Checksum": "md5conc",
                                        "modifiedTime": "2026-01-01T00:01:00Z",
                                        "trashed": false
                                    }
                                }]
                            })),
                        )
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{}", addr);
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 50.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        coord
            .gdrive
            .set_test_token_uri_override(format!("{}/token", base_url));
        coord.gdrive.set_test_drive_api_base(base_url);

        let res = coord
            .pull_drive_full_tree_two_phase_with_control(
                drive_id, None, false, true, // defer_window_token = true
                false, None,
            )
            .await;
        srv.abort();

        if fail_phase_1b {
            assert!(
                res.is_err(),
                "pull must abort when concurrent sync advanced token and Phase 1b failed"
            );
            let drv = db.get_drive(drive_id).await.unwrap().unwrap();
            assert_eq!(
                drv.start_page_token, "tok_150",
                "cursor must remain at concurrent sync token tok_150"
            );
            assert!(
                db.get_node("concurrent_file").await.unwrap().is_some(),
                "concurrent_file must NOT be clobbered when Phase 1b fails"
            );
            assert!(
                db.get_node("existing_file").await.unwrap().is_some(),
                "existing gd_nodes must remain untouched on abort"
            );
        } else {
            let outcome = res
                .expect("pull must succeed when Phase 1b covers [tok_100 -> tok_160]")
                .expect("pull must return Some(outcome)");
            assert!(outcome.needs_reconcile);
            assert!(outcome.has_unresolved_delete);
            assert!(
                outcome.deferred_window_changes.is_empty(),
                "window changes must be atomically applied under drive_locks (not deferred) when concurrent sync ran"
            );
            assert!(outcome.pending_window_token.is_none());
            let drv = db.get_drive(drive_id).await.unwrap().unwrap();
            assert_eq!(drv.start_page_token, "tok_160");
            assert!(
                db.get_node("concurrent_file").await.unwrap().is_some(),
                "concurrent_file must be present in gd_nodes immediately after Phase 2"
            );
            assert!(
                db.get_node("listed_file").await.unwrap().is_some(),
                "listed_file from Phase 1a must be present in gd_nodes"
            );
        }
    }

    run_scenario(false).await;
    run_scenario(true).await;
}

#[tokio::test]
async fn test_spawn_pull_drive_full_tree_cancels_maint_lock_wait_and_rclone_sleep() {
    use axum::{
        routing::{get, post},
        Json, Router,
    };
    use std::sync::Arc;
    use std::time::Duration;

    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();

    let acc = GoogleAccount {
        id: "acc_tp".into(),
        name: "TestAcc".into(),
        email: "tp@test.local".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: false,
        created_at: Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let drive_id = "drv_tp_cancel";
    let drive = DriveRecord {
        drive_id: drive_id.into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "manual".into(),
        pull_concurrency: 1,
        pull_stream_cap: 1,
        pull_calibrated_at: None,
        drive_name: "CancelDrive".into(),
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
    db.upsert_drive(&drive).await.unwrap();

    let rclone_hit = Arc::new(tokio::sync::Notify::new());
    let rclone_hit_srv = Arc::clone(&rclone_hit);
    let rclone_app = Router::new().route(
        "/vfs/refresh",
        post(move || {
            let n = Arc::clone(&rclone_hit_srv);
            async move {
                n.notify_one();
                Json(serde_json::json!({ "result": { "": "OK" } }))
            }
        }),
    );
    let rc_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let rc_addr = rc_listener.local_addr().unwrap();
    let rc_srv = tokio::spawn(async move {
        let _ = axum::serve(rc_listener, rclone_app).await;
    });

    let drive_app = Router::new()
        .route(
            "/token",
            post(|| async {
                Json(serde_json::json!({
                    "access_token": "mock_access_token",
                    "expires_in": 3600,
                    "token_type": "Bearer"
                }))
            }),
        )
        .route(
            "/changes/startPageToken",
            get(|| async { Json(serde_json::json!({ "startPageToken": "tok_2" })) }),
        )
        .route(
            "/files",
            get(move || async move {
                Json(serde_json::json!({
                    "files": [{
                        "id": "f1",
                        "name": "Movie.mkv",
                        "mimeType": "video/x-matroska",
                        "parents": [drive_id],
                        "size": "1048576",
                        "md5Checksum": "m1",
                        "modifiedTime": "2026-01-01T00:00:00Z",
                        "trashed": false
                    }]
                }))
            }),
        )
        .route(
            "/changes",
            get(move || async move {
                Json(serde_json::json!({
                    "newStartPageToken": "tok_3",
                    "changes": [{
                        "fileId": "f2",
                        "removed": false,
                        "file": {
                            "id": "f2",
                            "name": "WindowAdd.mkv",
                            "mimeType": "video/x-matroska",
                            "parents": [drive_id],
                            "size": "2097152",
                            "md5Checksum": "m2",
                            "modifiedTime": "2026-01-01T00:01:00Z",
                            "trashed": false
                        }
                    }]
                }))
            }),
        );
    let gd_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gd_addr = gd_listener.local_addr().unwrap();
    let gd_base = format!("http://{}", gd_addr);
    let gd_srv = tokio::spawn(async move {
        let _ = axum::serve(gd_listener, drive_app).await;
    });

    let mut cfg = AppConfig::default();
    cfg.server.rclone_wait_seconds = 30;
    cfg.rclone_targets.push(RcloneTarget {
        id: "rc1".into(),
        name: "MockRclone".into(),
        enabled: true,
        host: format!("http://{}", rc_addr),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 15,
        wait_sync: true,
        regex_mappings: vec![],
        mappings: vec![],
    });
    db.save_config(&cfg).await.unwrap();

    let task = SyncTask {
        id: "task_tp_cancel".into(),
        name: "TaskTpCancel".into(),
        enabled: true,
        drive_id: drive_id.into(),
        cloud_monitor_path: "/CancelDrive".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: mount_dir.to_string_lossy().to_string(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 0,
        num_threads: 1,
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
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::LocalMount,
        meta_exts: ".nfo".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: String::new(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: false,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: false,
        max_delete_count: 50,
        max_delete_ratio: 0.3,
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_task(&task).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 50.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", gd_base));
    coord.gdrive.set_test_drive_api_base(gd_base);

    // Hold drive_maintenance_locks and verify cancelling spawned tree_pull unblocks immediately.
    let maint_guard = coord
        .maintenance_lock_for_drive(drive_id)
        .lock_owned()
        .await;
    assert!(coord.spawn_pull_drive_full_tree(drive_id).await.unwrap());
    assert!(
        !coord.spawn_pull_drive_full_tree(drive_id).await.unwrap(),
        "duplicate spawn_pull_drive_full_tree must return Ok(false)"
    );
    let job_id = coord
        .list_active_jobs()
        .into_iter()
        .find(|j| j.kind == "tree_pull" && j.target_id == drive_id)
        .expect("spawned tree_pull job must be active")
        .id;
    let cancel_t0 = Instant::now();
    coord.cancel_job(&job_id).unwrap();
    assert!(
        coord.drain_background_tasks(Duration::from_secs(2)).await,
        "cancelled tree_pull waiting on maintenance lock must drain promptly"
    );
    assert!(
        cancel_t0.elapsed() < Duration::from_secs(2),
        "maintenance lock cancellation took {:?}",
        cancel_t0.elapsed()
    );
    assert!(coord.list_active_jobs().is_empty());
    drop(maint_guard);

    // Allow tree pull to reach the 30s rclone_wait_seconds sleep and cancel it promptly.
    let mut log_rx = coord.log_tx.subscribe();
    assert!(coord.spawn_pull_drive_full_tree(drive_id).await.unwrap());
    tokio::time::timeout(Duration::from_secs(3), rclone_hit.notified())
        .await
        .expect("tree pull should reach rclone notify before sleep");
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match log_rx.recv().await {
                Ok(ev) if ev.scope == "Rclone" => break,
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                    panic!("log channel closed before Rclone barrier log was emitted")
                }
            }
        }
    })
    .await
    .expect("tree pull should emit Rclone log immediately before sleep_cancellable");
    let sleep_job_id = coord
        .list_active_jobs()
        .into_iter()
        .find(|j| j.kind == "tree_pull" && j.target_id == drive_id)
        .expect("tree_pull job should still be active during rclone_wait_seconds sleep")
        .id;
    let sleep_cancel_t0 = Instant::now();
    coord.cancel_job(&sleep_job_id).unwrap();
    assert!(
        coord.drain_background_tasks(Duration::from_secs(2)).await,
        "cancelled tree_pull during rclone_wait_seconds must drain promptly"
    );
    assert!(
        sleep_cancel_t0.elapsed() < Duration::from_secs(2),
        "rclone_wait_seconds sleep cancellation must complete well before 30s delay, took {:?}",
        sleep_cancel_t0.elapsed()
    );
    assert!(coord.list_active_jobs().is_empty());

    rc_srv.abort();
    gd_srv.abort();
    coord.shutdown_log_writer().await;
}
