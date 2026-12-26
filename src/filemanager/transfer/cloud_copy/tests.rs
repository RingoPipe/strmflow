use super::batch::copy_cloud_items_batch;
use super::folder::{
    copy_cloud_folder_recursive_with_pool, create_cloud_folder_levels, FolderCopyPool,
};
use super::reconcile::rollback_partial_folder_copy;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::filemanager::transfer::cloud::CloudTransferContext;
use crate::filemanager::types::FmOpResult;
use crate::filemanager::CloudWritePool;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::{CloudNode, DriveRecord, GoogleAccount, GoogleAuthType, PoolScheduleStrategy};
use axum::{
    extract::Path as AxumPath,
    http::StatusCode,
    routing::{patch, post},
    Json, Router,
};
use chrono::Utc;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn test_account(id: &str) -> GoogleAccount {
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

fn test_drive(drive_id: &str, account_id: &str) -> DriveRecord {
    DriveRecord {
        drive_id: drive_id.into(),
        drive_name: "CopyDrive".into(),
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

fn test_node(drive_id: &str, id: &str, parent_id: &str, name: &str, is_dir: bool) -> CloudNode {
    CloudNode {
        id: id.into(),
        drive_id: drive_id.into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".into()
        } else {
            "video/x-matroska".into()
        },
        is_dir,
        size: if is_dir { 0 } else { 1024 },
        md5_checksum: String::new(),
        modified_time: 100,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

#[tokio::test]
async fn test_folder_copy_stops_dispatching_remaining_files_on_first_error() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("copy_fail_fast.db")).unwrap();
    let acc = test_account("acc_ff");
    let drive = test_drive("drv_ff", &acc.id);
    db.upsert_account(&acc).await.unwrap();
    db.upsert_drive(&drive).await.unwrap();

    let src_dir = test_node("drv_ff", "src_dir", "drv_ff", "Album", true);
    let dst_dir = test_node("drv_ff", "dst_dir", "drv_ff", "Target", true);
    let mut nodes = vec![src_dir.clone(), dst_dir];
    for i in 0..20usize {
        nodes.push(test_node(
            "drv_ff",
            &format!("f_{:02}", i),
            "src_dir",
            &format!("Ep{:02}.mkv", i),
            false,
        ));
    }
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let copy_hits = Arc::new(AtomicUsize::new(0));
    let copy_hits_c = Arc::clone(&copy_hits);
    let app = Router::new()
        .route(
            "/drive/v3/files",
            post(|| async {
                Json(serde_json::json!({
                    "id": "new_root_ff",
                    "name": "Album",
                    "mimeType": "application/vnd.google-apps.folder",
                    "parents": ["dst_dir"],
                    "modifiedTime": "2026-01-01T00:00:00Z",
                    "trashed": false
                }))
            }),
        )
        .route(
            "/drive/v3/files/:id/copy",
            post(move |AxumPath(id): AxumPath<String>| {
                let hits = Arc::clone(&copy_hits_c);
                async move {
                    let seq = hits.fetch_add(1, Ordering::SeqCst);
                    if seq == 0 {
                        return (
                            StatusCode::BAD_REQUEST,
                            Json(serde_json::json!({ "error": { "message": "injected" } })),
                        );
                    }
                    tokio::time::sleep(Duration::from_millis(40)).await;
                    (
                        StatusCode::OK,
                        Json(serde_json::json!({
                            "id": format!("cp_{}", id),
                            "name": format!("{}.mkv", id),
                            "mimeType": "video/x-matroska",
                            "parents": ["new_root_ff"],
                            "size": "1024",
                            "modifiedTime": "2026-01-01T00:00:00Z",
                            "trashed": false
                        })),
                    )
                }
            }),
        )
        .route(
            "/drive/v3/files/:id",
            patch(|AxumPath(id): AxumPath<String>| async move {
                Json(serde_json::json!({ "id": id, "trashed": true }))
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_ff");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());
    let dst_pool = CloudWritePool {
        drive_id: drive.drive_id.clone(),
        accts: vec![acc],
        pool_key: "pool_ff".into(),
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_secs: 1,
    };

    let err = copy_cloud_folder_recursive_with_pool(&coord, &dst_pool, &src_dir, "dst_dir")
        .await
        .expect_err("first file failure must abort recursive copy");
    assert!(err.rolled_back);

    let max_streams = crate::gdrive::auto_cloud_write_streams(1, 0).max(1);
    let total_hits = copy_hits.load(Ordering::SeqCst);
    assert!(
        total_hits <= max_streams + 1,
        "expected fail-fast to stop after concurrency window (<= {}), got {}",
        max_streams + 1,
        total_hits
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_folder_copy_aborts_on_shutdown_signal() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("copy_shutdown.db")).unwrap();
    let acc = test_account("acc_sd");
    let drive = test_drive("drv_sd", &acc.id);
    db.upsert_account(&acc).await.unwrap();
    db.upsert_drive(&drive).await.unwrap();

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let folder_hits = Arc::new(AtomicUsize::new(0));
    let folder_hits_c = Arc::clone(&folder_hits);
    let (entered_tx, mut entered_rx) = tokio::sync::watch::channel(false);

    let app = Router::new().route(
        "/drive/v3/files",
        post(move || {
            let hits = Arc::clone(&folder_hits_c);
            let entered = entered_tx.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                let _ = entered.send(true);
                std::future::pending::<Json<serde_json::Value>>().await
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_sd");
    let coord = SyncCoordinator::new(db, gdrive, IntegrationDispatcher::new().unwrap())
        .with_shutdown_rx(shutdown_rx);

    let pool = FolderCopyPool {
        dst_drive_id: &drive.drive_id,
        write_accts: std::slice::from_ref(&acc),
        pool_key: "pool_sd",
        strategy: PoolScheduleStrategy::RoundRobin,
        cooldown_secs: 1,
        persist_to_db: false,
    };
    let dirs: Vec<CloudNode> = (0..8usize)
        .map(|i| {
            test_node(
                "drv_sd",
                &format!("d_{}", i),
                "src_root",
                &format!("D{}", i),
                true,
            )
        })
        .collect();
    let mut id_map = HashMap::from([("src_root".to_string(), "dst_root".to_string())]);
    let mut mutated = 0usize;

    let copy_fut = create_cloud_folder_levels(&coord, &pool, dirs, 1, &mut id_map, &mut mutated);
    tokio::pin!(copy_fut);

    tokio::select! {
        _ = &mut copy_fut => panic!("folder copy should still be waiting before shutdown"),
        res = entered_rx.wait_for(|&v| v) => {
            res.unwrap();
        }
    }
    shutdown_tx.send(true).unwrap();

    let res = tokio::time::timeout(Duration::from_secs(5), copy_fut)
        .await
        .expect("create_cloud_folder_levels must abort promptly on shutdown");
    assert!(res.is_err());
    assert_eq!(folder_hits.load(Ordering::SeqCst), 1);

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_rollback_reports_sqlite_failure_and_emits_rclone_hints_when_unrolled() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("copy_rollback.db");
    let db = Database::open(&db_path).unwrap();
    let acc = test_account("acc_rb");
    let drive = test_drive("drv_rb", &acc.id);
    db.upsert_account(&acc).await.unwrap();
    db.upsert_drive(&drive).await.unwrap();

    let src_dir = test_node("drv_rb", "src_dir", "drv_rb", "Season1", true);
    let dst_dir = test_node("drv_rb", "dst_dir", "drv_rb", "Dest", true);
    let child_file = test_node("drv_rb", "child_1", "src_dir", "Ep01.mkv", false);
    db.replace_drive_tree(&drive, &[src_dir.clone(), dst_dir, child_file])
        .await
        .unwrap();

    let fail_trash = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let fail_trash_c = Arc::clone(&fail_trash);
    let app = Router::new()
        .route(
            "/drive/v3/files",
            post(|| async {
                Json(serde_json::json!({
                    "id": "leftover_root",
                    "name": "Season1",
                    "mimeType": "application/vnd.google-apps.folder",
                    "parents": ["dst_dir"],
                    "modifiedTime": "2026-01-01T00:00:00Z",
                    "trashed": false
                }))
            }),
        )
        .route(
            "/drive/v3/files/:id/copy",
            post(|| async {
                (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": { "message": "copy failed" } })),
                )
            }),
        )
        .route(
            "/drive/v3/files/:id",
            patch(move |AxumPath(id): AxumPath<String>| {
                let fail = Arc::clone(&fail_trash_c);
                async move {
                    if fail.load(Ordering::SeqCst) {
                        return (
                            StatusCode::BAD_REQUEST,
                            Json(serde_json::json!({ "error": { "message": "trash failed" } })),
                        );
                    }
                    (
                        StatusCode::OK,
                        Json(serde_json::json!({ "id": id, "trashed": true })),
                    )
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_rb");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    // Inject a SQLite delete failure so commit_cloud_transfer_batch fails during rollback.
    let leftover = test_node("drv_rb", "rb_root", "dst_dir", "Partial", true);
    db.upsert_nodes_batch(&[leftover]).await.unwrap();
    let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
    raw_conn
        .execute_batch(
            "CREATE TRIGGER fail_gd_nodes_del BEFORE DELETE ON gd_nodes
             BEGIN SELECT RAISE(ABORT, 'injected sqlite cleanup error'); END;",
        )
        .unwrap();
    let rolled_back = rollback_partial_folder_copy(&coord, "drv_rb", "rb_root", true).await;
    assert!(
        !rolled_back,
        "rollback must return false when untokenized SQLite cleanup fails"
    );
    raw_conn
        .execute_batch("DROP TRIGGER fail_gd_nodes_del;")
        .unwrap();
    drop(raw_conn);

    // Force cloud trash failure so copy_cloud_items_batch keeps new_root and emits Rclone hint.
    fail_trash.store(true, Ordering::SeqCst);
    let ctx = CloudTransferContext {
        dst_drive: drive.clone(),
        dst_write_pool: CloudWritePool {
            drive_id: drive.drive_id.clone(),
            accts: vec![acc],
            pool_key: "pool_rb".into(),
            strategy: PoolScheduleStrategy::RoundRobin,
            cooldown_secs: 1,
        },
        src_trash_pool: None,
        dst_fid: "dst_dir".into(),
        same_drive: true,
    };
    let nodes_map = HashMap::from([(
        src_dir.id.clone(),
        (src_dir.clone(), Some("/CopyDrive/Season1".to_string())),
    )]);
    let mut hints = Vec::new();
    let mut out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    copy_cloud_items_batch(
        &coord,
        &ctx,
        std::slice::from_ref(&src_dir.id),
        &nodes_map,
        &mut hints,
        &mut out,
    )
    .await;

    assert_eq!(out.failed, 1);
    assert!(
        out.errors.iter().any(|e| e.contains("未能回滚")),
        "expected unrolled rollback warning in errors: {:?}",
        out.errors
    );
    assert!(
        hints
            .iter()
            .any(|h| h.path == "/CopyDrive/Dest/Season1" && h.is_dir && !h.is_deleted),
        "expected untokenized Rclone refresh hint for leftover root, got {:?}",
        hints
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_rollback_partial_folder_copy_returns_false_for_missing_or_readonly_drive() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("copy_rollback_edge.db")).unwrap();
    let mut ro_acc = test_account("acc_ro");
    ro_acc.read_only_lock = true;
    let drive = test_drive("drv_ro", &ro_acc.id);
    db.upsert_account(&ro_acc).await.unwrap();
    db.upsert_drive(&drive).await.unwrap();

    let gdrive = GoogleDriveHub::new("", 1000.0).unwrap();
    let coord = SyncCoordinator::new(db, gdrive, IntegrationDispatcher::new().unwrap());

    assert!(
        !rollback_partial_folder_copy(&coord, "drv_missing", "root_1", false).await,
        "missing drive must return false without panicking"
    );

    assert!(
        !rollback_partial_folder_copy(&coord, "drv_ro", "root_2", false).await,
        "read-only drive with no trashable accounts must skip rollback and return false"
    );
    assert!(
        coord
            .log_ring
            .lock()
            .iter()
            .any(|e| e.level == "WARN" && e.message.contains("无可回收权限账号")),
        "expected WARN log when skipping rollback on read-only drive"
    );

    coord.shutdown_log_writer().await;
}
