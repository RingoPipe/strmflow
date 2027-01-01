use super::super::super::types::{FmSyncSelectedReq, FmSyncSelectedResp};
use super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::{IntegrationDispatcher, RcloneRefreshHint};
use crate::metadata_transfer::{MetaDownloadItem, MetaUploadItem, MetaWritePool};
use crate::models::{CloudNode, GoogleAuthType, PoolScheduleStrategy, RcloneTarget};
use axum::{
    http::{header, StatusCode},
    routing::{get, post, put},
    Json, Router,
};
use chrono::Utc;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn test_emit_sync_notifications_logs_rclone_failures_at_warn() {
    let app = Router::new()
        .route("/ok/vfs/refresh", post(|| async { StatusCode::OK }))
        .route(
            "/fail/vfs/refresh",
            post(|| async { StatusCode::FORBIDDEN }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let tmp = std::env::temp_dir().join(format!(
        "strmflow_fm_cloud_transfer_warn_{}",
        uuid::Uuid::new_v4().simple()
    ));
    let db = Database::open(&tmp.join("test.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.rclone_targets = vec![
        RcloneTarget {
            id: "rc-ok".into(),
            name: "SyncRcloneOK".into(),
            enabled: true,
            host: format!("http://{}/ok", addr),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 5,
            wait_sync: true,
            regex_mappings: vec![],
            mappings: vec![],
        },
        RcloneTarget {
            id: "rc-fail".into(),
            name: "SyncRcloneFail".into(),
            enabled: true,
            host: format!("http://{}/fail", addr),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 5,
            wait_sync: true,
            regex_mappings: vec![],
            mappings: vec![],
        },
    ];

    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    let req: FmSyncSelectedReq = serde_json::from_value(serde_json::json!({
        "drive_id": "",
        "item_ids": [],
        "dry_run": false,
        "notify_rclone": true,
        "notify_emby": false
    }))
    .unwrap();
    let hints = vec![RcloneRefreshHint {
        path: "/Movies/Demo/movie.mkv".into(),
        is_dir: false,
        is_deleted: false,
    }];

    emit_sync_notifications(&coord, &cfg, &req, &hints, &[], &tmp).await;

    let logs = coord.get_buffered_logs();
    assert!(
        logs.iter().any(|ev| ev.scope == "Rclone"
            && ev.level == "WARN"
            && ev.message.contains("SyncRcloneFail")),
        "expected WARN log for failed Rclone sync notification, got: {:?}",
        logs
    );
    assert!(
        logs.iter().any(|ev| ev.scope == "Rclone"
            && ev.level == "INFO"
            && ev.message.contains("SyncRcloneOK")),
        "expected INFO log for succeeded Rclone sync notification, got: {:?}",
        logs
    );

    server.abort();
    coord.shutdown_log_writer().await;
    let _ = std::fs::remove_dir_all(&tmp);
}

fn make_test_account(id: &str) -> GoogleAccount {
    GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: format!("{}@example.com", id),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(500.0),
        enabled: true,
        read_only_lock: false,
        created_at: Utc::now(),
    }
}

fn make_test_drive(drive_id: &str, account_id: &str) -> DriveRecord {
    DriveRecord {
        drive_id: drive_id.into(),
        drive_name: "MetaDrive".into(),
        account_id: account_id.into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    }
}

fn empty_sync_resp(output_dir: &Path) -> FmSyncSelectedResp {
    FmSyncSelectedResp {
        dry_run: false,
        output_dir: output_dir.to_string_lossy().to_string(),
        succeeded: 0,
        failed: 0,
        strm_created: 0,
        strm_updated: 0,
        meta_downloaded: 0,
        meta_uploaded: 0,
        skipped: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    }
}

#[tokio::test]
async fn test_run_pooled_meta_downloads_cancels_promptly_on_shutdown() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_dl_shutdown.db")).unwrap();
    let acc = make_test_account("acc_mdl");
    let drive = make_test_drive("drv_mdl", &acc.id);
    db.upsert_account(&acc).await.unwrap();
    db.upsert_drive(&drive).await.unwrap();

    let dl_hits = Arc::new(AtomicUsize::new(0));
    let dl_hits_c = Arc::clone(&dl_hits);
    let (entered_tx, mut entered_rx) = tokio::sync::watch::channel(false);

    let app = Router::new().route(
        "/drive/v3/files/:id",
        get(move || {
            let hits = Arc::clone(&dl_hits_c);
            let entered = entered_tx.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                let _ = entered.send(true);
                std::future::pending::<(StatusCode, &'static str)>().await
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_mdl");
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        gdrive.clone(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(shutdown_rx);
    let pipeline = MetadataTransferPipeline::new(gdrive, db);
    let base_task = SyncTask::default();
    let ctx = SyncTransferContext {
        coord: &coord,
        pipeline: &pipeline,
        drive: &drive,
        acc: &acc,
        base_task: &base_task,
    };
    let req: FmSyncSelectedReq = serde_json::from_value(serde_json::json!({
        "drive_id": drive.drive_id,
        "item_ids": [],
        "concurrency": 1
    }))
    .unwrap();

    let pending_dls: Vec<MetaDownloadItem> = (0..4usize)
        .map(|i| MetaDownloadItem {
            node: CloudNode {
                id: format!("meta_dl_{}", i),
                drive_id: drive.drive_id.clone(),
                parent_id: drive.drive_id.clone(),
                name: format!("movie_{}.nfo", i),
                mime_type: "application/xml".into(),
                is_dir: false,
                size: 16,
                md5_checksum: String::new(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            full_cp: format!("/MetaDrive/movie_{}.nfo", i),
            rel_path: format!("movie_{}.nfo", i),
            dst: tmp.path().join(format!("movie_{}.nfo", i)),
            dst_display: format!("movie_{}.nfo", i),
            local_mount_root: String::new(),
            use_local_mount: false,
            is_overwrite: false,
        })
        .collect();

    let mut out = empty_sync_resp(tmp.path());
    let mut events = Vec::new();
    let dl_fut = run_pooled_meta_downloads(
        &ctx,
        &req,
        Arc::new(Vec::new()),
        pending_dls,
        &mut out,
        &mut events,
    );
    tokio::pin!(dl_fut);

    tokio::select! {
        _ = &mut dl_fut => panic!("download batch should wait before shutdown"),
        res = entered_rx.wait_for(|&v| v) => {
            res.unwrap();
        }
    }
    shutdown_tx.send(true).unwrap();

    tokio::time::timeout(Duration::from_secs(5), dl_fut)
        .await
        .expect("run_pooled_meta_downloads must cancel promptly on shutdown");
    assert_eq!(dl_hits.load(Ordering::SeqCst), 1);

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_run_pooled_meta_uploads_cancels_promptly_on_shutdown() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_ul_shutdown.db")).unwrap();
    let acc = make_test_account("acc_mul");
    let drive = make_test_drive("drv_mul", &acc.id);
    db.upsert_account(&acc).await.unwrap();
    db.upsert_drive(&drive).await.unwrap();

    let ul_hits = Arc::new(AtomicUsize::new(0));
    let ul_hits_c = Arc::clone(&ul_hits);
    let (entered_tx, mut entered_rx) = tokio::sync::watch::channel(false);
    let (release_tx, release_rx) = tokio::sync::watch::channel(false);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let upload_session_url = format!("{}/upload-session", base_url);

    let app = Router::new()
        .route(
            "/upload/drive/v3/files",
            post({
                let hits = Arc::clone(&ul_hits_c);
                let entered = entered_tx.clone();
                let rel_rx = release_rx.clone();
                let session_url = upload_session_url.clone();
                move || {
                    let hits = Arc::clone(&hits);
                    let entered = entered.clone();
                    let mut rel = rel_rx.clone();
                    let session_url = session_url.clone();
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        let _ = entered.send(true);
                        let _ = rel.wait_for(|&v| v).await;
                        (StatusCode::OK, [(header::LOCATION, session_url)], "")
                    }
                }
            }),
        )
        .route(
            "/upload-session",
            put(|| async {
                Json(serde_json::json!({
                    "id": "up_node_1",
                    "name": "meta.nfo",
                    "mimeType": "application/xml",
                    "parents": ["drv_mul"],
                    "size": "5",
                    "modifiedTime": "2026-01-01T00:00:00Z"
                }))
            }),
        );

    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_mul");
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db.clone(),
        gdrive.clone(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(shutdown_rx);
    let pipeline = MetadataTransferPipeline::new(gdrive, db);
    let base_task = SyncTask {
        meta_upload_streams: 1,
        meta_upload_cap: 1,
        ..SyncTask::default()
    };
    let ctx = SyncTransferContext {
        coord: &coord,
        pipeline: &pipeline,
        drive: &drive,
        acc: &acc,
        base_task: &base_task,
    };
    let write_pool = MetaWritePool {
        accounts: Arc::new(vec![acc.clone()]),
        pool_key: "pool_mul".into(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 1,
    };

    let mut pending_ups = Vec::new();
    for i in 0..4usize {
        let src = tmp.path().join(format!("up_{}.nfo", i));
        std::fs::write(&src, b"<nfo/>").unwrap();
        pending_ups.push(MetaUploadItem {
            drive_id: drive.drive_id.clone(),
            parent_id: drive.drive_id.clone(),
            existing_file_id: None,
            file_name: format!("up_{}.nfo", i),
            rel_path: format!("up_{}.nfo", i),
            src,
            preloaded_bytes: None,
        });
    }

    let mut out = empty_sync_resp(tmp.path());
    let ul_fut = run_pooled_meta_uploads(&ctx, &write_pool, pending_ups, &mut out);
    tokio::pin!(ul_fut);

    tokio::select! {
        _ = &mut ul_fut => panic!("upload batch should wait before shutdown"),
        res = entered_rx.wait_for(|&v| v) => {
            res.unwrap();
        }
    }
    shutdown_tx.send(true).unwrap();
    // Allow the single in-flight upload to finish so the loop checks JobControl on item 2.
    release_tx.send(true).unwrap();

    tokio::time::timeout(Duration::from_secs(5), ul_fut)
        .await
        .expect("run_pooled_meta_uploads must stop dispatching uploads on shutdown");
    assert_eq!(
        ul_hits.load(Ordering::SeqCst),
        1,
        "remaining queued uploads must not start after shutdown"
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_transfer_shutdown_guard_immediate_and_live_cancel() {
    use super::shutdown::TransferShutdownGuard;

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("shutdown_guard.db")).unwrap();

    // Already shut down coordinator marks JobControl cancelled immediately.
    let (_tx_done, rx_done) = tokio::sync::watch::channel(true);
    let coord_done = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(rx_done);
    let guard_done = TransferShutdownGuard::new(&coord_done);
    assert!(guard_done.control_arc().is_cancelled());
    drop(guard_done);
    coord_done.shutdown_log_writer().await;

    // Live coordinator propagates shutdown signal to JobControl.
    let (tx_live, rx_live) = tokio::sync::watch::channel(false);
    let coord_live = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(rx_live);
    let guard_live = TransferShutdownGuard::new(&coord_live);
    let ctrl = guard_live.control_arc();
    assert!(!ctrl.is_cancelled());
    tx_live.send(true).unwrap();
    tokio::time::timeout(Duration::from_millis(600), ctrl.cancelled())
        .await
        .expect("shutdown watcher must cancel JobControl promptly");
    assert!(ctrl.is_cancelled());
    drop(guard_live);
    coord_live.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_run_pooled_meta_uploads_empty_write_pool_records_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("empty_write_pool.db")).unwrap();
    let acc = make_test_account("acc_ro");
    let drive = make_test_drive("drv_ro", &acc.id);
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let coord = SyncCoordinator::new(
        db.clone(),
        gdrive.clone(),
        IntegrationDispatcher::new().unwrap(),
    );
    let pipeline = MetadataTransferPipeline::new(gdrive, db);
    let base_task = SyncTask::default();
    let ctx = SyncTransferContext {
        coord: &coord,
        pipeline: &pipeline,
        drive: &drive,
        acc: &acc,
        base_task: &base_task,
    };
    let empty_pool = MetaWritePool {
        accounts: Arc::new(vec![]),
        pool_key: "empty".into(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_base_secs: 60,
    };
    let pending = vec![
        MetaUploadItem {
            drive_id: drive.drive_id.clone(),
            parent_id: drive.drive_id.clone(),
            existing_file_id: None,
            file_name: "a.nfo".into(),
            rel_path: "Movies/a.nfo".into(),
            src: tmp.path().join("a.nfo"),
            preloaded_bytes: None,
        },
        MetaUploadItem {
            drive_id: drive.drive_id.clone(),
            parent_id: drive.drive_id.clone(),
            existing_file_id: None,
            file_name: "b.nfo".into(),
            rel_path: "Movies/b.nfo".into(),
            src: tmp.path().join("b.nfo"),
            preloaded_bytes: None,
        },
    ];
    let mut out = empty_sync_resp(tmp.path());
    let uploaded = run_pooled_meta_uploads(&ctx, &empty_pool, pending, &mut out).await;
    assert!(uploaded.is_empty());
    assert_eq!(out.failed, 2);
    assert_eq!(out.errors.len(), 2);
    assert!(out.errors.iter().all(|e| e.contains("无可用可写账号")));

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_run_pooled_meta_downloads_clamps_oversized_request_concurrency() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("meta_dl_cap.db")).unwrap();
    let acc = make_test_account("acc_cap");
    let drive = make_test_drive("drv_cap", &acc.id);
    db.upsert_account(&acc).await.unwrap();
    db.upsert_drive(&drive).await.unwrap();

    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let active_c = Arc::clone(&active);
    let peak_c = Arc::clone(&peak);

    let app = Router::new().route(
        "/drive/v3/files/:id",
        get(move || {
            let active = Arc::clone(&active_c);
            let peak = Arc::clone(&peak_c);
            async move {
                let cur = active.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(cur, Ordering::SeqCst);
                tokio::task::yield_now().await;
                active.fetch_sub(1, Ordering::SeqCst);
                (StatusCode::OK, "<nfo/>")
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_cap");
    let coord = SyncCoordinator::new(
        db.clone(),
        gdrive.clone(),
        IntegrationDispatcher::new().unwrap(),
    );
    let pipeline = MetadataTransferPipeline::new(gdrive, db);
    let base_task = SyncTask {
        meta_download_cap: 2,
        ..SyncTask::default()
    };
    let ctx = SyncTransferContext {
        coord: &coord,
        pipeline: &pipeline,
        drive: &drive,
        acc: &acc,
        base_task: &base_task,
    };
    let req: FmSyncSelectedReq = serde_json::from_value(serde_json::json!({
        "drive_id": drive.drive_id,
        "item_ids": [],
        "concurrency": 10000
    }))
    .unwrap();

    let pending_dls: Vec<MetaDownloadItem> = (0..6usize)
        .map(|i| MetaDownloadItem {
            node: CloudNode {
                id: format!("meta_cap_{}", i),
                drive_id: drive.drive_id.clone(),
                parent_id: drive.drive_id.clone(),
                name: format!("movie_{}.nfo", i),
                mime_type: "application/xml".into(),
                is_dir: false,
                size: 6,
                md5_checksum: String::new(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            full_cp: format!("/MetaDrive/movie_{}.nfo", i),
            rel_path: format!("movie_{}.nfo", i),
            dst: tmp.path().join(format!("movie_{}.nfo", i)),
            dst_display: format!("movie_{}.nfo", i),
            local_mount_root: String::new(),
            use_local_mount: false,
            is_overwrite: false,
        })
        .collect();

    let mut out = empty_sync_resp(tmp.path());
    let mut events = Vec::new();
    run_pooled_meta_downloads(
        &ctx,
        &req,
        Arc::new(Vec::new()),
        pending_dls,
        &mut out,
        &mut events,
    )
    .await;

    assert_eq!(out.meta_downloaded, 6);
    assert!(
        peak.load(Ordering::SeqCst) <= 2,
        "peak concurrency {} exceeded meta_download_cap 2",
        peak.load(Ordering::SeqCst)
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}
