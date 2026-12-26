use super::super::super::*;
use super::super::*;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::models::*;
use std::sync::Arc;

#[tokio::test]
async fn test_copy_cloud_folder_recursive_403_404_does_not_poison_dst_drive_pool() {
    use axum::{
        extract::Path as AxumPath,
        http::{HeaderMap, StatusCode},
        routing::post,
        Json, Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let db = crate::db::Database::open(&tmp.path().join("fm_no_poison.db")).unwrap();

    let make_acc = |id: &str| GoogleAccount {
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
        qps_limit: Some(200.0),
        enabled: true,
        read_only_lock: false,
        created_at: chrono::Utc::now(),
    };

    let acc_w1 = make_acc("acc_w1");
    let acc_w2 = make_acc("acc_w2");
    db.upsert_account(&acc_w1).await.unwrap();
    db.upsert_account(&acc_w2).await.unwrap();

    let pool = AccountPool {
        id: "pool_no_poison".into(),
        name: "NoPoisonPool".into(),
        description: String::new(),
        account_ids: vec![acc_w1.id.clone(), acc_w2.id.clone()],
        strategy: PoolScheduleStrategy::Failover,
        max_concurrency: 4,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let dst_drive = DriveRecord {
        drive_id: "drv_dst".into(),
        drive_name: "DstDrive".into(),
        account_id: acc_w1.id.clone(),
        watch_account_id: String::new(),
        pool_id: pool.id.clone(),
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
    };
    db.upsert_drive(&dst_drive).await.unwrap();

    let src_root = CloudNode {
        id: "src_root".into(),
        drive_id: "drv_src".into(),
        parent_id: "drv_src".into(),
        name: "PartialCopy".into(),
        is_dir: true,
        size: 0,
        mime_type: "application/vnd.google-apps.folder".into(),
        md5_checksum: String::new(),
        modified_time: 0,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    };
    db.upsert_node(&src_root).await.unwrap();
    // One file fails with 403 on acc_w1 (unreadable cross-drive source) and succeeds on acc_w2;
    // another file returns 404 for all accounts (stale externally deleted source file).
    db.upsert_node(&CloudNode {
        id: "src_f_ok".into(),
        drive_id: "drv_src".into(),
        parent_id: src_root.id.clone(),
        name: "ok.mkv".into(),
        is_dir: false,
        size: 256,
        mime_type: "video/x-matroska".into(),
        md5_checksum: String::new(),
        modified_time: 0,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    })
    .await
    .unwrap();
    db.upsert_node(&CloudNode {
        id: "src_f_stale_404".into(),
        drive_id: "drv_src".into(),
        parent_id: src_root.id.clone(),
        name: "deleted.mkv".into(),
        is_dir: false,
        size: 256,
        mime_type: "video/x-matroska".into(),
        md5_checksum: String::new(),
        modified_time: 0,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    })
    .await
    .unwrap();

    let seq = Arc::new(AtomicUsize::new(1));
    let app = Router::new()
        .route(
            "/files",
            post({
                let seq = seq.clone();
                move |Json(body): Json<serde_json::Value>| {
                    let seq = seq.clone();
                    async move {
                        let id = format!("dst_dir_{}", seq.fetch_add(1, Ordering::SeqCst));
                        let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": [parent],
                                "mimeType": "application/vnd.google-apps.folder",
                                "size": "0"
                            })),
                        )
                    }
                }
            }),
        )
        .route(
            "/files/:id/copy",
            post({
                let seq = seq.clone();
                move |AxumPath(src_id): AxumPath<String>,
                      headers: HeaderMap,
                      Json(body): Json<serde_json::Value>| {
                    let seq = seq.clone();
                    async move {
                        let auth = headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if src_id == "src_f_stale_404" {
                            return (
                                StatusCode::NOT_FOUND,
                                Json(serde_json::json!({
                                    "error": {"code": 404, "message": "File not found: src_f_stale_404"}
                                })),
                            );
                        }
                        if auth == "Bearer tok_w1" {
                            return (
                                StatusCode::FORBIDDEN,
                                Json(serde_json::json!({
                                    "error": {"code": 403, "message": "insufficientFilePermissions"}
                                })),
                            );
                        }
                        let id = format!("dst_file_{}", seq.fetch_add(1, Ordering::SeqCst));
                        let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": [parent],
                                "mimeType": "video/x-matroska",
                                "size": "256"
                            })),
                        )
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let gdrive = crate::gdrive::GoogleDriveHub::new("", 200.0).unwrap();
    gdrive.set_test_drive_api_base(format!("http://{}", addr));
    gdrive.seed_test_access_token(&acc_w1.id, "tok_w1");
    gdrive.seed_test_access_token(&acc_w2.id, "tok_w2");
    let coord = SyncCoordinator::new(
        db,
        gdrive,
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    );

    let err = copy_cloud_folder_recursive(&coord, &dst_drive, &acc_w1, &src_root, "dst_parent")
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("404"),
        "expected 404 error from stale source file, got: {}",
        err
    );

    // Both healthy dst_drive accounts must NOT have drv_dst in denied_drives.
    let snaps = coord
        .gdrive
        .pool()
        .get_account_health_snapshots(&[acc_w1.clone(), acc_w2.clone()]);
    for snap in &snaps {
        assert!(
            !snap.denied_drives.contains(&dst_drive.drive_id),
            "account {} must NOT be poisoned in denied_drives for {} after copy_file 403/404: {:?}",
            snap.account_id,
            dst_drive.drive_id,
            snap.denied_drives
        );
    }

    // Confirm subsequent write operations on dst_drive still succeed with acc_w1 and acc_w2.
    let follow_up = coord
        .gdrive
        .pool()
        .create_folder_pooled(
            crate::gdrive::PoolCallCtx {
                candidates: std::slice::from_ref(&acc_w1),
                pool_key: "write:pool_no_poison",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 5,
            },
            &dst_drive.drive_id,
            "dst_parent",
            "StillWritable",
        )
        .await;
    srv_handle.abort();
    assert!(
        follow_up.is_ok(),
        "acc_w1 must remain usable for dst_drive writes after copy_file 403/404: {:?}",
        follow_up
    );

    // Confirm the succeeded file copy (ok.mkv) was drained and persisted to SQLite despite the 404 on deleted.mkv.
    let dst_nodes = coord
        .db
        .list_subtree_files_with_rel_path(&dst_drive.drive_id, "dst_dir_1")
        .await
        .unwrap();
    assert!(
        dst_nodes.iter().any(|(n, _)| n.name == "ok.mkv"),
        "already-succeeded copy ok.mkv should be persisted in SQLite before returning error"
    );
}

