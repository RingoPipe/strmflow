use super::context::{load_and_verify_transfer_nodes, resolve_cloud_transfer_context};
use super::ops::{delete_cloud_items, mkdir_cloud};
use super::transfer::{move_cloud_items_same_drive_batch, transfer_cloud_to_cloud};
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::filemanager::types::{FmOpResult, FmTransferReq};
use crate::models::{
    AccountPool, CloudNode, DriveRecord, GoogleAccount, GoogleAuthType, PoolScheduleStrategy,
};
use axum::{
    extract::Path as AxumPath,
    http::{HeaderMap, StatusCode},
    routing::patch,
    Json, Router,
};
use parking_lot::Mutex;
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn test_same_drive_move_pooled_skips_noop_distributes_and_emits_hints() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("same_drive_move.db")).unwrap();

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
        id: "pool_move".into(),
        name: "MovePool".into(),
        description: String::new(),
        account_ids: vec![acc_w1.id.clone(), acc_w2.id.clone()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 8,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_mv".into(),
        drive_name: "MoveDrive".into(),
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
        drive_id: "drv_mv".into(),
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

    let mut nodes = vec![
        make_node("dir_src", "drv_mv", "Src", true),
        make_node("dir_dst", "drv_mv", "Dst", true),
        make_node("already_in_dst", "dir_dst", "Already.mkv", false),
    ];
    let mut item_ids = vec!["dir_dst".to_string(), "already_in_dst".to_string()];
    for i in 0..8usize {
        let fid = format!("mv_file_{}", i);
        nodes.push(make_node(
            &fid,
            "dir_src",
            &format!("Ep{:02}.mkv", i),
            false,
        ));
        item_ids.push(fid);
    }
    db.replace_drive_tree(&drive, &nodes).await.unwrap();

    let seen_tokens = Arc::new(Mutex::new(HashSet::<String>::new()));
    let moved_ids = Arc::new(Mutex::new(Vec::<String>::new()));
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));

    let app = Router::new().route(
        "/drive/v3/files/:id",
        patch({
            let tokens = seen_tokens.clone();
            let moved = moved_ids.clone();
            let cur = in_flight.clone();
            let mx = max_in_flight.clone();
            move |AxumPath(id): AxumPath<String>, headers: HeaderMap| {
                let tokens = tokens.clone();
                let moved = moved.clone();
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
                    moved.lock().push(id.clone());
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
        src_drive_id: "drv_mv".into(),
        item_ids: item_ids.clone(),
        dst_medium: "gdrive".into(),
        dst_drive_id: "drv_mv".into(),
        dst_folder_id: "dir_dst".into(),
        dst_path: String::new(),
        delete_source: false,
    };
    let ctx = resolve_cloud_transfer_context(&coord, &req, true)
        .await
        .unwrap();
    assert_eq!(ctx.dst_write_pool.accts.len(), 2);

    let nodes_map = load_and_verify_transfer_nodes(&coord, "drv_mv", &req.item_ids, true)
        .await
        .unwrap();
    let mut hints = Vec::new();
    let mut out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    move_cloud_items_same_drive_batch(
        &coord,
        &ctx,
        &req.item_ids,
        &nodes_map,
        &mut hints,
        &mut out,
    )
    .await;
    srv_handle.abort();

    assert_eq!(out.succeeded, 8);
    assert_eq!(out.failed, 0);
    assert_eq!(moved_ids.lock().len(), 8);
    assert!(
        !moved_ids.lock().contains(&"dir_dst".to_string()),
        "self-parent move must be skipped"
    );
    assert!(
        !moved_ids.lock().contains(&"already_in_dst".to_string()),
        "already-in-target move must be skipped"
    );
    assert_eq!(
        seen_tokens.lock().len(),
        2,
        "same-drive moves must distribute across multiple writable pool accounts"
    );
    assert!(
        max_in_flight.load(Ordering::SeqCst) > 1,
        "same-drive moves must run concurrently"
    );

    for i in 0..8usize {
        let fid = format!("mv_file_{}", i);
        let node = db.get_node(&fid).await.unwrap().unwrap();
        assert_eq!(node.parent_id, "dir_dst");
        let old_path = format!("/MoveDrive/Src/Ep{:02}.mkv", i);
        let new_path = format!("/MoveDrive/Dst/Ep{:02}.mkv", i);
        assert!(
            hints.iter().any(|h| h.path == old_path && h.is_deleted),
            "missing old deleted hint for {}",
            old_path
        );
        assert!(
            hints.iter().any(|h| h.path == new_path && !h.is_deleted),
            "missing new created hint for {}",
            new_path
        );
    }
    assert_eq!(hints.len(), 16);
}

#[tokio::test]
async fn test_cloud_mutations_preserve_tokenized_single_writer_and_update_untokenized() {
    use crate::db::Database;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::{GoogleAuthType, RcloneTarget};
    use axum::{
        extract::Path,
        routing::{get, patch, post},
        Json, Router,
    };
    use chrono::Utc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("fm_cloud_fallback.db")).unwrap();
    let rclone_hits = Arc::new(AtomicUsize::new(0));
    let rclone_hits_c = Arc::clone(&rclone_hits);
    let cas_seq = Arc::new(AtomicUsize::new(0));
    let cas_seq_c = Arc::clone(&cas_seq);
    let db_c = db.clone();

    let app = Router::new()
        .route(
            "/drive/v3/files",
            post(|| async {
                Json(serde_json::json!({
                    "id": "new_dir_1",
                    "name": "CreatedDir",
                    "mimeType": "application/vnd.google-apps.folder",
                    "parents": ["drv_fb"],
                    "modifiedTime": "2026-01-01T00:00:00Z",
                    "trashed": false
                }))
            }),
        )
        .route(
            "/drive/v3/files/:id",
            patch(|Path(id): Path<String>| async move {
                Json(serde_json::json!({ "id": id, "trashed": false }))
            }),
        )
        .route(
            "/drive/v3/files/:id/copy",
            post(|| async {
                Json(serde_json::json!({
                    "id": "copied_file_1",
                    "name": "CopyMe.mkv",
                    "mimeType": "video/x-matroska",
                    "parents": ["dir_dst"],
                    "size": "1024",
                    "md5Checksum": "md5_cp",
                    "modifiedTime": "2026-01-01T00:00:00Z",
                    "trashed": false
                }))
            }),
        )
        .route(
            "/drive/v3/changes",
            get(move || {
                let cas_seq = Arc::clone(&cas_seq_c);
                let db = db_c.clone();
                async move {
                    let seq = cas_seq.fetch_add(1, Ordering::SeqCst) + 1;
                    let bumped = format!("tok_fb_race_{}", seq);
                    let _ = db.refresh_drive_stats_and_token("drv_fb", &bumped).await;
                    Json(serde_json::json!({
                        "newStartPageToken": format!("tok_fb_next_{}", seq),
                        "changes": [{
                            "fileId": "f_cas",
                            "removed": false,
                            "file": {
                                "id": "f_cas",
                                "name": "Cas.mkv",
                                "mimeType": "video/x-matroska",
                                "parents": ["drv_fb"],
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
        id: "acc_fb".into(),
        name: "FbAcc".into(),
        email: "fb@example.com".into(),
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
        drive_id: "drv_fb".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "FbDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_fb_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    })
    .await
    .unwrap();

    let mk_node = |id: &str, pid: &str, name: &str, is_dir: bool| CloudNode {
        id: id.into(),
        drive_id: "drv_fb".into(),
        parent_id: pid.into(),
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
    };
    db.upsert_nodes_batch(&[
        mk_node("dir_src", "drv_fb", "Src", true),
        mk_node("dir_dst", "drv_fb", "Dst", true),
        mk_node("f_del", "dir_src", "DeleteMe.mkv", false),
        mk_node("f_mov", "dir_src", "MoveMe.mkv", false),
        mk_node("f_cpy", "dir_src", "CopyMe.mkv", false),
    ])
    .await
    .unwrap();

    let mut cfg = db.load_config().unwrap();
    cfg.rclone_targets.push(RcloneTarget {
        id: "rc_fb".into(),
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
    gdrive.seed_test_access_token(&acc.id, "tok_fb");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    // Tokenized drive with CAS exhaustion must leave gd_nodes untouched.
    let created = mkdir_cloud(&coord, "drv_fb", "drv_fb", "CreatedDir".into())
        .await
        .unwrap();
    assert_eq!(created.id, "new_dir_1");
    assert!(db.get_node("new_dir_1").await.unwrap().is_none());
    assert_eq!(rclone_hits.load(Ordering::SeqCst), 0);

    let del_out = delete_cloud_items(
        &coord,
        "drv_fb",
        &["f_del".into()],
        FmOpResult {
            succeeded: 0,
            failed: 0,
            messages: Vec::new(),
            errors: Vec::new(),
        },
    )
    .await
    .unwrap();
    assert_eq!(del_out.succeeded, 1);
    assert!(db.get_node("f_del").await.unwrap().is_some());
    assert_eq!(rclone_hits.load(Ordering::SeqCst), 0);

    let mv_req = FmTransferReq {
        src_medium: "gdrive".into(),
        src_drive_id: "drv_fb".into(),
        item_ids: vec!["f_mov".into()],
        dst_medium: "gdrive".into(),
        dst_drive_id: "drv_fb".into(),
        dst_folder_id: "dir_dst".into(),
        dst_path: String::new(),
        delete_source: false,
    };
    let mv_out = transfer_cloud_to_cloud(
        &coord,
        &mv_req,
        true,
        FmOpResult {
            succeeded: 0,
            failed: 0,
            messages: Vec::new(),
            errors: Vec::new(),
        },
    )
    .await
    .unwrap();
    assert_eq!(mv_out.succeeded, 1);
    assert_eq!(
        db.get_node("f_mov").await.unwrap().unwrap().parent_id,
        "dir_src"
    );
    assert_eq!(rclone_hits.load(Ordering::SeqCst), 0);

    let cp_req = FmTransferReq {
        item_ids: vec!["f_cpy".into()],
        ..mv_req.clone()
    };
    let cp_out = transfer_cloud_to_cloud(
        &coord,
        &cp_req,
        false,
        FmOpResult {
            succeeded: 0,
            failed: 0,
            messages: Vec::new(),
            errors: Vec::new(),
        },
    )
    .await
    .unwrap();
    assert_eq!(cp_out.succeeded, 1);
    assert!(db.get_node("copied_file_1").await.unwrap().is_none());
    assert_eq!(rclone_hits.load(Ordering::SeqCst), 0);

    // Untokenized drive runs locked SQLite fallback and Rclone refresh hints.
    let mut drive = db.get_drive("drv_fb").await.unwrap().unwrap();
    drive.start_page_token = String::new();
    db.upsert_drive(&drive).await.unwrap();

    let before = rclone_hits.load(Ordering::SeqCst);
    let created_u = mkdir_cloud(&coord, "drv_fb", "drv_fb", "CreatedDir".into())
        .await
        .unwrap();
    assert_eq!(created_u.id, "new_dir_1");
    assert!(db.get_node("new_dir_1").await.unwrap().is_some());
    assert!(rclone_hits.load(Ordering::SeqCst) > before);

    let before = rclone_hits.load(Ordering::SeqCst);
    let del_out_u = delete_cloud_items(
        &coord,
        "drv_fb",
        &["f_del".into()],
        FmOpResult {
            succeeded: 0,
            failed: 0,
            messages: Vec::new(),
            errors: Vec::new(),
        },
    )
    .await
    .unwrap();
    assert_eq!(del_out_u.succeeded, 1);
    assert!(db.get_node("f_del").await.unwrap().is_none());
    assert!(rclone_hits.load(Ordering::SeqCst) > before);

    let before = rclone_hits.load(Ordering::SeqCst);
    let mv_out_u = transfer_cloud_to_cloud(
        &coord,
        &mv_req,
        true,
        FmOpResult {
            succeeded: 0,
            failed: 0,
            messages: Vec::new(),
            errors: Vec::new(),
        },
    )
    .await
    .unwrap();
    assert_eq!(mv_out_u.succeeded, 1);
    assert_eq!(
        db.get_node("f_mov").await.unwrap().unwrap().parent_id,
        "dir_dst"
    );
    assert!(rclone_hits.load(Ordering::SeqCst) > before);

    let before = rclone_hits.load(Ordering::SeqCst);
    let cp_out_u = transfer_cloud_to_cloud(
        &coord,
        &cp_req,
        false,
        FmOpResult {
            succeeded: 0,
            failed: 0,
            messages: Vec::new(),
            errors: Vec::new(),
        },
    )
    .await
    .unwrap();
    assert_eq!(cp_out_u.succeeded, 1);
    assert!(db.get_node("copied_file_1").await.unwrap().is_some());
    assert!(rclone_hits.load(Ordering::SeqCst) > before);

    srv.abort();
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_mkdir_cloud_returns_ok_when_reconcile_fails_after_drive_write() {
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use axum::routing::{get, post};
    use chrono::Utc;

    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("fm_mkdir_reconcile_err.db")).unwrap();

    let app = Router::new()
        .route(
            "/drive/v3/files",
            post(|| async {
                Json(serde_json::json!({
                    "id": "new_dir_reconcile_err",
                    "name": "CreatedDir",
                    "mimeType": "application/vnd.google-apps.folder",
                    "parents": ["drv_mk"],
                    "modifiedTime": "2026-01-01T00:00:00Z",
                    "trashed": false
                }))
            }),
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
        id: "acc_mk".into(),
        name: "MkAcc".into(),
        email: "mk@example.com".into(),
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
        drive_id: "drv_mk".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "MkDrive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_mk_1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    })
    .await
    .unwrap();

    let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_mk");
    let coord = SyncCoordinator::new(db.clone(), gdrive, IntegrationDispatcher::new().unwrap());

    let created = mkdir_cloud(&coord, "drv_mk", "drv_mk", "CreatedDir".into())
        .await
        .expect("mkdir_cloud must succeed when Drive write committed despite reconcile error");
    assert_eq!(created.id, "new_dir_reconcile_err");
    assert_eq!(created.path, "/MkDrive/CreatedDir");
    assert!(
        db.get_node("new_dir_reconcile_err")
            .await
            .unwrap()
            .is_none(),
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
