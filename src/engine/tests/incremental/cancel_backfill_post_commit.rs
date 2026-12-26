use super::super::*;
use super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[tokio::test]
async fn test_incremental_cancel_stops_backfill_rclone_barrier_and_meta_downloads_without_advancing_token(
) {
    use axum::{
        extract::Path as AxumPath,
        routing::{get, post},
        Json, Router,
    };

    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    let mount_dir = tmp_dir.join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();
    let db = Database::open(&tmp_dir.join("inc_cancel.db")).unwrap();

    let acc = GoogleAccount {
        id: "acc_inc_c".into(),
        name: "IncCancelAcc".into(),
        email: "incc@test.local".into(),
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

    let make_drive = |id: &str, name: &str| DriveRecord {
        drive_id: id.into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: name.into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_init".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&make_drive("drv_bf", "BfDrive"))
        .await
        .unwrap();
    db.upsert_drive(&make_drive("drv_rc", "RcDrive"))
        .await
        .unwrap();
    db.upsert_drive(&make_drive("drv_meta", "MetaDrive"))
        .await
        .unwrap();

    let make_task = |id: &str,
                     drive_id: &str,
                     cloud_path: &str,
                     meta_source: MetaDownloadSource,
                     download_meta: bool| SyncTask {
        id: id.into(),
        name: id.into(),
        enabled: true,
        drive_id: drive_id.into(),
        cloud_monitor_path: cloud_path.into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: mount_dir.to_string_lossy().to_string(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 0,
        num_threads: 1,
        meta_download_cap: 1,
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
        download_missing_meta: download_meta,
        meta_download_source: meta_source,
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
    db.upsert_task(&make_task(
        "t_rc",
        "drv_rc",
        "/RcDrive",
        MetaDownloadSource::LocalMount,
        true,
    ))
    .await
    .unwrap();
    db.upsert_task(&make_task(
        "t_meta",
        "drv_meta",
        "/MetaDrive",
        MetaDownloadSource::DriveApi,
        true,
    ))
    .await
    .unwrap();

    let backfill_hit = Arc::new(tokio::sync::Notify::new());
    let meta_dl_hit = Arc::new(tokio::sync::Notify::new());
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

    let bf_hit_srv = Arc::clone(&backfill_hit);
    let meta_hit_srv = Arc::clone(&meta_dl_hit);
    let gd_app =
        Router::new()
            .route(
                "/token",
                post(|| async {
                    Json(serde_json::json!({
                        "access_token": "mock_inc_token",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    }))
                }),
            )
            .route(
                "/drive/v3/changes",
                get(
                    |axum::extract::Query(params): axum::extract::Query<
                        HashMap<String, String>,
                    >| async move {
                        let did = params.get("driveId").cloned().unwrap_or_default();
                        let changes = match did.as_str() {
                            "drv_bf" => serde_json::json!([{
                                "fileId": "child_bf",
                                "removed": false,
                                "file": {
                                    "id": "child_bf",
                                    "name": "Orphan.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": ["missing_parent_bf"],
                                    "size": "1048576",
                                    "md5Checksum": "mbf",
                                    "modifiedTime": "2026-01-01T00:00:00Z",
                                    "trashed": false
                                }
                            }]),
                            "drv_rc" => serde_json::json!([{
                                "fileId": "vid_rc",
                                "removed": false,
                                "file": {
                                    "id": "vid_rc",
                                    "name": "Barrier.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": ["drv_rc"],
                                    "size": "1048576",
                                    "md5Checksum": "mrc",
                                    "modifiedTime": "2026-01-01T00:00:00Z",
                                    "trashed": false
                                }
                            }]),
                            "drv_meta" => serde_json::json!([{
                                "fileId": "nfo_meta",
                                "removed": false,
                                "file": {
                                    "id": "nfo_meta",
                                    "name": "movie.nfo",
                                    "mimeType": "application/xml",
                                    "parents": ["drv_meta"],
                                    "size": "512",
                                    "md5Checksum": "mmeta",
                                    "modifiedTime": "2026-01-01T00:00:00Z",
                                    "trashed": false
                                }
                            }]),
                            _ => serde_json::json!([]),
                        };
                        Json(serde_json::json!({
                            "newStartPageToken": "tok_advanced",
                            "changes": changes
                        }))
                    },
                ),
            )
            .route(
                "/drive/v3/files/:file_id",
                get(move |AxumPath(file_id): AxumPath<String>| {
                    let bf_n = Arc::clone(&bf_hit_srv);
                    let meta_n = Arc::clone(&meta_hit_srv);
                    async move {
                        if file_id == "missing_parent_bf" {
                            bf_n.notify_one();
                            tokio::time::sleep(Duration::from_secs(10)).await;
                        } else if file_id == "nfo_meta" {
                            meta_n.notify_one();
                            tokio::time::sleep(Duration::from_secs(10)).await;
                        }
                        Json(serde_json::json!({
                            "id": file_id,
                            "name": "SlowNode",
                            "mimeType": "application/vnd.google-apps.folder",
                            "parents": ["drv_bf"],
                            "trashed": false
                        }))
                    }
                }),
            );
    let gd_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gd_addr = gd_listener.local_addr().unwrap();
    let gd_base = format!("http://{}", gd_addr);
    let gd_srv = tokio::spawn(async move {
        let _ = axum::serve(gd_listener, gd_app).await;
    });

    let mut cfg = AppConfig::default();
    cfg.server.rclone_wait_seconds = 30;
    cfg.rclone_targets.push(RcloneTarget {
        id: "rc_inc".into(),
        name: "MockRcloneInc".into(),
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

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 50.0, &gd_base, &gd_base).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .auth()
        .seed_access_token(&acc.id, "mock_inc_token");

    // Cancel a manual drive_inc job during backfill_missing_ancestors.
    let coord_bf = coord.clone();
    let bf_handle = tokio::spawn(async move {
        coord_bf
            .run_drive_incremental_sync("drv_bf", "ManualIncremental", false)
            .await
    });
    tokio::time::timeout(Duration::from_secs(3), backfill_hit.notified())
        .await
        .expect("backfill_missing_ancestors should request missing_parent_bf");
    let bf_job = coord
        .list_active_jobs()
        .into_iter()
        .find(|j| j.kind == "drive_inc" && j.target_id == "drv_bf")
        .expect("ManualIncremental must register active drive_inc job");
    assert!(bf_job.can_cancel);
    let bf_cancel_t0 = Instant::now();
    coord.cancel_job(&bf_job.id).unwrap();
    let bf_res = tokio::time::timeout(Duration::from_secs(2), bf_handle)
        .await
        .expect("backfill_missing_ancestors must exit promptly on cancel")
        .unwrap();
    assert!(bf_res.is_err());
    assert!(bf_cancel_t0.elapsed() < Duration::from_secs(2));
    assert_eq!(
        db.get_drive("drv_bf")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_init"
    );

    // Cancel via parent JobControl during dispatch_rclone_and_alist_refresh (sync_barrier = true).
    let mut rc_log_rx = coord.log_tx.subscribe();
    let rc_ctrl = Arc::new(JobControl::new());
    let coord_rc = coord.clone();
    let rc_ctrl_bg = Arc::clone(&rc_ctrl);
    let rc_handle = tokio::spawn(async move {
        coord_rc
            .run_drive_incremental_sync_with_control(
                "drv_rc",
                "WorkflowIncremental",
                false,
                Some(&rc_ctrl_bg),
            )
            .await
    });
    tokio::time::timeout(Duration::from_secs(3), rclone_hit.notified())
        .await
        .expect("incremental sync should reach sync Rclone barrier");
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match rc_log_rx.recv().await {
                Ok(ev) if ev.scope == "Rclone" => break,
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                    panic!("log channel closed before Rclone barrier log was emitted")
                }
            }
        }
    })
    .await
    .expect("incremental sync should emit Rclone log immediately before sleep_cancellable");
    let rc_cancel_t0 = Instant::now();
    rc_ctrl.cancel();
    let rc_res = tokio::time::timeout(Duration::from_secs(2), rc_handle)
        .await
        .expect("sync Rclone barrier sleep must exit promptly on cancel")
        .unwrap();
    assert!(rc_res.is_err());
    assert!(rc_cancel_t0.elapsed() < Duration::from_secs(2));
    assert_eq!(
        db.get_drive("drv_rc")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_init"
    );

    // Cancel via parent JobControl during flush_pending_meta_downloads.
    cfg.rclone_targets.clear();
    cfg.server.rclone_wait_seconds = 0;
    db.save_config(&cfg).await.unwrap();
    let meta_ctrl = Arc::new(JobControl::new());
    let coord_meta = coord.clone();
    let meta_ctrl_bg = Arc::clone(&meta_ctrl);
    let meta_handle = tokio::spawn(async move {
        coord_meta
            .run_drive_incremental_sync_with_control(
                "drv_meta",
                "ManualIncremental",
                false,
                Some(&meta_ctrl_bg),
            )
            .await
    });
    tokio::time::timeout(Duration::from_secs(3), meta_dl_hit.notified())
        .await
        .expect("flush_pending_meta_downloads should start downloading nfo_meta");
    let meta_cancel_t0 = Instant::now();
    meta_ctrl.cancel();
    let meta_res = tokio::time::timeout(Duration::from_secs(2), meta_handle)
        .await
        .expect("flush_pending_meta_downloads must exit promptly on cancel")
        .unwrap();
    assert!(meta_res.is_err());
    assert!(meta_cancel_t0.elapsed() < Duration::from_secs(2));
    assert_eq!(
        db.get_drive("drv_meta")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_init"
    );

    rc_srv.abort();
    gd_srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_incremental_post_commit_cancellation_completes_committed_task_apply() {
    use axum::{
        extract::State,
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;

    #[derive(Clone)]
    struct CancelPostCommitState {
        coord: SyncCoordinator,
        strm_dir: PathBuf,
        held_guard: Arc<parking_lot::Mutex<Option<crate::engine::locks::StrmDirLockGuard>>>,
    }

    let tmp_dir = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp_dir.path().join("inc_post_commit_cancel.db")).unwrap();
    let strm_dir = tmp_dir.path().join("strm");
    let mount_dir = tmp_dir.path().join("mount");
    let show_dir = strm_dir.join("ShowA");
    std::fs::create_dir_all(&show_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();
    let doomed_strm = show_dir.join("OldEp.strm");
    std::fs::write(&doomed_strm, "/mnt/PostCancelDrive/ShowA/OldEp.mkv").unwrap();

    let held_guard = Arc::new(parking_lot::Mutex::new(None));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());

    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let st = CancelPostCommitState {
        coord: coord.clone(),
        strm_dir: strm_dir.clone(),
        held_guard: Arc::clone(&held_guard),
    };

    let app = Router::new()
        .route(
            "/token",
            post(|| async { Json(json!({ "access_token": "tok_pc", "expires_in": 3600 })) }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(json!({
                    "newStartPageToken": "tok_2",
                    "changes": [
                        { "fileId": "f_old_ep", "removed": true },
                        {
                            "fileId": "f_meta_hook",
                            "removed": false,
                            "file": {
                                "id": "f_meta_hook",
                                "name": "hook.nfo",
                                "mimeType": "text/xml",
                                "parents": ["dir_show"],
                                "size": "7",
                                "md5Checksum": "md5_hook",
                                "modifiedTime": "2026-01-02T00:00:00Z",
                                "trashed": false
                            }
                        }
                    ]
                }))
            }),
        )
        .route(
            "/drive/v3/files/f_meta_hook",
            get(|State(st): State<CancelPostCommitState>| async move {
                // Acquire strm_dir_locks during pre-commit download (when task released it)
                // so post-commit apply must wait on contended strm_dir_locks after CAS commit.
                let guard = st
                    .coord
                    .try_lock_strm_dir(&st.strm_dir)
                    .expect("strm_dir_locks must be free during pre-commit metadata download");
                *st.held_guard.lock() = Some(guard);
                "<hook/>"
            }),
        )
        .with_state(st);

    struct AbortOnDrop(tokio::task::JoinHandle<()>);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }

    let _srv = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let acc = make_test_sa_account_with_token_uri("acc_pc", format!("{}/token", base_url));
    db.upsert_account(&acc).await.unwrap();
    let mut drive = make_cb_test_drive("drv_pc", &acc.id, "PostCancelDrive");
    drive.start_page_token = "tok_1".into();
    drive.total_nodes = 2;
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            CloudNode {
                id: "dir_show".into(),
                drive_id: "drv_pc".into(),
                parent_id: "drv_pc".into(),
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
                id: "f_old_ep".into(),
                drive_id: "drv_pc".into(),
                parent_id: "dir_show".into(),
                name: "OldEp.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024 * 1024 * 50,
                md5_checksum: "md5_old_ep".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let mut task = make_test_meta_task("drv_pc", &strm_dir, &mount_dir);
    task.id = "task_pc".into();
    task.cloud_monitor_path = "/PostCancelDrive".into();
    task.download_missing_meta = true;
    task.num_threads = 1;
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 10;
    task.max_delete_ratio = 0.99;
    db.upsert_task(&task).await.unwrap();

    let ctrl = Arc::new(JobControl::new());
    let entered_apply_notify = Arc::new(tokio::sync::Notify::new());
    coord.set_test_post_token_check_notify(Arc::clone(&entered_apply_notify));
    let coord_bg = coord.clone();
    let ctrl_bg = Arc::clone(&ctrl);
    let handle = tokio::spawn(async move {
        coord_bg
            .run_drive_incremental_sync_with_control(
                "drv_pc",
                "ManualIncremental",
                false,
                Some(&ctrl_bg),
            )
            .await
    });

    // Wait deterministically until pre-apply token check has passed and the sync has entered
    // the non-cancellable local apply phase (where it blocks on our held strm_dir_locks guard).
    tokio::time::timeout(Duration::from_secs(5), entered_apply_notify.notified())
        .await
        .expect("sync must reach post-token-check local apply phase");
    assert!(
        held_guard.lock().is_some(),
        "metadata download handler must have acquired held_guard before local apply"
    );
    assert_eq!(
        db.get_drive("drv_pc")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_1",
        "start_page_token must remain at base_token while local apply is blocked on strm_dir_locks"
    );

    // Trigger cancellation while local apply is queued on strm_dir_locks, then release the lock.
    ctrl.cancel();
    tokio::task::yield_now().await;
    drop(held_guard.lock().take());

    let reports = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("local apply and atomic CAS commit must complete after lock release")
        .unwrap()
        .expect("in-flight local apply and CAS commit must not abort on cancellation");

    assert_eq!(
        db.get_drive("drv_pc")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_2",
        "CAS commit must advance start_page_token to tok_2 after local apply completes"
    );

    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].strm_deleted, 1);
    assert_eq!(reports[0].meta_downloaded, 1);
    assert!(
        !doomed_strm.exists(),
        "committed local delete must complete"
    );
    assert_eq!(
        std::fs::read_to_string(show_dir.join("hook.nfo")).unwrap(),
        "<hook/>",
        "committed staged metadata must be moved into place"
    );
    assert_eq!(
        coord.recent_task_delete_count("task_pc").await.unwrap(),
        1,
        "committed delete ledger update must be recorded"
    );

    coord.shutdown_log_writer().await;
}
