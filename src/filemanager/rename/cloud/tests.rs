use super::reconcile::CloudBatchRenameReconcileGuard;
use super::*;
use crate::db::Database;
use crate::filemanager::types::{FmBatchRenamePreviewRow, FmOpResult};
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::{CloudNode, DriveRecord, GoogleAccount, GoogleAuthType, RcloneTarget};
use axum::{
    extract::Path,
    routing::{get, patch, post},
    Json, Router,
};
use chrono::Utc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[tokio::test]
async fn test_cloud_rename_preserves_tokenized_single_writer_and_updates_untokenized() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("fm_rename_fallback.db")).unwrap();
    let rclone_hits = Arc::new(AtomicUsize::new(0));
    let rclone_hits_c = Arc::clone(&rclone_hits);
    let cas_seq = Arc::new(AtomicUsize::new(0));
    let cas_seq_c = Arc::clone(&cas_seq);
    let db_c = db.clone();

    let app = Router::new()
        .route(
            "/drive/v3/files/:id",
            patch(|Path(id): Path<String>| async move { Json(serde_json::json!({ "id": id })) }),
        )
        .route(
            "/drive/v3/changes",
            get(move || {
                let cas_seq = Arc::clone(&cas_seq_c);
                let db = db_c.clone();
                async move {
                    let seq = cas_seq.fetch_add(1, Ordering::SeqCst) + 1;
                    let bumped = format!("tok_ren_race_{}", seq);
                    let _ = db.refresh_drive_stats_and_token("drv_ren", &bumped).await;
                    Json(serde_json::json!({
                        "newStartPageToken": format!("tok_ren_next_{}", seq),
                        "changes": [{
                            "fileId": "f_cas",
                            "removed": false,
                            "file": {
                                "id": "f_cas",
                                "name": "Cas.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["drv_ren"],
                                "size": "1024",
                                "md5Checksum": "md5_cas",
                                "modifiedTime": "2026-01-01T00:00:00Z",
                                "trashed": false
                            }
                        }]
                    }))
                }
            }),
        )
        .route(
            "/vfs/refresh",
            post(move || {
                let hits = Arc::clone(&rclone_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!({ "result": {} }))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let acc = GoogleAccount {
        id: "acc_ren".into(),
        name: "RenAcc".into(),
        email: "ren@example.com".into(),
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
    db.upsert_drive(&DriveRecord {
        drive_id: "drv_ren".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "RenDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_ren_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    })
    .await
    .unwrap();

    let mk_file = |id: &str, name: &str| CloudNode {
        id: id.into(),
        drive_id: "drv_ren".into(),
        parent_id: "drv_ren".into(),
        name: name.into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 1024,
        md5_checksum: String::new(),
        modified_time: 100,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    db.upsert_nodes_batch(&[
        mk_file("ren_1", "OldOne.mkv"),
        mk_file("ren_2", "OldTwo.mkv"),
    ])
    .await
    .unwrap();

    let mut cfg = db.load_config().unwrap();
    cfg.rclone_targets.push(RcloneTarget {
        id: "rc_ren".into(),
        name: "RC".into(),
        enabled: true,
        host: base_url.clone(),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 10,
        wait_sync: false,
        regex_mappings: vec![],
        mappings: vec![],
    });
    db.save_config(&cfg).await.unwrap();

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_ren");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    // Tokenized drive with CAS exhaustion must leave gd_nodes untouched.
    rename_cloud_item(&coord, "drv_ren", "ren_1", "NewOne.mkv".into())
        .await
        .unwrap();
    assert_eq!(
        db.get_node("ren_1").await.unwrap().unwrap().name,
        "OldOne.mkv"
    );
    assert_eq!(rclone_hits.load(Ordering::SeqCst), 0);

    let row = FmBatchRenamePreviewRow {
        id: "ren_2".into(),
        old_name: "OldTwo.mkv".into(),
        new_name: "NewTwo.mkv".into(),
        changed: true,
        conflict: None,
    };
    let batch_out = execute_cloud_batch_rename(
        &coord,
        "drv_ren",
        &[&row],
        FmOpResult {
            succeeded: 0,
            failed: 0,
            messages: Vec::new(),
            errors: Vec::new(),
        },
    )
    .await
    .unwrap();
    assert_eq!(batch_out.succeeded, 1);
    assert_eq!(
        db.get_node("ren_2").await.unwrap().unwrap().name,
        "OldTwo.mkv"
    );
    assert_eq!(rclone_hits.load(Ordering::SeqCst), 0);

    // Untokenized drive runs locked SQLite fallback and Rclone refresh hints.
    let mut drive = db.get_drive("drv_ren").await.unwrap().unwrap();
    drive.start_page_token = String::new();
    db.upsert_drive(&drive).await.unwrap();

    let before = rclone_hits.load(Ordering::SeqCst);
    rename_cloud_item(&coord, "drv_ren", "ren_1", "NewOne.mkv".into())
        .await
        .unwrap();
    assert_eq!(
        db.get_node("ren_1").await.unwrap().unwrap().name,
        "NewOne.mkv"
    );
    assert!(rclone_hits.load(Ordering::SeqCst) > before);

    let before = rclone_hits.load(Ordering::SeqCst);
    let batch_out_untok = execute_cloud_batch_rename(
        &coord,
        "drv_ren",
        &[&row],
        FmOpResult {
            succeeded: 0,
            failed: 0,
            messages: Vec::new(),
            errors: Vec::new(),
        },
    )
    .await
    .unwrap();
    assert_eq!(batch_out_untok.succeeded, 1);
    assert_eq!(
        db.get_node("ren_2").await.unwrap().unwrap().name,
        "NewTwo.mkv"
    );
    assert!(rclone_hits.load(Ordering::SeqCst) > before);

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_rename_cloud_item_returns_ok_when_reconcile_fails_after_drive_write() {
    use axum::http::StatusCode;

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("fm_rename_reconcile_err.db")).unwrap();

    let app = Router::new()
        .route(
            "/drive/v3/files/:id",
            patch(|Path(id): Path<String>| async move { Json(serde_json::json!({ "id": id })) }),
        )
        .route(
            "/drive/v3/changes",
            get(|| async {
                (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": { "message": "changes unavailable" } })),
                )
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let acc = GoogleAccount {
        id: "acc_ren_err".into(),
        name: "RenErrAcc".into(),
        email: "ren_err@example.com".into(),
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
    db.upsert_drive(&DriveRecord {
        drive_id: "drv_ren_err".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "RenErrDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_ren_err_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 1,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    })
    .await
    .unwrap();
    db.upsert_nodes_batch(&[CloudNode {
        id: "ren_err_1".into(),
        drive_id: "drv_ren_err".into(),
        parent_id: "drv_ren_err".into(),
        name: "OldName.mkv".into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 1024,
        md5_checksum: String::new(),
        modified_time: 100,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }])
    .await
    .unwrap();

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_ren_err");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    rename_cloud_item(&coord, "drv_ren_err", "ren_err_1", "NewName.mkv".into())
        .await
        .expect(
            "rename_cloud_item must succeed when Drive rename committed despite reconcile error",
        );
    assert_eq!(
        db.get_node("ren_err_1").await.unwrap().unwrap().name,
        "OldName.mkv",
        "tokenized gd_nodes must remain untouched when reconcile fails"
    );
    assert!(
        coord
            .log_ring
            .lock()
            .iter()
            .any(|e| e.level == "WARN" && e.message.contains("同步追平失败")),
        "expected WARN log for non-fatal reconcile error"
    );

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_batch_cloud_rename_aborts_on_drop_and_shutdown() {
    use std::time::Duration;

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("fm_batch_rename_cancel.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_brc".into(),
        name: "BrcAcc".into(),
        email: "brc@example.com".into(),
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
    };
    db.upsert_account(&acc).await.unwrap();
    db.upsert_drive(&DriveRecord {
        drive_id: "drv_brc".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "BrcDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 12,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    })
    .await
    .unwrap();

    let mut nodes = Vec::new();
    let mut rows = Vec::new();
    for i in 0..12usize {
        let id = format!("brc_{:02}", i);
        let old_name = format!("Old{:02}.mkv", i);
        let new_name = format!("New{:02}.mkv", i);
        nodes.push(CloudNode {
            id: id.clone(),
            drive_id: "drv_brc".into(),
            parent_id: "drv_brc".into(),
            name: old_name.clone(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024,
            md5_checksum: String::new(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        });
        rows.push(FmBatchRenamePreviewRow {
            id,
            old_name,
            new_name,
            changed: true,
            conflict: None,
        });
    }
    db.upsert_nodes_batch(&nodes).await.unwrap();
    let row_refs: Vec<&FmBatchRenamePreviewRow> = rows.iter().collect();

    let patch_hits = Arc::new(AtomicUsize::new(0));
    let patch_hits_c = Arc::clone(&patch_hits);
    let (entered_tx, mut entered_rx) = tokio::sync::watch::channel(0usize);
    let (release_tx, release_rx) = tokio::sync::watch::channel(false);

    let app = Router::new().route(
        "/drive/v3/files/:id",
        patch(move |Path(id): Path<String>| {
            let hits = Arc::clone(&patch_hits_c);
            let entered = entered_tx.clone();
            let mut rel = release_rx.clone();
            async move {
                let count = hits.fetch_add(1, Ordering::SeqCst) + 1;
                let _ = entered.send(count);
                let _ = rel.wait_for(|&v| v).await;
                Json(serde_json::json!({ "id": id }))
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_brc");

    // Dropping the batch rename future mid-batch aborts queued tasks via JoinSet::drop.
    let coord_drop = SyncCoordinator::new(
        db.clone(),
        gdrive.clone(),
        IntegrationDispatcher::new().unwrap(),
    );
    {
        let fut = execute_cloud_batch_rename(
            &coord_drop,
            "drv_brc",
            &row_refs,
            FmOpResult {
                succeeded: 0,
                failed: 0,
                messages: Vec::new(),
                errors: Vec::new(),
            },
        );
        tokio::pin!(fut);
        tokio::select! {
            _ = &mut fut => panic!("batch rename should wait on release gate"),
            res = entered_rx.wait_for(|&n| n >= 1) => {
                res.unwrap();
            }
        }
    }
    release_tx.send(true).unwrap();
    tokio::time::sleep(Duration::from_millis(80)).await;
    let hits_after_drop = patch_hits.load(Ordering::SeqCst);
    assert!(
        hits_after_drop < rows.len(),
        "dropping batch rename must abort remaining tasks, got {}/{}",
        hits_after_drop,
        rows.len()
    );
    coord_drop.shutdown_log_writer().await;

    // Signalling shutdown_rx mid-batch aborts remaining rename tasks promptly.
    patch_hits.store(0, Ordering::SeqCst);
    release_tx.send(false).unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord_sd = SyncCoordinator::new(db, gdrive, IntegrationDispatcher::new().unwrap())
        .with_shutdown_rx(shutdown_rx);
    let fut = execute_cloud_batch_rename(
        &coord_sd,
        "drv_brc",
        &row_refs,
        FmOpResult {
            succeeded: 0,
            failed: 0,
            messages: Vec::new(),
            errors: Vec::new(),
        },
    );
    tokio::pin!(fut);
    tokio::select! {
        _ = &mut fut => panic!("batch rename should wait before shutdown"),
        res = entered_rx.wait_for(|&n| n >= 1) => {
            res.unwrap();
        }
    }
    shutdown_tx.send(true).unwrap();
    let out = tokio::time::timeout(Duration::from_secs(5), fut)
        .await
        .expect("batch rename must exit promptly on shutdown")
        .unwrap();
    let hits_after_shutdown = patch_hits.load(Ordering::SeqCst);
    assert!(
        hits_after_shutdown < rows.len(),
        "shutdown must abort remaining rename tasks, got {}/{} (succeeded={})",
        hits_after_shutdown,
        rows.len(),
        out.succeeded
    );

    srv.abort();
    coord_sd.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_batch_cloud_rename_drop_reconciles_completed_items_in_background() {
    use std::time::Duration;

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("fm_batch_rename_drop_reconcile.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_brc_rec".into(),
        name: "BrcRecAcc".into(),
        email: "brc_rec@example.com".into(),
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
    };
    db.upsert_account(&acc).await.unwrap();
    db.upsert_drive(&DriveRecord {
        drive_id: "drv_brc_rec".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "BrcRecDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 12,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    })
    .await
    .unwrap();

    let mut nodes = Vec::new();
    let mut rows = Vec::new();
    for i in 0..12usize {
        let id = format!("brc_rec_{:02}", i);
        let old_name = format!("Old{:02}.mkv", i);
        let new_name = format!("New{:02}.mkv", i);
        nodes.push(CloudNode {
            id: id.clone(),
            drive_id: "drv_brc_rec".into(),
            parent_id: "drv_brc_rec".into(),
            name: old_name.clone(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024,
            md5_checksum: String::new(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        });
        rows.push(FmBatchRenamePreviewRow {
            id,
            old_name,
            new_name,
            changed: true,
            conflict: None,
        });
    }
    db.upsert_nodes_batch(&nodes).await.unwrap();
    let row_refs: Vec<&FmBatchRenamePreviewRow> = rows.iter().collect();

    let patch_hits = Arc::new(AtomicUsize::new(0));
    let patch_hits_c = Arc::clone(&patch_hits);
    let rclone_hits = Arc::new(AtomicUsize::new(0));
    let rclone_hits_c = Arc::clone(&rclone_hits);
    let (first_done_tx, mut first_done_rx) = tokio::sync::watch::channel(false);
    let (blocked_tx, mut blocked_rx) = tokio::sync::watch::channel(0usize);
    let blocked_count = Arc::new(AtomicUsize::new(0));
    let blocked_count_c = Arc::clone(&blocked_count);
    let (release_tx, release_rx) = tokio::sync::watch::channel(false);

    let app = Router::new()
        .route(
            "/drive/v3/files/:id",
            patch(move |Path(id): Path<String>| {
                let hits = Arc::clone(&patch_hits_c);
                let first_done = first_done_tx.clone();
                let blocked_cnt = Arc::clone(&blocked_count_c);
                let blocked = blocked_tx.clone();
                let mut rel = release_rx.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    if id == "brc_rec_00" {
                        let _ = first_done.send(true);
                        return Json(serde_json::json!({ "id": id }));
                    }
                    let cur = blocked_cnt.fetch_add(1, Ordering::SeqCst) + 1;
                    let _ = blocked.send(cur);
                    let _ = rel.wait_for(|&v| v).await;
                    Json(serde_json::json!({ "id": id }))
                }
            }),
        )
        .route(
            "/vfs/refresh",
            post(move || {
                let hits = Arc::clone(&rclone_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!({ "result": {} }))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut cfg = db.load_config().unwrap();
    cfg.rclone_targets.push(RcloneTarget {
        id: "rc_brc_rec".into(),
        name: "RC".into(),
        enabled: true,
        host: base_url.clone(),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 10,
        wait_sync: false,
        regex_mappings: vec![],
        mappings: vec![],
    });
    db.save_config(&cfg).await.unwrap();

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_brc_rec");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    {
        let fut = execute_cloud_batch_rename(
            &coord,
            "drv_brc_rec",
            &row_refs,
            FmOpResult {
                succeeded: 0,
                failed: 0,
                messages: Vec::new(),
                errors: Vec::new(),
            },
        );
        tokio::pin!(fut);
        tokio::select! {
            _ = &mut fut => panic!("batch rename should wait on blocked items"),
            _ = async {
                first_done_rx.wait_for(|&done| done).await.unwrap();
                blocked_rx.wait_for(|&n| n >= 1).await.unwrap();
                tokio::time::sleep(Duration::from_millis(40)).await;
            } => {}
        }
    }

    release_tx.send(true).unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let node_name = db.get_node("brc_rec_00").await.unwrap().unwrap().name;
        if node_name == "New00.mkv" && rclone_hits.load(Ordering::SeqCst) >= 1 {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for background reconciliation (name={}, rclone_hits={})",
            node_name,
            rclone_hits.load(Ordering::SeqCst)
        );
        tokio::time::sleep(Duration::from_millis(15)).await;
    }

    let hits_after_drop = patch_hits.load(Ordering::SeqCst);
    assert!(
        hits_after_drop < rows.len(),
        "dropping batch rename mid-batch must abort remaining rename calls, got {}/{}",
        hits_after_drop,
        rows.len()
    );
    assert_eq!(
        db.get_node("brc_rec_00").await.unwrap().unwrap().name,
        "New00.mkv"
    );
    assert_eq!(
        db.get_node("brc_rec_11").await.unwrap().unwrap().name,
        "Old11.mkv"
    );
    assert!(rclone_hits.load(Ordering::SeqCst) >= 1);

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[test]
fn test_cloud_batch_rename_guard_drop_outside_tokio_runtime_does_not_panic() {
    assert!(
        tokio::runtime::Handle::try_current().is_err(),
        "test must run outside an active Tokio runtime"
    );
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("fm_batch_rename_drop_no_rt.db")).unwrap();
    let gdrive =
        GoogleDriveHub::new_with_base_urls("", 1000.0, "http://127.0.0.1:1", "http://127.0.0.1:1")
            .unwrap();
    let coord = SyncCoordinator::new(db, gdrive, IntegrationDispatcher::new().unwrap());

    let mut guard = CloudBatchRenameReconcileGuard::new(&coord, "drv_no_rt".into());
    guard.succeeded_items.push((
        "node_1".into(),
        "Old.mkv".into(),
        "New.mkv".into(),
        None,
        Some("/Old.mkv".into()),
    ));
    drop(guard);
}

#[tokio::test]
async fn test_batch_cloud_rename_drop_during_reconcile_still_reconciles_in_background() {
    use std::time::Duration;

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("fm_batch_rename_drop_during_reconcile.db")).unwrap();
    let acc = GoogleAccount {
        id: "acc_brc_win".into(),
        name: "BrcWinAcc".into(),
        email: "brc_win@example.com".into(),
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
    };
    db.upsert_account(&acc).await.unwrap();
    db.upsert_drive(&DriveRecord {
        drive_id: "drv_brc_win".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "BrcWinDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 1,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    })
    .await
    .unwrap();
    db.upsert_nodes_batch(&[CloudNode {
        id: "brc_win_00".into(),
        drive_id: "drv_brc_win".into(),
        parent_id: "drv_brc_win".into(),
        name: "Old00.mkv".into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 1024,
        md5_checksum: String::new(),
        modified_time: 100,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }])
    .await
    .unwrap();

    let (renamed_tx, mut renamed_rx) = tokio::sync::watch::channel(false);
    let rclone_hits = Arc::new(AtomicUsize::new(0));
    let rclone_hits_c = Arc::clone(&rclone_hits);
    let app = Router::new()
        .route(
            "/drive/v3/files/:id",
            patch(move |Path(id): Path<String>| {
                let renamed = renamed_tx.clone();
                async move {
                    let _ = renamed.send(true);
                    Json(serde_json::json!({ "id": id }))
                }
            }),
        )
        .route(
            "/vfs/refresh",
            post(move || {
                let hits = Arc::clone(&rclone_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!({ "result": {} }))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut cfg = db.load_config().unwrap();
    cfg.rclone_targets.push(RcloneTarget {
        id: "rc_brc_win".into(),
        name: "RC".into(),
        enabled: true,
        host: base_url.clone(),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 10,
        wait_sync: false,
        regex_mappings: vec![],
        mappings: vec![],
    });
    db.save_config(&cfg).await.unwrap();

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_brc_win");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    let row = FmBatchRenamePreviewRow {
        id: "brc_win_00".into(),
        old_name: "Old00.mkv".into(),
        new_name: "New00.mkv".into(),
        changed: true,
        conflict: None,
    };

    let row_refs = [&row];
    // Hold drive_lock so execute_cloud_batch_rename blocks inside reconcile_succeeded_cloud_renames.
    let drive_lock = coord.lock_for_drive("drv_brc_win");
    let lock_guard = drive_lock.lock().await;
    {
        let fut = execute_cloud_batch_rename(
            &coord,
            "drv_brc_win",
            &row_refs,
            FmOpResult {
                succeeded: 0,
                failed: 0,
                messages: Vec::new(),
                errors: Vec::new(),
            },
        );
        tokio::pin!(fut);
        tokio::select! {
            _ = &mut fut => panic!("batch rename must wait on held drive_lock during reconcile"),
            _ = async {
                renamed_rx.wait_for(|&done| done).await.unwrap();
                tokio::time::sleep(Duration::from_millis(40)).await;
            } => {}
        }
    }
    drop(lock_guard);

    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let node_name = db.get_node("brc_win_00").await.unwrap().unwrap().name;
        if node_name == "New00.mkv" && rclone_hits.load(Ordering::SeqCst) >= 1 {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for drop-guard background reconciliation (name={}, rclone_hits={})",
            node_name,
            rclone_hits.load(Ordering::SeqCst)
        );
        tokio::time::sleep(Duration::from_millis(15)).await;
    }

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[test]
fn test_push_rename_hints_emits_deleted_and_created_entries_for_present_paths() {
    use super::reconcile::push_rename_hints;

    let mut hints = Vec::new();
    push_rename_hints(
        &mut hints,
        Some("/Drive/OldDir".into()),
        Some("/Drive/NewDir".into()),
        true,
    );
    push_rename_hints(&mut hints, Some("/Drive/OnlyOld.mkv".into()), None, false);
    push_rename_hints(&mut hints, None, Some("/Drive/OnlyNew.mkv".into()), false);
    push_rename_hints(&mut hints, None, None, false);

    assert_eq!(hints.len(), 4);
    assert_eq!(hints[0].path, "/Drive/OldDir");
    assert!(hints[0].is_dir && hints[0].is_deleted);
    assert_eq!(hints[1].path, "/Drive/NewDir");
    assert!(hints[1].is_dir && !hints[1].is_deleted);
    assert_eq!(hints[2].path, "/Drive/OnlyOld.mkv");
    assert!(!hints[2].is_dir && hints[2].is_deleted);
    assert_eq!(hints[3].path, "/Drive/OnlyNew.mkv");
    assert!(!hints[3].is_dir && !hints[3].is_deleted);
}