#[tokio::test]
async fn test_recursive_folder_copy_20_files_batches_sqlite_writes_per_level() {
    use axum::{extract::Path as AxumPath, http::StatusCode, routing::post, Json, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fm_folder_batch_20.db")).unwrap();

    let acc_w1 = GoogleAccount {
        id: "acc_w1".into(),
        name: "W1".into(),
        email: "w1@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(200.0),
        enabled: true,
        read_only_lock: false,
        created_at: chrono::Utc::now(),
    };
    db.upsert_account(&acc_w1).await.unwrap();

    let dst_drive = DriveRecord {
        drive_id: "drv_dst".into(),
        drive_name: "DstDrive".into(),
        account_id: acc_w1.id.clone(),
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
    };
    db.upsert_drive(&dst_drive).await.unwrap();

    let make_node = |id: &str, parent_id: &str, name: &str, is_dir: bool| CloudNode {
        id: id.into(),
        drive_id: "drv_src".into(),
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
        modified_time: 1,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    let src_root = make_node("src_root", "drv_src", "ShowPack", true);
    let mut seed_nodes = vec![
        src_root.clone(),
        make_node("src_l1_a", "src_root", "Season 1", true),
        make_node("src_l1_b", "src_root", "Season 2", true),
        make_node("src_l2_a", "src_l1_a", "Extras", true),
        make_node("src_l2_b", "src_l1_b", "Extras", true),
    ];
    for i in 0..20usize {
        let parent = if i < 10 { "src_l2_a" } else { "src_l2_b" };
        seed_nodes.push(make_node(
            &format!("src_f_{:02}", i),
            parent,
            &format!("Ep{:02}.mkv", i),
            false,
        ));
    }
    db.upsert_nodes_batch(&seed_nodes).await.unwrap();

    let seq = Arc::new(AtomicUsize::new(1));
    let app = Router::new()
        .route(
            "/drive/v3/files",
            post({
                let seq = seq.clone();
                move |Json(body): Json<serde_json::Value>| {
                    let seq = seq.clone();
                    async move {
                        let id = format!("dst_dir_{}", seq.fetch_add(1, Ordering::SeqCst));
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": body["parents"],
                                "mimeType": "application/vnd.google-apps.folder",
                                "size": "0"
                            })),
                        )
                    }
                }
            }),
        )
        .route(
            "/drive/v3/files/:id/copy",
            post({
                let seq = seq.clone();
                move |AxumPath(_src_id): AxumPath<String>, Json(body): Json<serde_json::Value>| {
                    let seq = seq.clone();
                    async move {
                        let id = format!("dst_file_{}", seq.fetch_add(1, Ordering::SeqCst));
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": body["parents"],
                                "mimeType": "video/x-matroska",
                                "size": "1024"
                            })),
                        )
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_url = format!("http://{}", addr);
    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc_w1.id, "tok_w1");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    db.reset_query_stats();
    let (copied, _new_root) =
        copy_cloud_folder_recursive(&coord, &dst_drive, &acc_w1, &src_root, "drv_dst")
            .await
            .unwrap();
    let qstats = db.query_stats();
    srv_handle.abort();

    assert_eq!(copied, 25, "1 root + 2 L1 + 2 L2 + 20 files = 25");
    assert_eq!(
        qstats.upsert_node_calls, 0,
        "recursive folder copy must not issue per-node upsert_node calls"
    );
    assert_eq!(
        qstats.upsert_nodes_batch_calls, 4,
        "expected 1 batch write per folder level (3 levels) plus 1 for files"
    );
    assert_eq!(qstats.blocking_write_calls, 4);
}

