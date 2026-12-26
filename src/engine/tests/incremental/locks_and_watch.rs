use super::super::*;
use super::*;
use crate::db::Database;
use crate::engine::overlay::ResolvedCloudChange;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_incremental_sync_releases_drive_lock_during_fetch_while_holding_inc_lock() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let (base_url, entered, release) = spawn_barrier_http_server().await;
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();

    let acc = make_test_sa_account_with_token_uri("sa_inc_narrow", String::new());
    db.upsert_account(&acc).await.unwrap();
    let drive = DriveRecord {
        drive_id: "drv_inc_narrow".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "IncNarrowDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 1,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 20.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord
        .gdrive
        .set_test_token_uri_override(format!("{}/token", base_url));

    let entered_wait = entered.notified();
    let coord_bg = coord.clone();
    let inc_handle = tokio::spawn(async move {
        coord_bg
            .run_drive_incremental_sync_with_job(
                "drv_inc_narrow",
                "RealtimeWebhook",
                false,
                None,
                None,
            )
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), entered_wait)
        .await
        .expect("incremental sync must reach cloud fetch network call");

    assert!(
        coord.lock_for_drive("drv_inc_narrow").try_lock().is_ok(),
        "drive_locks must NOT be held during fetch_incremental_changes_with_progress"
    );
    assert!(
        coord
            .incremental_lock_for_drive("drv_inc_narrow")
            .try_lock()
            .is_err(),
        "drive_incremental_locks must be held to serialize overlapping incremental syncs"
    );

    release.notify_waiters();
    let _ = tokio::time::timeout(Duration::from_secs(45), inc_handle)
        .await
        .expect("incremental sync must exit after barrier release")
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_apply_changes_to_task_with_pool_defers_pending_approval_until_cas_commit() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let strm_dir = tmp_dir.join("strm");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::write(strm_dir.join("A.strm"), "/mount/A.mkv").unwrap();
    std::fs::write(strm_dir.join("B.strm"), "/mount/B.mkv").unwrap();

    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let cfg = AppConfig::default();
    let acc = make_test_sa_account("acc_defer", "proj-defer", true);
    let drive = DriveRecord {
        drive_id: "drv_defer".into(),
        drive_name: "DeferDrive".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: false,
        start_page_token: "tok_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 2,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    let task = SyncTask {
        id: "task_defer".into(),
        name: "DeferTask".into(),
        enabled: true,
        drive_id: drive.drive_id.clone(),
        cloud_monitor_path: "/DeferDrive/Movies".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: tmp_dir.to_string_lossy().to_string(),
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
        circuit_breaker_enabled: true,
        max_delete_count: 1,
        max_delete_ratio: 0.1,
        last_run_at: None,
        last_status: String::new(),
    };
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let changes = vec![
        ResolvedCloudChange {
            file_id: "f1".into(),
            is_dir: false,
            old_path: Some("/DeferDrive/Movies/A.mkv".into()),
            new_path: None,
            old_parent_id: "dir_m".into(),
            old_name: "A.mkv".into(),
            old_md5: String::new(),
            old_size: 100,
            new_node: None,
            deleted_subtree_files: 0,
        },
        ResolvedCloudChange {
            file_id: "f2".into(),
            is_dir: false,
            old_path: Some("/DeferDrive/Movies/B.mkv".into()),
            new_path: None,
            old_parent_id: "dir_m".into(),
            old_name: "B.mkv".into(),
            old_md5: String::new(),
            old_size: 100,
            new_node: None,
            deleted_subtree_files: 0,
        },
    ];
    let handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");
    let parse_cb = |snap: &str, mode: &str, reason: &str| -> f64 {
        snap.lines()
            .find_map(|line| {
                if !line.starts_with("strmflow_circuit_breaker_triggers_total{") {
                    return None;
                }
                let (head, val) = line.rsplit_once(' ')?;
                if head.contains(&format!(r#"mode="{}""#, mode))
                    && head.contains(&format!(r#"reason="{}""#, reason))
                {
                    val.parse::<f64>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(0.0)
    };
    let cb_before = parse_cb(&handle.render(), "incremental", "count");

    let overlay = Arc::new(StagedTreeOverlay::default());
    let mut cached_pool = None;
    let (stats, _, maybe_batch, _) = coord
        .apply_changes_to_task_with_pool(
            crate::engine::task_apply::TaskApplyTestReq {
                task: &task,
                acc: &acc,
                drive: &drive,
                changes: &changes,
                cfg: &cfg,
                mode_label: "RealtimeWebhook",
                dry_run: false,
            },
            &overlay,
            &mut cached_pool,
        )
        .await
        .unwrap();
    assert!(stats.circuit_breaker_triggered);
    assert!(maybe_batch.is_some());
    assert!(
        db.list_pending_approvals().await.unwrap().is_empty(),
        "apply_changes_to_task_with_pool must NOT persist PendingApprovalBatch before Step 10 CAS check"
    );
    let cb_after = parse_cb(&handle.render(), "incremental", "count");
    assert!(
        cb_after - cb_before >= 1.0,
        "expected incremental count breaker counter to increment (before={}, after={})",
        cb_before,
        cb_after
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_watch_renewal_logs_and_records_metrics_on_db_error_api_error_and_success() {
    use axum::{http::StatusCode, routing::post, Json, Router};
    use std::sync::atomic::AtomicBool;

    let metrics_handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");
    let err_key = r#"strmflow_watch_renewals_total{outcome="error"}"#;
    let ok_key = r#"strmflow_watch_renewals_total{outcome="renewed"}"#;

    let fail_watch = Arc::new(AtomicBool::new(true));
    let fail_watch_srv = Arc::clone(&fail_watch);
    let renewed_exp = (Utc::now().timestamp() + 6 * 86400) * 1000;
    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                Json(serde_json::json!({
                    "access_token": "test-watch-token",
                    "expires_in": 3600
                }))
            }),
        )
        .route(
            "/drive/v3/changes/watch",
            post(move || {
                let fail = fail_watch_srv.load(Ordering::SeqCst);
                async move {
                    if fail {
                        (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            Json(serde_json::json!({"error": {"message": "watch api failed"}})),
                        )
                    } else {
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "resourceId": "res_renewed_unit",
                                "expiration": renewed_exp.to_string()
                            })),
                        )
                    }
                }
            }),
        )
        .route("/drive/v3/channels/stop", post(|| async { StatusCode::OK }));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{}", addr);
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    struct AbortOnDrop(tokio::task::JoinHandle<()>);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _srv_guard = AbortOnDrop(srv_handle);

    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("watch_metrics.db");
    let db = Database::open(&db_path).unwrap();
    let hub = GoogleDriveHub::new_with_base_urls("", 20.0, &base_url, &base_url).unwrap();
    hub.seed_test_access_token("acc_watch_u", "test-watch-token");
    let coord = SyncCoordinator::new(db.clone(), hub, IntegrationDispatcher::new().unwrap());

    let acc = make_test_sa_account("acc_watch_u", "test-project", true);
    db.upsert_account(&acc).await.unwrap();
    let expiring_ms = (Utc::now().timestamp() + 3600) * 1000;
    let drive = DriveRecord {
        drive_id: "drv_watch_u".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "WatchUnitDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_w1".into(),
        watch_channel_id: "ch_old_u".into(),
        watch_resource_id: "res_old_u".into(),
        watch_expiration: Some(expiring_ms),
        total_nodes: 1,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();

    // Missing drive record -> error metric + ERROR log.
    let err_before = parse_prometheus_counter(&metrics_handle.render(), err_key);
    assert!(
        !crate::engine::watch::renew_drive_watch_channel(
            &coord,
            "drv_missing_u",
            "https://public.example.com",
            "/gd-webhook",
            "secret_u",
        )
        .await
    );
    assert!(parse_prometheus_counter(&metrics_handle.render(), err_key) > err_before);
    assert!(coord.log_ring.lock().iter().any(|e| e.level == "ERROR"
        && e.scope == "WatchRenew"
        && e.message.contains("drv_missing_u")));

    // Google Drive API error -> error metric + ERROR log.
    let err_before_api = parse_prometheus_counter(&metrics_handle.render(), err_key);
    assert!(
        !crate::engine::watch::renew_drive_watch_channel(
            &coord,
            "drv_watch_u",
            "https://public.example.com",
            "/gd-webhook",
            "secret_u",
        )
        .await
    );
    assert!(parse_prometheus_counter(&metrics_handle.render(), err_key) > err_before_api);
    assert!(coord.log_ring.lock().iter().any(|e| e.level == "ERROR"
        && e.scope == "WatchRenew"
        && e.message.contains("续期注册失败")));

    // Successful renewal -> renewed metric + SUCCESS log.
    fail_watch.store(false, Ordering::SeqCst);
    let ok_before = parse_prometheus_counter(&metrics_handle.render(), ok_key);
    assert!(
        crate::engine::watch::renew_drive_watch_channel(
            &coord,
            "drv_watch_u",
            "https://public.example.com",
            "/gd-webhook",
            "secret_u",
        )
        .await
    );
    assert!(parse_prometheus_counter(&metrics_handle.render(), ok_key) > ok_before);

    // DB read error (dropped gd_drives table on isolated DB) -> error metric + ERROR log.
    let bad_tmp = tempfile::TempDir::new().unwrap();
    let bad_db_path = bad_tmp.path().join("watch_bad_read.db");
    let bad_db = Database::open(&bad_db_path).unwrap();
    {
        let conn = rusqlite::Connection::open(&bad_db_path).unwrap();
        conn.execute_batch("DROP TABLE gd_drives;").unwrap();
    }
    let bad_coord = SyncCoordinator::new(
        bad_db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let err_before_db = parse_prometheus_counter(&metrics_handle.render(), err_key);
    assert!(
        !crate::engine::watch::renew_drive_watch_channel(
            &bad_coord,
            "drv_watch_u",
            "https://public.example.com",
            "/gd-webhook",
            "secret_u",
        )
        .await
    );
    assert!(parse_prometheus_counter(&metrics_handle.render(), err_key) > err_before_db);
    assert!(bad_coord
        .log_ring
        .lock()
        .iter()
        .any(|e| e.level == "ERROR" && e.scope == "WatchRenew"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_incremental_sync_wrapper_records_early_error_cancelled_and_skips_dry_run() {
    let metrics_handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");
    let err_key = r#"strmflow_sync_runs_total{mode="incremental",outcome="error"}"#;
    let cancel_key = r#"strmflow_sync_runs_total{mode="incremental",outcome="cancelled"}"#;

    let tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = tmp.path().join("strm");
    let mount_dir = tmp.path().join("mount");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();

    let db = Database::open(&tmp.path().join("inc_metrics.db")).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    // Early DB error (missing drive) records outcome="error".
    // Exact-equality and dry-run non-increment checks live in `tests/metrics_boundaries.rs`.
    let err_before = parse_prometheus_counter(&metrics_handle.render(), err_key);
    let missing_res = coord
        .run_drive_incremental_sync_with_job(
            "missing_drive_id",
            "ManualIncremental",
            false,
            None,
            None,
        )
        .await;
    assert!(missing_res.is_err());
    assert!(parse_prometheus_counter(&metrics_handle.render(), err_key) > err_before);
    // Dry-run early error still returns an error; exact non-increment is verified in isolation.
    let dry_res = coord
        .run_drive_incremental_sync_with_job(
            "missing_drive_id",
            "ManualIncremental",
            true,
            None,
            None,
        )
        .await;
    assert!(dry_res.is_err());

    // Cancelled before start records outcome="cancelled".
    let ctrl = crate::job_control::JobControl::new();
    ctrl.cancel();
    let cancel_before = parse_prometheus_counter(&metrics_handle.render(), cancel_key);
    let cancel_res = coord
        .run_drive_incremental_sync_with_job(
            "missing_drive_id",
            "ManualIncremental",
            false,
            None,
            Some(&ctrl),
        )
        .await;
    assert!(cancel_res.is_err());
    assert!(parse_prometheus_counter(&metrics_handle.render(), cancel_key) > cancel_before);

    // Mount guard early return (Ok with non-empty errors) records outcome="error".
    let mut cfg = db.load_config().unwrap();
    cfg.mount_checks.push(CloudStatusRule {
        id: "mg_missing".into(),
        name: "MissingSentinel".into(),
        enabled: true,
        sign_file: tmp
            .path()
            .join("nonexistent_sentinel_file")
            .to_string_lossy()
            .to_string(),
        sign_file_url: String::new(),
    });
    db.save_config(&cfg).await.unwrap();

    let acc = make_test_sa_account("acc_mg", "proj-mg", true);
    db.upsert_account(&acc).await.unwrap();
    let drive = DriveRecord {
        drive_id: "drv_mg".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "MountGuardDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_mg".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 1,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    db.upsert_drive(&drive).await.unwrap();
    let mut task = make_test_meta_task(&drive.drive_id, &strm_dir, &mount_dir);
    task.mount_check_group_id = "mg_missing".into();
    db.upsert_task(&task).await.unwrap();

    let err_before_mg = parse_prometheus_counter(&metrics_handle.render(), err_key);
    let mg_reports = coord
        .run_drive_incremental_sync_with_job("drv_mg", "ManualIncremental", false, None, None)
        .await
        .expect("mount guard returns Ok with error report");
    assert!(!mg_reports.is_empty() && !mg_reports[0].errors.is_empty());
    assert!(parse_prometheus_counter(&metrics_handle.render(), err_key) > err_before_mg);
}
