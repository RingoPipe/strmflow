use super::super::super::*;
use super::super::*;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::models::*;
use std::sync::Arc;

#[tokio::test]
async fn test_bulk_same_drive_move_20_items_pooled_concurrent_and_batched_db() {
    use axum::{
        extract::Path as AxumPath,
        http::{HeaderMap, StatusCode},
        routing::patch,
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fm_bulk_move_20.db")).unwrap();

    let make_acc = |id: &str, read_only: bool| GoogleAccount {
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
        read_only_lock: read_only,
        created_at: chrono::Utc::now(),
    };

    let acc_primary = make_acc("acc_primary", true);
    let acc_w1 = make_acc("acc_w1", false);
    let acc_w2 = make_acc("acc_w2", false);
    db.upsert_account(&acc_primary).await.unwrap();
    db.upsert_account(&acc_w1).await.unwrap();
    db.upsert_account(&acc_w2).await.unwrap();

    let pool = AccountPool {
        id: "pool_move_20".into(),
        name: "MovePool20".into(),
        description: String::new(),
        account_ids: vec![acc_w1.id.clone(), acc_w2.id.clone()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 8,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_mv20".into(),
        drive_name: "MoveDrive20".into(),
        account_id: acc_primary.id.clone(),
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
    db.upsert_drive(&drive).await.unwrap();

    let make_node = |id: &str, parent_id: &str, name: &str, is_dir: bool| CloudNode {
        id: id.into(),
        drive_id: "drv_mv20".into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".into()
        } else {
            "video/x-matroska".into()
        },
        is_dir,
        size: if is_dir { 0 } else { 2048 },
        md5_checksum: String::new(),
        modified_time: 1,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    let mut nodes = vec![
        make_node("dir_src", "drv_mv20", "Src", true),
        make_node("dir_dst", "drv_mv20", "Dst", true),
    ];
    let mut item_ids = Vec::with_capacity(20);
    for i in 0..20usize {
        let fid = format!("mv20_file_{:02}", i);
        nodes.push(make_node(
            &fid,
            "dir_src",
            &format!("Ep{:02}.mkv", i),
            false,
        ));
        item_ids.push(fid);
    }
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let seen_tokens = Arc::new(Mutex::new(HashSet::<String>::new()));

    let app = Router::new().route(
        "/drive/v3/files/:id",
        patch({
            let cur = in_flight.clone();
            let mx = max_in_flight.clone();
            let tokens = seen_tokens.clone();
            move |AxumPath(id): AxumPath<String>, headers: HeaderMap| {
                let cur = cur.clone();
                let mx = mx.clone();
                let tokens = tokens.clone();
                async move {
                    let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                    mx.fetch_max(now, Ordering::SeqCst);
                    if let Some(auth) = headers
                        .get(axum::http::header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                    {
                        tokens.lock().insert(auth.to_string());
                    }
                    tokio::time::sleep(Duration::from_millis(40)).await;
                    cur.fetch_sub(1, Ordering::SeqCst);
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
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc_w1.id, "tok_w1");
    gdrive.seed_test_access_token(&acc_w2.id, "tok_w2");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let req = FmTransferReq {
        src_medium: "gdrive".into(),
        src_drive_id: "drv_mv20".into(),
        item_ids: item_ids.clone(),
        dst_medium: "gdrive".into(),
        dst_drive_id: "drv_mv20".into(),
        dst_folder_id: "dir_dst".into(),
        dst_path: String::new(),
        delete_source: false,
    };

    db.reset_query_stats();
    let expected_stream_cap = crate::gdrive::auto_cloud_write_streams(2, 0);
    let res = tokio::time::timeout(Duration::from_secs(10), transfer_items(&coord, &req, true))
        .await
        .expect("20-item pooled move timed out")
        .unwrap();
    let qstats = db.query_stats();
    srv_handle.abort();

    assert_eq!(res.succeeded, 20);
    assert_eq!(res.failed, 0);
    let peak = max_in_flight.load(Ordering::SeqCst);
    assert!(peak > 1, "expected concurrent moves, peak={}", peak);
    assert!(
        peak <= expected_stream_cap,
        "peak {} exceeded auto_cloud_write_streams(2, 0) = {}",
        peak,
        expected_stream_cap
    );
    assert_eq!(
        seen_tokens.lock().len(),
        2,
        "both writable pool accounts must receive move traffic"
    );
    assert_eq!(
        qstats.get_nodes_with_paths_batch_calls, 1,
        "pre-transfer load and ownership verification must execute 1 batched read"
    );
    assert!(
        qstats.get_node_calls <= 1,
        "must not run per-item get_node queries (only dst folder lookup), got {}",
        qstats.get_node_calls
    );
    assert_eq!(
        qstats.blocking_write_calls, 1,
        "20-item same-drive move must execute 1 batched SQLite write transaction"
    );
    assert_eq!(qstats.commit_cloud_transfer_batch_calls, 1);

    for fid in &item_ids {
        let node = db.get_node(fid).await.unwrap().unwrap();
        assert_eq!(node.parent_id, "dir_dst");
    }
}

#[tokio::test]
async fn test_bulk_single_file_copy_20_items_pooled_concurrent_and_batched_db() {
    use axum::{
        extract::Path as AxumPath,
        http::{HeaderMap, StatusCode},
        routing::post,
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fm_bulk_copy_20.db")).unwrap();

    let make_acc = |id: &str, read_only: bool| GoogleAccount {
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
        read_only_lock: read_only,
        created_at: chrono::Utc::now(),
    };

    let acc_primary = make_acc("acc_primary", true);
    let acc_w1 = make_acc("acc_w1", false);
    let acc_w2 = make_acc("acc_w2", false);
    db.upsert_account(&acc_primary).await.unwrap();
    db.upsert_account(&acc_w1).await.unwrap();
    db.upsert_account(&acc_w2).await.unwrap();

    let pool = AccountPool {
        id: "pool_copy_20".into(),
        name: "CopyPool20".into(),
        description: String::new(),
        account_ids: vec![acc_w1.id.clone(), acc_w2.id.clone()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 8,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let src_drive = DriveRecord {
        drive_id: "drv_src20".into(),
        drive_name: "SrcDrive20".into(),
        account_id: acc_primary.id.clone(),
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
        drive_id: "drv_dst20".into(),
        drive_name: "DstDrive20".into(),
        account_id: acc_primary.id.clone(),
        pool_id: pool.id.clone(),
        ..src_drive.clone()
    };
    db.upsert_drive(&src_drive).await.unwrap();
    db.upsert_drive(&dst_drive).await.unwrap();

    let mut src_nodes = Vec::with_capacity(20);
    let mut item_ids = Vec::with_capacity(20);
    for i in 0..20usize {
        let fid = format!("cp20_file_{:02}", i);
        src_nodes.push(CloudNode {
            id: fid.clone(),
            drive_id: "drv_src20".into(),
            parent_id: "drv_src20".into(),
            name: format!("Movie{:02}.mkv", i),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 4096,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        });
        item_ids.push(fid);
    }
    db.replace_drive_tree(&src_drive, &src_nodes).await.unwrap();
    db.replace_drive_tree(
        &dst_drive,
        &[CloudNode {
            id: "dst_folder_20".into(),
            drive_id: "drv_dst20".into(),
            parent_id: "drv_dst20".into(),
            name: "Dest".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }],
    )
    .await
    .unwrap();

    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let next_id = Arc::new(AtomicUsize::new(1));
    let seen_tokens = Arc::new(Mutex::new(HashSet::<String>::new()));

    let app = Router::new().route(
        "/drive/v3/files/:id/copy",
        post({
            let cur = in_flight.clone();
            let mx = max_in_flight.clone();
            let seq = next_id.clone();
            let tokens = seen_tokens.clone();
            move |AxumPath(_id): AxumPath<String>,
                  headers: HeaderMap,
                  Json(body): Json<serde_json::Value>| {
                let cur = cur.clone();
                let mx = mx.clone();
                let seq = seq.clone();
                let tokens = tokens.clone();
                async move {
                    let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                    mx.fetch_max(now, Ordering::SeqCst);
                    if let Some(auth) = headers
                        .get(axum::http::header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                    {
                        tokens.lock().insert(auth.to_string());
                    }
                    tokio::time::sleep(Duration::from_millis(40)).await;
                    let new_id = format!("dst_cp20_{}", seq.fetch_add(1, Ordering::SeqCst));
                    cur.fetch_sub(1, Ordering::SeqCst);
                    (
                        StatusCode::OK,
                        Json(serde_json::json!({
                            "id": new_id,
                            "name": body["name"],
                            "parents": body["parents"],
                            "mimeType": "video/x-matroska",
                            "size": "4096"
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
    gdrive.seed_test_access_token(&acc_w2.id, "tok_w2");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let req = FmTransferReq {
        src_medium: "gdrive".into(),
        src_drive_id: "drv_src20".into(),
        item_ids,
        dst_medium: "gdrive".into(),
        dst_drive_id: "drv_dst20".into(),
        dst_folder_id: "dst_folder_20".into(),
        dst_path: String::new(),
        delete_source: false,
    };

    db.reset_query_stats();
    let expected_stream_cap = crate::gdrive::auto_cloud_write_streams(2, 0);
    let res = tokio::time::timeout(Duration::from_secs(10), transfer_items(&coord, &req, false))
        .await
        .expect("20-item pooled copy timed out")
        .unwrap();
    let qstats = db.query_stats();
    srv_handle.abort();

    assert_eq!(res.succeeded, 20);
    assert_eq!(res.failed, 0);
    let peak = max_in_flight.load(Ordering::SeqCst);
    assert!(peak > 1, "expected concurrent file copies, peak={}", peak);
    assert!(
        peak <= expected_stream_cap,
        "peak {} exceeded auto_cloud_write_streams(2, 0) = {}",
        peak,
        expected_stream_cap
    );
    assert_eq!(
        seen_tokens.lock().len(),
        2,
        "both writable pool accounts must receive copy traffic"
    );
    assert_eq!(qstats.get_nodes_with_paths_batch_calls, 1);
    assert!(
        qstats.get_node_calls <= 1,
        "must not run per-item get_node queries, got {}",
        qstats.get_node_calls
    );
    assert_eq!(
        qstats.blocking_write_calls, 1,
        "20-file bulk copy must commit all nodes and drive count in 1 SQLite write transaction"
    );
    assert_eq!(qstats.commit_cloud_transfer_batch_calls, 1);

    let dst_children = db
        .browse_children("drv_dst20", "dst_folder_20")
        .await
        .unwrap();
    assert_eq!(dst_children.len(), 20);
    let dst_rec = db.get_drive("drv_dst20").await.unwrap().unwrap();
    assert_eq!(dst_rec.total_nodes, 21);
}

#[tokio::test]
async fn test_cross_drive_move_pooled_trash_and_partial_failure_safety() {
    use axum::{
        extract::Path as AxumPath,
        http::{HeaderMap, StatusCode},
        routing::{patch, post},
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fm_xdrive_move.db")).unwrap();

    let make_acc = |id: &str, read_only: bool| GoogleAccount {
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
        read_only_lock: read_only,
        created_at: chrono::Utc::now(),
    };

    let acc_ro = make_acc("acc_ro", true);
    let acc_dst1 = make_acc("acc_dst1", false);
    let acc_dst2 = make_acc("acc_dst2", false);
    let acc_src1 = make_acc("acc_src1", false);
    let acc_src2 = make_acc("acc_src2", false);
    for a in [&acc_ro, &acc_dst1, &acc_dst2, &acc_src1, &acc_src2] {
        db.upsert_account(a).await.unwrap();
    }

    let dst_pool = AccountPool {
        id: "pool_dst".into(),
        name: "DstPool".into(),
        description: String::new(),
        account_ids: vec![acc_dst1.id.clone(), acc_dst2.id.clone()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 8,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    let src_pool = AccountPool {
        id: "pool_src".into(),
        name: "SrcPool".into(),
        description: String::new(),
        account_ids: vec![acc_src1.id.clone(), acc_src2.id.clone()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 8,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    db.upsert_pool(&dst_pool).await.unwrap();
    db.upsert_pool(&src_pool).await.unwrap();

    let src_drive = DriveRecord {
        drive_id: "drv_src".into(),
        drive_name: "SrcDrive".into(),
        account_id: acc_ro.id.clone(),
        watch_account_id: String::new(),
        pool_id: src_pool.id.clone(),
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
        drive_id: "drv_dst".into(),
        drive_name: "DstDrive".into(),
        account_id: acc_ro.id.clone(),
        pool_id: dst_pool.id.clone(),
        ..src_drive.clone()
    };
    db.upsert_drive(&src_drive).await.unwrap();
    db.upsert_drive(&dst_drive).await.unwrap();

    let mut src_nodes = Vec::new();
    let mut item_ids = Vec::new();
    for i in 0..8usize {
        let fid = format!("src_f_{}", i);
        src_nodes.push(CloudNode {
            id: fid.clone(),
            drive_id: "drv_src".into(),
            parent_id: "drv_src".into(),
            name: format!("File_{}.mkv", i),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        });
        item_ids.push(fid);
    }
    db.replace_drive_tree(&src_drive, &src_nodes).await.unwrap();
    db.replace_drive_tree(&dst_drive, &[]).await.unwrap();

    let trash_tokens = Arc::new(Mutex::new(HashSet::<String>::new()));
    let trashed_ids = Arc::new(Mutex::new(HashSet::<String>::new()));
    let trash_in_flight = Arc::new(AtomicUsize::new(0));
    let trash_max_in_flight = Arc::new(AtomicUsize::new(0));
    let next_id = Arc::new(AtomicUsize::new(1));

    let app = Router::new()
        .route(
            "/drive/v3/files/:id/copy",
            post({
                let seq = next_id.clone();
                move |AxumPath(src_id): AxumPath<String>, Json(body): Json<serde_json::Value>| {
                    let seq = seq.clone();
                    async move {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        if src_id == "src_f_2" || src_id == "src_f_5" {
                            return (
                                StatusCode::BAD_REQUEST,
                                Json(serde_json::json!({
                                    "error": { "code": 400, "message": "simulated copy failure" }
                                })),
                            );
                        }
                        let new_id = format!("dst_f_{}", seq.fetch_add(1, Ordering::SeqCst));
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": new_id,
                                "name": body["name"],
                                "parents": body["parents"],
                                "mimeType": "video/x-matroska",
                                "size": "1024"
                            })),
                        )
                    }
                }
            }),
        )
        .route(
            "/drive/v3/files/:id",
            patch({
                let tokens = trash_tokens.clone();
                let trashed = trashed_ids.clone();
                let cur = trash_in_flight.clone();
                let mx = trash_max_in_flight.clone();
                move |AxumPath(id): AxumPath<String>, headers: HeaderMap| {
                    let tokens = tokens.clone();
                    let trashed = trashed.clone();
                    let cur = cur.clone();
                    let mx = mx.clone();
                    async move {
                        let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                        mx.fetch_max(now, Ordering::SeqCst);
                        if let Some(auth) = headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                        {
                            tokens.lock().insert(auth.to_string());
                        }
                        tokio::time::sleep(Duration::from_millis(35)).await;
                        trashed.lock().insert(id.clone());
                        cur.fetch_sub(1, Ordering::SeqCst);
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
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc_dst1.id, "tok_dst1");
    gdrive.seed_test_access_token(&acc_dst2.id, "tok_dst2");
    gdrive.seed_test_access_token(&acc_src1.id, "tok_src1");
    gdrive.seed_test_access_token(&acc_src2.id, "tok_src2");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let req = FmTransferReq {
        src_medium: "gdrive".into(),
        src_drive_id: "drv_src".into(),
        item_ids,
        dst_medium: "gdrive".into(),
        dst_drive_id: "drv_dst".into(),
        dst_folder_id: "drv_dst".into(),
        dst_path: String::new(),
        delete_source: false,
    };

    db.reset_query_stats();
    let res = transfer_items(&coord, &req, true).await.unwrap();
    let qstats = db.query_stats();
    srv_handle.abort();

    assert_eq!(res.succeeded, 6);
    assert_eq!(res.failed, 2);
    assert_eq!(res.errors.len(), 2);
    assert_eq!(
        qstats.blocking_write_calls, 1,
        "cross-drive move must commit copies, source deletes, and drive counts in 1 transaction"
    );
    assert_eq!(qstats.commit_cloud_transfer_batch_calls, 1);

    assert!(
        trash_max_in_flight.load(Ordering::SeqCst) > 1,
        "source trashing must run concurrently"
    );
    assert_eq!(
        trash_tokens.lock().len(),
        2,
        "source trashing must distribute across both writable source pool accounts"
    );

    let trashed = trashed_ids.lock().clone();
    assert_eq!(trashed.len(), 6);
    assert!(
        !trashed.contains("src_f_2") && !trashed.contains("src_f_5"),
        "failed copies must never be trashed on source drive"
    );
    assert!(
        db.get_node("src_f_2").await.unwrap().is_some(),
        "failed copy source node must remain in SQLite"
    );
    assert!(
        db.get_node("src_f_5").await.unwrap().is_some(),
        "failed copy source node must remain in SQLite"
    );
    assert!(
        db.get_node("src_f_0").await.unwrap().is_none(),
        "trashed source node must be deleted from SQLite"
    );

    let dst_rec = db.get_drive("drv_dst").await.unwrap().unwrap();
    let src_rec = db.get_drive("drv_src").await.unwrap().unwrap();
    assert_eq!(dst_rec.total_nodes, 6);
    assert_eq!(src_rec.total_nodes, 2);
}
