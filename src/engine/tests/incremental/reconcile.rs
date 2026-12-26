use super::super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[tokio::test]
async fn test_reconcile_drive_after_cloud_mutation_typed_outcomes() {
    use axum::{routing::get, Json, Router};
    use std::sync::atomic::AtomicU8;

    let tmp_dir = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp_dir.path().join("reconcile_outcomes.db")).unwrap();

    let acc = GoogleAccount {
        id: "acc_rec".into(),
        name: "RecAcc".into(),
        email: "rec@example.com".into(),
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

    let mut drive = DriveRecord {
        drive_id: "drv_rec".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "RecDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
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

    // Mode 0: empty changes, Mode 1: CAS conflict on every call, Mode 2: committed change.
    let mode = Arc::new(AtomicU8::new(0));
    let cas_seq = Arc::new(AtomicUsize::new(0));
    let mode_c = Arc::clone(&mode);
    let cas_seq_c = Arc::clone(&cas_seq);
    let db_c = db.clone();

    let app = Router::new().route(
        "/drive/v3/changes",
        get(move || {
            let mode = Arc::clone(&mode_c);
            let cas_seq = Arc::clone(&cas_seq_c);
            let db = db_c.clone();
            async move {
                match mode.load(Ordering::SeqCst) {
                    0 => Json(serde_json::json!({
                        "newStartPageToken": "tok_1",
                        "changes": []
                    })),
                    1 => {
                        let seq = cas_seq.fetch_add(1, Ordering::SeqCst) + 1;
                        let bumped = format!("tok_race_{}", seq);
                        let _ = db.refresh_drive_stats_and_token("drv_rec", &bumped).await;
                        Json(serde_json::json!({
                            "newStartPageToken": format!("tok_next_{}", seq),
                            "changes": [{
                                "fileId": "f_cas",
                                "removed": false,
                                "file": {
                                    "id": "f_cas",
                                    "name": "Cas.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": ["drv_rec"],
                                    "size": "1024",
                                    "md5Checksum": "md5_cas",
                                    "modifiedTime": "2026-01-01T00:00:00Z",
                                    "trashed": false
                                }
                            }]
                        }))
                    }
                    _ => Json(serde_json::json!({
                        "newStartPageToken": "tok_committed",
                        "changes": [{
                            "fileId": "f_ok",
                            "removed": false,
                            "file": {
                                "id": "f_ok",
                                "name": "Committed.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["drv_rec"],
                                "size": "2048",
                                "md5Checksum": "md5_ok",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }
                        }]
                    })),
                }
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_rec");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    // Untokenized and missing drive paths.
    assert_eq!(
        coord
            .reconcile_drive_after_cloud_mutation("", "Test", 1)
            .await
            .unwrap(),
        ReconcileOutcome::Untokenized
    );
    assert_eq!(
        coord
            .reconcile_drive_after_cloud_mutation("drv_missing", "Test", 1)
            .await
            .unwrap(),
        ReconcileOutcome::Untokenized
    );
    assert_eq!(
        coord
            .reconcile_drive_after_cloud_mutation("drv_rec", "Test", 1)
            .await
            .unwrap(),
        ReconcileOutcome::Untokenized
    );

    // Tokenize the drive.
    drive.start_page_token = "tok_1".into();
    db.upsert_drive(&drive).await.unwrap();
    assert_eq!(
        coord
            .reconcile_drive_after_cloud_mutation("drv_rec", "Test", 0)
            .await
            .unwrap(),
        ReconcileOutcome::Committed
    );

    // Empty Changes API response on a tokenized drive returns FallbackRequired without allowing
    // callers to fabricate gd_nodes writes.
    mode.store(0, Ordering::SeqCst);
    let empty_outcome = coord
        .reconcile_drive_after_cloud_mutation("drv_rec", "Test", 1)
        .await
        .unwrap();
    assert_eq!(empty_outcome, ReconcileOutcome::FallbackRequired);
    assert!(!empty_outcome.should_write_sqlite_fallback());
    assert!(!ReconcileOutcome::Committed.should_write_sqlite_fallback());
    assert!(!ReconcileOutcome::Deferred.should_write_sqlite_fallback());
    assert!(ReconcileOutcome::Untokenized.should_write_sqlite_fallback());

    // CAS retry exhaustion requires fallback.
    mode.store(1, Ordering::SeqCst);
    assert_eq!(
        coord
            .reconcile_drive_after_cloud_mutation("drv_rec", "Test", 1)
            .await
            .unwrap(),
        ReconcileOutcome::FallbackRequired
    );
    assert!(cas_seq.load(Ordering::SeqCst) >= 3);

    // Mount health abort requires fallback.
    let mut cfg = db.load_config().unwrap();
    cfg.mount_checks.push(CloudStatusRule {
        id: "mg_bad".into(),
        name: "BrokenMount".into(),
        enabled: true,
        sign_file: tmp_dir
            .path()
            .join("missing_mount_dir")
            .join(".sentinel")
            .to_string_lossy()
            .to_string(),
        sign_file_url: String::new(),
    });
    db.save_config(&cfg).await.unwrap();
    let bad_task = SyncTask {
        id: "task_bad_mount".into(),
        name: "BadMountTask".into(),
        enabled: true,
        drive_id: "drv_rec".into(),
        cloud_monitor_path: "/RecDrive".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: "/mnt".into(),
        strm_output_dir: tmp_dir.path().join("strm").to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: "mg_bad".into(),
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
    db.upsert_task(&bad_task).await.unwrap();
    mode.store(2, Ordering::SeqCst);
    assert_eq!(
        coord
            .reconcile_drive_after_cloud_mutation("drv_rec", "Test", 1)
            .await
            .unwrap(),
        ReconcileOutcome::FallbackRequired
    );
    assert!(db.get_node("f_ok").await.unwrap().is_none());

    // Remove the broken task and verify committed incremental catchup returns Committed.
    db.delete_task("task_bad_mount").await.unwrap();
    assert_eq!(
        coord
            .reconcile_drive_after_cloud_mutation("drv_rec", "Test", 1)
            .await
            .unwrap(),
        ReconcileOutcome::Committed
    );
    assert!(db.get_node("f_ok").await.unwrap().is_some());
    assert_eq!(
        db.get_drive("drv_rec")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_committed"
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_reconcile_bulk_shared_drive_runs_healthy_task_and_aggregates_failure() {
    use axum::{routing::get, Json, Router};

    let tmp_dir = tempfile::TempDir::new().unwrap();
    let strm_bad = tmp_dir.path().join("strm_bad");
    let strm_ok = tmp_dir.path().join("strm_ok");
    std::fs::create_dir_all(&strm_bad).unwrap();
    std::fs::create_dir_all(&strm_ok).unwrap();

    let db = Database::open(&tmp_dir.path().join("bulk_shared.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_bulk".into(),
        name: "BulkAcc".into(),
        email: "bulk@example.com".into(),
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

    let drive = DriveRecord {
        drive_id: "drv_bulk".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "BulkDrive".into(),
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

    let mut cfg = db.load_config().unwrap();
    cfg.mount_checks.push(CloudStatusRule {
        id: "mg_unhealthy".into(),
        name: "UnhealthyMount".into(),
        enabled: true,
        sign_file: tmp_dir
            .path()
            .join("nonexistent_mount")
            .join(".alive")
            .to_string_lossy()
            .to_string(),
        sign_file_url: String::new(),
    });
    db.save_config(&cfg).await.unwrap();

    let make_task =
        |id: &str, name: &str, path: &str, out_dir: &std::path::Path, mg: &str| SyncTask {
            id: id.into(),
            name: name.into(),
            enabled: true,
            drive_id: "drv_bulk".into(),
            cloud_monitor_path: path.into(),
            cloud_monitor_folder_id: String::new(),
            local_mount_root: "/mnt".into(),
            strm_output_dir: out_dir.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: mg.into(),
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
    db.upsert_task(&make_task(
        "task_1_bad",
        "TaskOneBad",
        "/BulkDrive/ShowA",
        &strm_bad,
        "mg_unhealthy",
    ))
    .await
    .unwrap();
    db.upsert_task(&make_task(
        "task_2_ok",
        "TaskTwoOk",
        "/BulkDrive/ShowB",
        &strm_ok,
        "",
    ))
    .await
    .unwrap();

    let app = Router::new()
        .route(
            "/drive/v3/changes/startPageToken",
            get(|| async { Json(serde_json::json!({ "startPageToken": "tok_500" })) }),
        )
        .route(
            "/drive/v3/files",
            get(|| async {
                Json(serde_json::json!({
                    "files": [
                        {
                            "id": "dir_b",
                            "name": "ShowB",
                            "mimeType": "application/vnd.google-apps.folder",
                            "parents": ["drv_bulk"],
                            "modifiedTime": "2026-01-01T00:00:00Z",
                            "trashed": false
                        },
                        {
                            "id": "ep_b",
                            "name": "Ep01.mkv",
                            "mimeType": "video/x-matroska",
                            "parents": ["dir_b"],
                            "size": "10485760",
                            "md5Checksum": "md5_b",
                            "modifiedTime": "2026-01-01T00:00:00Z",
                            "trashed": false
                        }
                    ]
                }))
            }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                Json(serde_json::json!({
                    "newStartPageToken": "tok_500",
                    "changes": []
                }))
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_bulk");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    let err = coord
        .reconcile_drive_after_cloud_mutation("drv_bulk", "FileManagerDelete", 500)
        .await
        .expect_err("bulk Shared Drive reconcile must report aggregated failure when task 1 fails");
    assert!(
        err.to_string().contains("TaskOneBad"),
        "aggregated error should name failing task 1, got: {}",
        err
    );
    assert!(
        strm_ok.join("Ep01.strm").exists(),
        "healthy task 2 must still execute when task 1 fails"
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_reconcile_drive_after_cloud_mutation_boundary_inputs() {
    let (_tmp, db, coord) = open_test_coordinator("inc_reconcile_bounds.db");

    // Whitespace-only or unknown drive IDs return Untokenized without error.
    assert_eq!(
        coord
            .reconcile_drive_after_cloud_mutation("   ", "FileManagerDelete", 3)
            .await
            .unwrap(),
        ReconcileOutcome::Untokenized
    );
    assert_eq!(
        coord
            .reconcile_drive_after_cloud_mutation("drv_unknown", "FileManagerDelete", 3)
            .await
            .unwrap(),
        ReconcileOutcome::Untokenized
    );

    // Drive with whitespace-only start_page_token returns Untokenized.
    let untok_drive = build_test_drive_record("drv_untok_ws", "acc_1", "UntokWsDrive", "   ");
    db.upsert_drive(&untok_drive).await.unwrap();
    assert_eq!(
        coord
            .reconcile_drive_after_cloud_mutation("drv_untok_ws", "FileManagerDelete", 1)
            .await
            .unwrap(),
        ReconcileOutcome::Untokenized
    );

    // Tokenized drive with mutated_count == 0 short-circuits to Committed without hitting Drive API.
    let tok_drive = build_test_drive_record("drv_zero_mut", "acc_1", "ZeroMutDrive", "tok_42");
    db.upsert_drive(&tok_drive).await.unwrap();
    assert_eq!(
        coord
            .reconcile_drive_after_cloud_mutation("drv_zero_mut", "FileManagerDelete", 0)
            .await
            .unwrap(),
        ReconcileOutcome::Committed
    );

    coord.shutdown_log_writer().await;
}