#[tokio::test]
async fn test_cross_drive_folder_copy_and_move_exceed_32_levels_and_300_files() {
    use axum::{
        extract::Path as AxumPath,
        http::StatusCode,
        routing::{patch, post},
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fm_deep_large_folder.db")).unwrap();

    let acc = GoogleAccount {
        id: "acc_fast".into(),
        name: "Fast".into(),
        email: "fast@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(5000.0),
        enabled: true,
        read_only_lock: false,
        created_at: chrono::Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let src_drive = DriveRecord {
        drive_id: "drv_src_big".into(),
        drive_name: "SrcBig".into(),
        account_id: acc.id.clone(),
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
    };
    let dst_drive = DriveRecord {
        drive_id: "drv_dst_big".into(),
        drive_name: "DstBig".into(),
        ..src_drive.clone()
    };
    db.upsert_drive(&src_drive).await.unwrap();
    db.upsert_drive(&dst_drive).await.unwrap();

    let make_node = |id: &str, parent_id: &str, name: &str, is_dir: bool| CloudNode {
        id: id.into(),
        drive_id: "drv_src_big".into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".into()
        } else {
            "video/x-matroska".into()
        },
        is_dir,
        size: if is_dir { 0 } else { 128 },
        md5_checksum: String::new(),
        modified_time: 1,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    let depth = 36usize;
    let total_files = 320usize;
    let mut src_nodes = vec![make_node("src_root", "drv_src_big", "DeepPack", true)];
    let mut parent = "src_root".to_string();
    for lvl in 1..=depth {
        let dir_id = format!("src_lvl_{:02}", lvl);
        src_nodes.push(make_node(&dir_id, &parent, &format!("L{:02}", lvl), true));
        parent = dir_id;
    }
    for i in 0..total_files {
        let target_parent = if i < 10 {
            format!("src_lvl_{:02}", depth)
        } else {
            format!("src_lvl_{:02}", (i % depth) + 1)
        };
        src_nodes.push(make_node(
            &format!("src_file_{:03}", i),
            &target_parent,
            &format!("Ep{:03}.mkv", i),
            false,
        ));
    }
    db.replace_drive_tree(&src_drive, &src_nodes).await.unwrap();
    db.replace_drive_tree(&dst_drive, &[]).await.unwrap();

    let created_dirs = Arc::new(AtomicUsize::new(0));
    let copied_files = Arc::new(AtomicUsize::new(0));
    let trashed_ids = Arc::new(Mutex::new(HashSet::<String>::new()));

    let app = Router::new()
        .route(
            "/drive/v3/files",
            post({
                let dirs = created_dirs.clone();
                move |Json(body): Json<serde_json::Value>| {
                    let dirs = dirs.clone();
                    async move {
                        let seq = dirs.fetch_add(1, Ordering::SeqCst) + 1;
                        let id = format!("dst_dir_{}", seq);
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": body["parents"],
                                "mimeType": "application/vnd.google-apps.folder",
                                "size": "0"
                            })),
                        )
                    }
                }
            }),
        )
        .route(
            "/drive/v3/files/:id/copy",
            post({
                let files = copied_files.clone();
                move |AxumPath(_src_id): AxumPath<String>, Json(body): Json<serde_json::Value>| {
                    let files = files.clone();
                    async move {
                        let seq = files.fetch_add(1, Ordering::SeqCst) + 1;
                        let id = format!("dst_file_{}", seq);
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": body["parents"],
                                "mimeType": "video/x-matroska",
                                "size": "128"
                            })),
                        )
                    }
                }
            }),
        )
        .route(
            "/drive/v3/files/:id",
            patch({
                let trashed = trashed_ids.clone();
                move |AxumPath(id): AxumPath<String>| {
                    let trashed = trashed.clone();
                    async move {
                        trashed.lock().insert(id.clone());
                        (StatusCode::OK, Json(serde_json::json!({ "id": id })))
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_url = format!("http://{}", addr);
    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 5000.0, &base_url, &base_url)
            .unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_fast");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let req = FmTransferReq {
        src_medium: "gdrive".into(),
        src_drive_id: "drv_src_big".into(),
        item_ids: vec!["src_root".into()],
        dst_medium: "gdrive".into(),
        dst_drive_id: "drv_dst_big".into(),
        dst_folder_id: "drv_dst_big".into(),
        dst_path: String::new(),
        delete_source: false,
    };

    let copy_res = transfer_items(&coord, &req, false).await.unwrap();
    assert_eq!(copy_res.succeeded, 1);
    assert_eq!(copy_res.failed, 0);
    assert!(copy_res.errors.is_empty());
    assert_eq!(created_dirs.load(Ordering::SeqCst), 1 + depth);
    assert_eq!(copied_files.load(Ordering::SeqCst), total_files);
    assert!(trashed_ids.lock().is_empty());
    assert!(db.get_node("src_root").await.unwrap().is_some());

    let move_res = transfer_items(&coord, &req, true).await.unwrap();
    srv_handle.abort();

    assert_eq!(move_res.succeeded, 1);
    assert_eq!(move_res.failed, 0);
    assert!(move_res.errors.is_empty());
    assert_eq!(created_dirs.load(Ordering::SeqCst), 2 * (1 + depth));
    assert_eq!(copied_files.load(Ordering::SeqCst), 2 * total_files);
    assert!(trashed_ids.lock().contains("src_root"));
    assert!(db.get_node("src_root").await.unwrap().is_none());
    let dst_rec = db.get_drive("drv_dst_big").await.unwrap().unwrap();
    assert_eq!(dst_rec.total_nodes as usize, 2 * (1 + depth + total_files));
}
