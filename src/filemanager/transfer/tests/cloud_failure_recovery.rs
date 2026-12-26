use super::super::super::*;
use super::super::*;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::models::*;
use std::sync::Arc;

#[tokio::test]
async fn test_cloud_transfer_upfront_auth_and_missing_node_behavior() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fm_auth_missing.db")).unwrap();

    let acc_rw = GoogleAccount {
        id: "acc_rw".into(),
        name: "RW".into(),
        email: "rw@example.com".into(),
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
    let acc_ro = GoogleAccount {
        id: "acc_ro".into(),
        name: "RO".into(),
        email: "ro@example.com".into(),
        read_only_lock: true,
        ..acc_rw.clone()
    };
    db.upsert_account(&acc_rw).await.unwrap();
    db.upsert_account(&acc_ro).await.unwrap();

    let drv_rw = DriveRecord {
        drive_id: "drv_rw".into(),
        drive_name: "RwDrive".into(),
        account_id: acc_rw.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 0,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    let drv_ro = DriveRecord {
        drive_id: "drv_ro".into(),
        drive_name: "RoDrive".into(),
        account_id: acc_ro.id.clone(),
        ..drv_rw.clone()
    };
    db.upsert_drive(&drv_rw).await.unwrap();
    db.upsert_drive(&drv_ro).await.unwrap();

    let ro_node = CloudNode {
        id: "node_in_ro".into(),
        drive_id: "drv_ro".into(),
        parent_id: "drv_ro".into(),
        name: "secret.mkv".into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size: 100,
        md5_checksum: String::new(),
        modified_time: 1,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    db.replace_drive_tree(&drv_ro, &[ro_node]).await.unwrap();
    db.replace_drive_tree(&drv_rw, &[]).await.unwrap();

    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    // Spoofed item belonging to drv_ro when src_drive_id is drv_rw must fail upfront.
    let err = transfer_items(
        &coord,
        &FmTransferReq {
            src_medium: "gdrive".into(),
            src_drive_id: "drv_rw".into(),
            item_ids: vec!["node_in_ro".into()],
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv_rw".into(),
            dst_folder_id: "drv_rw".into(),
            dst_path: String::new(),
            delete_source: false,
        },
        false,
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "cross-drive ownership mismatch must fail with ACCESS_DENIED_PREFIX: {}",
        err
    );

    // Missing node when src_drive_id is non-empty must fail upfront with ACCESS_DENIED_PREFIX.
    let err = transfer_items(
        &coord,
        &FmTransferReq {
            src_medium: "gdrive".into(),
            src_drive_id: "drv_rw".into(),
            item_ids: vec!["nonexistent_id".into()],
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv_rw".into(),
            dst_folder_id: "drv_rw".into(),
            dst_path: String::new(),
            delete_source: false,
        },
        false,
    )
    .await
    .unwrap_err();
    assert!(
        is_access_denied_error(&err.to_string()),
        "missing node with non-empty src_drive_id must fail upfront: {}",
        err
    );

    // Non-mutating copy with empty src_drive_id records missing nodes in out.failed and out.errors.
    let res = transfer_items(
        &coord,
        &FmTransferReq {
            src_medium: "gdrive".into(),
            src_drive_id: String::new(),
            item_ids: vec!["missing_a".into(), "missing_b".into()],
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv_rw".into(),
            dst_folder_id: "drv_rw".into(),
            dst_path: String::new(),
            delete_source: false,
        },
        false,
    )
    .await
    .unwrap();
    assert_eq!(res.succeeded, 0);
    assert_eq!(res.failed, 2);
    assert_eq!(
        res.errors,
        vec![
            "未找到云端节点 missing_a".to_string(),
            "未找到云端节点 missing_b".to_string()
        ]
    );
}

#[tokio::test]
async fn test_stalled_folder_hierarchy_and_unmapped_parent_fail_without_trashing_source() {
    use super::super::cloud_copy::{
        build_folder_file_jobs, create_cloud_folder_levels, FolderCopyPool,
    };
    use axum::{
        extract::Path as AxumPath,
        http::StatusCode,
        routing::{patch, post},
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::collections::{HashMap, HashSet};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fm_stall_unmapped.db")).unwrap();

    let acc = GoogleAccount {
        id: "acc_u".into(),
        name: "U".into(),
        email: "u@example.com".into(),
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
        created_at: chrono::Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let src_drive = DriveRecord {
        drive_id: "drv_src_u".into(),
        drive_name: "SrcU".into(),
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
        drive_id: "drv_dst_u".into(),
        drive_name: "DstU".into(),
        ..src_drive.clone()
    };
    db.upsert_drive(&src_drive).await.unwrap();
    db.upsert_drive(&dst_drive).await.unwrap();

    let make_node = |id: &str, parent_id: &str, name: &str, is_dir: bool| CloudNode {
        id: id.into(),
        drive_id: "drv_src_u".into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".into()
        } else {
            "video/x-matroska".into()
        },
        is_dir,
        size: if is_dir { 0 } else { 100 },
        md5_checksum: String::new(),
        modified_time: 1,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };

    let dir_calls = Arc::new(AtomicUsize::new(0));
    let trashed_ids = Arc::new(Mutex::new(HashSet::<String>::new()));

    let app = Router::new()
        .route(
            "/drive/v3/files",
            post({
                let dir_calls = dir_calls.clone();
                move |Json(body): Json<serde_json::Value>| {
                    let dir_calls = dir_calls.clone();
                    async move {
                        let n = dir_calls.fetch_add(1, Ordering::SeqCst) + 1;
                        if n >= 2 {
                            return (
                                StatusCode::BAD_REQUEST,
                                Json(serde_json::json!({
                                    "error": { "code": 400, "message": "simulated subfolder error" }
                                })),
                            );
                        }
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": format!("dst_root_{}", n),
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
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 500.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_u");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    // Direct check: stalled folder hierarchy with missing parent mapping must error.
    let mut id_map = HashMap::new();
    id_map.insert("src_root".to_string(), "dst_root_1".to_string());
    let mut mutated_count = 1usize;
    let pool = FolderCopyPool {
        dst_drive_id: "drv_dst_u",
        write_accts: std::slice::from_ref(&acc),
        pool_key: "write:direct",
        strategy: PoolScheduleStrategy::Failover,
        cooldown_secs: 5,
        persist_to_db: false,
    };
    let stall_err = create_cloud_folder_levels(
        &coord,
        &pool,
        vec![make_node("orphan_dir", "missing_parent", "Orphan", true)],
        2,
        &mut id_map,
        &mut mutated_count,
    )
    .await
    .unwrap_err();
    assert!(
        stall_err.to_string().contains("停滞"),
        "expected stall error, got: {}",
        stall_err
    );

    // Direct check: file with unmapped parent_id must fail before any file copy runs.
    let unmapped_err = build_folder_file_jobs(
        vec![make_node(
            "orphan_file",
            "missing_parent",
            "Orphan.mkv",
            false,
        )],
        &id_map,
    )
    .unwrap_err();
    assert!(
        unmapped_err.to_string().contains("missing_parent"),
        "expected unmapped parent error, got: {}",
        unmapped_err
    );

    // End-to-end cross-drive move when subfolder creation fails must leave source untrashed.
    let src_nodes = vec![
        make_node("src_root", "drv_src_u", "Pack", true),
        make_node("src_sub", "src_root", "Sub", true),
        make_node("src_file", "src_sub", "Ep01.mkv", false),
    ];
    db.replace_drive_tree(&src_drive, &src_nodes).await.unwrap();
    db.replace_drive_tree(&dst_drive, &[]).await.unwrap();

    let req = FmTransferReq {
        src_medium: "gdrive".into(),
        src_drive_id: "drv_src_u".into(),
        item_ids: vec!["src_root".into()],
        dst_medium: "gdrive".into(),
        dst_drive_id: "drv_dst_u".into(),
        dst_folder_id: "drv_dst_u".into(),
        dst_path: String::new(),
        delete_source: false,
    };
    let res = transfer_items(&coord, &req, true).await.unwrap();
    srv_handle.abort();

    assert_eq!(res.succeeded, 0);
    assert_eq!(res.failed, 1);
    assert_eq!(res.errors.len(), 1);
    assert!(
        !trashed_ids.lock().contains("src_root"),
        "source folder must remain untrashed when folder copy fails"
    );
    assert!(
        trashed_ids.lock().contains("dst_root_1"),
        "partial destination root must be rolled back"
    );
    assert!(db.get_node("src_root").await.unwrap().is_some());
    assert!(db.get_node("dst_root_1").await.unwrap().is_none());
}

#[tokio::test]
async fn test_mid_copy_failure_rolls_back_and_reconciles_tokenized_drive() {
    use axum::{
        extract::Path as AxumPath,
        http::StatusCode,
        routing::{get, patch, post},
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fm_rollback_reconcile.db")).unwrap();

    let acc = GoogleAccount {
        id: "acc_tok".into(),
        name: "Tok".into(),
        email: "tok@example.com".into(),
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
        created_at: chrono::Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let src_drive = DriveRecord {
        drive_id: "drv_src_tok".into(),
        drive_name: "SrcTok".into(),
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
        drive_id: "drv_dst_tok".into(),
        drive_name: "DstTok".into(),
        start_page_token: "tok_100".into(),
        ..src_drive.clone()
    };
    db.upsert_drive(&src_drive).await.unwrap();
    db.upsert_drive(&dst_drive).await.unwrap();

    let make_node = |id: &str, parent_id: &str, name: &str, is_dir: bool| CloudNode {
        id: id.into(),
        drive_id: "drv_src_tok".into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".into()
        } else {
            "video/x-matroska".into()
        },
        is_dir,
        size: if is_dir { 0 } else { 512 },
        md5_checksum: String::new(),
        modified_time: 1,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let src_nodes = vec![
        make_node("src_root", "drv_src_tok", "Season1", true),
        make_node("src_f_ok", "src_root", "Ep01.mkv", false),
        make_node("src_f_fail", "src_root", "Ep02.mkv", false),
    ];
    db.replace_drive_tree(&src_drive, &src_nodes).await.unwrap();
    db.replace_drive_tree(&dst_drive, &[]).await.unwrap();

    let seq = Arc::new(AtomicUsize::new(0));
    let trashed_ids = Arc::new(Mutex::new(HashSet::<String>::new()));
    let changes_calls = Arc::new(AtomicUsize::new(0));

    let app = Router::new()
        .route(
            "/drive/v3/files",
            post({
                let seq = seq.clone();
                move |Json(body): Json<serde_json::Value>| {
                    let seq = seq.clone();
                    async move {
                        let id = format!("dst_root_{}", seq.fetch_add(1, Ordering::SeqCst) + 1);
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
                move |AxumPath(src_id): AxumPath<String>, Json(body): Json<serde_json::Value>| {
                    let seq = seq.clone();
                    async move {
                        if src_id == "src_f_fail" {
                            return (
                                StatusCode::BAD_REQUEST,
                                Json(serde_json::json!({
                                    "error": { "code": 400, "message": "simulated mid-copy failure" }
                                })),
                            );
                        }
                        let id = format!("dst_file_{}", seq.fetch_add(1, Ordering::SeqCst) + 1);
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": body["parents"],
                                "mimeType": "video/x-matroska",
                                "size": "512"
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
        )
        .route(
            "/drive/v3/changes",
            get({
                let changes_calls = changes_calls.clone();
                move || {
                    let changes_calls = changes_calls.clone();
                    async move {
                        changes_calls.fetch_add(1, Ordering::SeqCst);
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "changes": [],
                                "newStartPageToken": "tok_101"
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
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 500.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_t");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let req = FmTransferReq {
        src_medium: "gdrive".into(),
        src_drive_id: "drv_src_tok".into(),
        item_ids: vec!["src_root".into()],
        dst_medium: "gdrive".into(),
        dst_drive_id: "drv_dst_tok".into(),
        dst_folder_id: "drv_dst_tok".into(),
        dst_path: String::new(),
        delete_source: false,
    };

    let res = transfer_items(&coord, &req, true).await.unwrap();
    srv_handle.abort();

    assert_eq!(res.succeeded, 0);
    assert_eq!(res.failed, 1);
    assert_eq!(res.errors.len(), 1);
    assert!(
        !trashed_ids.lock().contains("src_root"),
        "source folder must remain untrashed after mid-copy failure"
    );
    assert!(
        trashed_ids.lock().contains("dst_root_1"),
        "destination rollback must trash created new_root folder"
    );
    assert!(
        changes_calls.load(Ordering::SeqCst) >= 1,
        "reconcile_drive_after_cloud_mutation must run on tokenized drive after partial writes"
    );
    let updated_dst = db.get_drive("drv_dst_tok").await.unwrap().unwrap();
    assert_eq!(updated_dst.start_page_token, "tok_101");
    assert!(db.get_node("src_root").await.unwrap().is_some());
}

#[tokio::test]
async fn test_source_trash_failure_records_failure_without_incrementing_succeeded() {
    use axum::{
        extract::Path as AxumPath,
        http::StatusCode,
        routing::{patch, post},
        Json, Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("fm_trash_fail_acct.db")).unwrap();

    let acc = GoogleAccount {
        id: "acc_tf".into(),
        name: "TF".into(),
        email: "tf@example.com".into(),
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
        created_at: chrono::Utc::now(),
    };
    db.upsert_account(&acc).await.unwrap();

    let src_drive = DriveRecord {
        drive_id: "drv_src_tf".into(),
        drive_name: "SrcTF".into(),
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
        drive_id: "drv_dst_tf".into(),
        drive_name: "DstTF".into(),
        ..src_drive.clone()
    };
    db.upsert_drive(&src_drive).await.unwrap();
    db.upsert_drive(&dst_drive).await.unwrap();

    let make_node = |id: &str, parent_id: &str, name: &str, is_dir: bool| CloudNode {
        id: id.into(),
        drive_id: "drv_src_tf".into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: if is_dir {
            "application/vnd.google-apps.folder".into()
        } else {
            "video/x-matroska".into()
        },
        is_dir,
        size: if is_dir { 0 } else { 256 },
        md5_checksum: String::new(),
        modified_time: 1,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    };
    let src_nodes = vec![
        make_node("src_folder", "drv_src_tf", "Show", true),
        make_node("src_inner_file", "src_folder", "Ep01.mkv", false),
        make_node("src_top_file", "drv_src_tf", "Movie.mkv", false),
    ];
    db.replace_drive_tree(&src_drive, &src_nodes).await.unwrap();
    db.replace_drive_tree(&dst_drive, &[]).await.unwrap();

    let seq = Arc::new(AtomicUsize::new(0));
    let app = Router::new()
        .route(
            "/drive/v3/files",
            post({
                let seq = seq.clone();
                move |Json(body): Json<serde_json::Value>| {
                    let seq = seq.clone();
                    async move {
                        let id = format!("dst_dir_{}", seq.fetch_add(1, Ordering::SeqCst) + 1);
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
                        let id = format!("dst_file_{}", seq.fetch_add(1, Ordering::SeqCst) + 1);
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": body["parents"],
                                "mimeType": "video/x-matroska",
                                "size": "256"
                            })),
                        )
                    }
                }
            }),
        )
        .route(
            "/drive/v3/files/:id",
            patch(|| async {
                (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({
                        "error": { "code": 400, "message": "simulated source trash rejection" }
                    })),
                )
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_url = format!("http://{}", addr);
    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 500.0, &base_url, &base_url).unwrap();
    gdrive.seed_test_access_token(&acc.id, "tok_tf");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

    let req = FmTransferReq {
        src_medium: "gdrive".into(),
        src_drive_id: "drv_src_tf".into(),
        item_ids: vec!["src_folder".into(), "src_top_file".into()],
        dst_medium: "gdrive".into(),
        dst_drive_id: "drv_dst_tf".into(),
        dst_folder_id: "drv_dst_tf".into(),
        dst_path: String::new(),
        delete_source: false,
    };

    let res = transfer_items(&coord, &req, true).await.unwrap();
    srv_handle.abort();

    assert_eq!(
        res.succeeded, 0,
        "move must not count as succeeded when source trash fails"
    );
    assert_eq!(res.failed, 2);
    assert_eq!(res.errors.len(), 2);
    assert!(
        res.errors
            .iter()
            .all(|e| e.contains("回收源项目失败") && e.contains("simulated source trash rejection")),
        "expected explicit source trash failure messages, got: {:?}",
        res.errors
    );
    assert!(db.get_node("src_folder").await.unwrap().is_some());
    assert!(db.get_node("src_top_file").await.unwrap().is_some());
    let dst_rec = db.get_drive("drv_dst_tf").await.unwrap().unwrap();
    assert_eq!(
        dst_rec.total_nodes, 3,
        "copied destination folder, inner file, and top file must be preserved"
    );
}
