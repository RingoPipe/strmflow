use super::super::*;
use crate::engine::SyncCoordinator;
use crate::models::*;
use std::sync::Arc;

#[tokio::test]
async fn test_copy_cloud_folder_recursive_pooled_level_parallel_and_bounded() {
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
    let db = crate::db::Database::open(&tmp.path().join("fm_pool_copy.db")).unwrap();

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

    let acc_primary = make_acc("acc_primary", true); // read-only primary; pool accounts should be used
    let acc_w1 = make_acc("acc_w1", false);
    let acc_w2 = make_acc("acc_w2", false);
    db.upsert_account(&acc_primary).await.unwrap();
    db.upsert_account(&acc_w1).await.unwrap();
    db.upsert_account(&acc_w2).await.unwrap();

    let pool = AccountPool {
        id: "pool_copy_w".into(),
        name: "CopyWritePool".into(),
        description: String::new(),
        account_ids: vec![acc_w1.id.clone(), acc_w2.id.clone()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 8,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let dst_drive = DriveRecord {
        drive_id: "drv_dst".into(),
        drive_name: "DstDrive".into(),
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
    db.upsert_drive(&dst_drive).await.unwrap();

    // Seed 3-level source tree in SQLite: root -> 8 level-1 dirs -> 8 level-2 dirs -> 16 files.
    let src_root = CloudNode {
        id: "src_root".into(),
        drive_id: "drv_src".into(),
        parent_id: "drv_src".into(),
        name: "MediaPack".into(),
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

    for i in 0..8usize {
        let l1_id = format!("src_l1_{}", i);
        db.upsert_node(&CloudNode {
            id: l1_id.clone(),
            drive_id: "drv_src".into(),
            parent_id: src_root.id.clone(),
            name: format!("Show_{}", i),
            is_dir: true,
            size: 0,
            mime_type: "application/vnd.google-apps.folder".into(),
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        })
        .await
        .unwrap();

        let l2_id = format!("src_l2_{}", i);
        db.upsert_node(&CloudNode {
            id: l2_id.clone(),
            drive_id: "drv_src".into(),
            parent_id: l1_id,
            name: "Season 1".into(),
            is_dir: true,
            size: 0,
            mime_type: "application/vnd.google-apps.folder".into(),
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        })
        .await
        .unwrap();

        for j in 0..2usize {
            db.upsert_node(&CloudNode {
                id: format!("src_f_{}_{}", i, j),
                drive_id: "drv_src".into(),
                parent_id: l2_id.clone(),
                name: format!("E{:02}.mkv", j + 1),
                is_dir: false,
                size: 1024,
                mime_type: "video/x-matroska".into(),
                md5_checksum: String::new(),
                modified_time: 0,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            })
            .await
            .unwrap();
        }
    }

    // Mock Google Drive API tracking concurrency, parent-before-child ordering, and account distribution.
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let next_id = Arc::new(AtomicUsize::new(1));
    let created_ids = Arc::new(Mutex::new(HashSet::from(["dst_parent".to_string()])));
    let parent_order_violations = Arc::new(AtomicUsize::new(0));
    let seen_tokens = Arc::new(Mutex::new(HashSet::<String>::new()));

    let app = Router::new()
        .route(
            "/files",
            post({
                let cur = in_flight.clone();
                let mx = max_in_flight.clone();
                let seq = next_id.clone();
                let known = created_ids.clone();
                let violations = parent_order_violations.clone();
                let tokens = seen_tokens.clone();
                move |headers: HeaderMap, Json(body): Json<serde_json::Value>| {
                    let cur = cur.clone();
                    let mx = mx.clone();
                    let seq = seq.clone();
                    let known = known.clone();
                    let violations = violations.clone();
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
                        let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                        if !known.lock().contains(&parent) {
                            violations.fetch_add(1, Ordering::SeqCst);
                        }
                        tokio::time::sleep(Duration::from_millis(45)).await;
                        let id = format!("dst_dir_{}", seq.fetch_add(1, Ordering::SeqCst));
                        known.lock().insert(id.clone());
                        cur.fetch_sub(1, Ordering::SeqCst);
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
                let cur = in_flight.clone();
                let mx = max_in_flight.clone();
                let seq = next_id.clone();
                let known = created_ids.clone();
                let violations = parent_order_violations.clone();
                let tokens = seen_tokens.clone();
                move |AxumPath(_src_id): AxumPath<String>,
                      headers: HeaderMap,
                      Json(body): Json<serde_json::Value>| {
                    let cur = cur.clone();
                    let mx = mx.clone();
                    let seq = seq.clone();
                    let known = known.clone();
                    let violations = violations.clone();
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
                        let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                        if !known.lock().contains(&parent) {
                            violations.fetch_add(1, Ordering::SeqCst);
                        }
                        tokio::time::sleep(Duration::from_millis(45)).await;
                        let id = format!("dst_file_{}", seq.fetch_add(1, Ordering::SeqCst));
                        cur.fetch_sub(1, Ordering::SeqCst);
                        (
                            StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": body["name"],
                                "parents": [parent],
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

    let gdrive = crate::gdrive::GoogleDriveHub::new("", 200.0).unwrap();
    gdrive.set_test_drive_api_base(format!("http://{}", addr));
    gdrive.seed_test_access_token(&acc_w1.id, "tok_w1");
    gdrive.seed_test_access_token(&acc_w2.id, "tok_w2");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    let expected_stream_cap = crate::gdrive::auto_cloud_write_streams(2, 0);
    let (copied, new_root) = tokio::time::timeout(
        Duration::from_secs(10),
        copy_cloud_folder_recursive(&coord, &dst_drive, &acc_primary, &src_root, "dst_parent"),
    )
    .await
    .expect("pooled parallel copy timed out")
    .unwrap();
    srv_handle.abort();

    assert_eq!(copied, 33, "expected 1 root + 8 L1 + 8 L2 + 16 files = 33");
    assert_eq!(new_root.name, "MediaPack");
    assert_eq!(
        parent_order_violations.load(Ordering::SeqCst),
        0,
        "every folder and file must reference an already-created parent"
    );
    let peak = max_in_flight.load(Ordering::SeqCst);
    assert!(
        peak > 1,
        "expected parallel folder/file writes, peak={}",
        peak
    );
    assert!(
        peak <= expected_stream_cap,
        "peak in-flight {} exceeded auto_cloud_write_streams(2, 0) = {}",
        peak,
        expected_stream_cap
    );
    {
        let tokens = seen_tokens.lock();
        assert!(
            tokens.contains("Bearer tok_w1") && tokens.contains("Bearer tok_w2"),
            "writes must be distributed across both write-pool accounts, saw: {:?}",
            *tokens
        );
    }

    let persisted = coord
        .db
        .list_subtree_files_with_rel_path(&dst_drive.drive_id, &new_root.id)
        .await
        .unwrap();
    assert_eq!(
        persisted.len(),
        32,
        "expected 32 descendant nodes persisted in SQLite"
    );
}

#[tokio::test]
async fn test_copy_cloud_folder_recursive_respects_read_only_primary_account() {
    let tmp = tempfile::tempdir().unwrap();
    let db = crate::db::Database::open(&tmp.path().join("fm_ro_copy.db")).unwrap();

    let acc_ro = GoogleAccount {
        id: "acc_ro".into(),
        name: "ReadOnlyPrimary".into(),
        email: "ro@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(10.0),
        enabled: true,
        read_only_lock: true,
        created_at: chrono::Utc::now(),
    };
    db.upsert_account(&acc_ro).await.unwrap();

    let dst_drive = DriveRecord {
        drive_id: "drv_ro".into(),
        drive_name: "RODrive".into(),
        account_id: acc_ro.id.clone(),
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
    db.upsert_drive(&dst_drive).await.unwrap();

    let src_root = CloudNode {
        id: "src_root_ro".into(),
        drive_id: "drv_src".into(),
        parent_id: "drv_src".into(),
        name: "Protected".into(),
        is_dir: true,
        size: 0,
        mime_type: "application/vnd.google-apps.folder".into(),
        md5_checksum: String::new(),
        modified_time: 0,
        trashed: false,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
    };

    let coord = SyncCoordinator::new(
        db,
        crate::gdrive::GoogleDriveHub::new("", 10.0).unwrap(),
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    );
    let err = copy_cloud_folder_recursive(&coord, &dst_drive, &acc_ro, &src_root, "dst_parent")
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("无可用可写账号"),
        "expected read-only protection error, got: {}",
        err
    );
}

#[tokio::test]
async fn test_copy_cloud_folder_recursive_cross_drive_filters_source_read_roles() {
    use axum::{
        extract::Path as AxumPath,
        http::{HeaderMap, StatusCode},
        routing::post,
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let tmp = tempfile::tempdir().unwrap();
    let db = crate::db::Database::open(&tmp.path().join("fm_xdrive_roles.db")).unwrap();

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

    let acc_no_src = make_acc("acc_no_src");
    let acc_has_src = make_acc("acc_has_src");
    db.upsert_account(&acc_no_src).await.unwrap();
    db.upsert_account(&acc_has_src).await.unwrap();

    let pool = AccountPool {
        id: "pool_xdrive".into(),
        name: "XDrivePool".into(),
        description: String::new(),
        account_ids: vec![acc_no_src.id.clone(), acc_has_src.id.clone()],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 4,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let dst_drive = DriveRecord {
        drive_id: "drv_dst".into(),
        drive_name: "DstDrive".into(),
        account_id: acc_no_src.id.clone(),
        watch_account_id: String::new(),
        pool_id: pool.id.clone(),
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
    db.upsert_drive(&dst_drive).await.unwrap();

    // acc_no_src cannot read drv_src; acc_has_src can read drv_src.
    db.upsert_account_drive_role(&crate::models::AccountDriveRole {
        account_id: acc_no_src.id.clone(),
        drive_id: "drv_src".into(),
        role: "no_access".into(),
        can_read: false,
        can_upload: false,
        can_trash_move: false,
        error: String::new(),
        checked_at: chrono::Utc::now(),
    })
    .await
    .unwrap();
    db.upsert_account_drive_role(&crate::models::AccountDriveRole {
        account_id: acc_has_src.id.clone(),
        drive_id: "drv_src".into(),
        role: "reader".into(),
        can_read: true,
        can_upload: false,
        can_trash_move: false,
        error: String::new(),
        checked_at: chrono::Utc::now(),
    })
    .await
    .unwrap();

    let src_root = CloudNode {
        id: "src_root".into(),
        drive_id: "drv_src".into(),
        parent_id: "drv_src".into(),
        name: "CrossDriveFolder".into(),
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
    for i in 0..4usize {
        db.upsert_node(&CloudNode {
            id: format!("src_f_{}", i),
            drive_id: "drv_src".into(),
            parent_id: src_root.id.clone(),
            name: format!("movie_{}.mkv", i),
            is_dir: false,
            size: 512,
            mime_type: "video/x-matroska".into(),
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        })
        .await
        .unwrap();
    }

    let copy_tokens = Arc::new(Mutex::new(HashSet::<String>::new()));
    let folder_calls = Arc::new(AtomicUsize::new(0));
    let seq = Arc::new(AtomicUsize::new(1));

    let app = Router::new()
        .route(
            "/files",
            post({
                let fc = folder_calls.clone();
                let seq = seq.clone();
                move |Json(body): Json<serde_json::Value>| {
                    let fc = fc.clone();
                    let seq = seq.clone();
                    async move {
                        fc.fetch_add(1, Ordering::SeqCst);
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
                let tokens = copy_tokens.clone();
                let seq = seq.clone();
                move |AxumPath(_src_id): AxumPath<String>,
                      headers: HeaderMap,
                      Json(body): Json<serde_json::Value>| {
                    let tokens = tokens.clone();
                    let seq = seq.clone();
                    async move {
                        let auth = headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_string();
                        tokens.lock().insert(auth.clone());
                        if auth == "Bearer tok_no_src" {
                            return (
                                StatusCode::NOT_FOUND,
                                Json(serde_json::json!({"error": {"code": 404, "message": "File not found"}})),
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
                                "size": "512"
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
    gdrive.seed_test_access_token(&acc_no_src.id, "tok_no_src");
    gdrive.seed_test_access_token(&acc_has_src.id, "tok_has_src");
    let coord = SyncCoordinator::new(
        db,
        gdrive,
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    );

    let (copied, _) =
        copy_cloud_folder_recursive(&coord, &dst_drive, &acc_no_src, &src_root, "dst_parent")
            .await
            .unwrap();
    assert_eq!(copied, 5, "expected 1 root folder + 4 files copied");
    {
        let tokens = copy_tokens.lock();
        assert!(
            !tokens.contains("Bearer tok_no_src"),
            "account with cached can_read=false on src_drive must not be used for copy_file, saw: {:?}",
            *tokens
        );
        assert!(tokens.contains("Bearer tok_has_src"));
    }

    // Now mark acc_has_src as no_access on drv_src too: copy must bail before creating root folder.
    coord
        .db
        .upsert_account_drive_role(&crate::models::AccountDriveRole {
            account_id: acc_has_src.id.clone(),
            drive_id: "drv_src".into(),
            role: "no_access".into(),
            can_read: false,
            can_upload: false,
            can_trash_move: false,
            error: String::new(),
            checked_at: chrono::Utc::now(),
        })
        .await
        .unwrap();
    let before_folders = folder_calls.load(Ordering::SeqCst);
    let err = copy_cloud_folder_recursive(&coord, &dst_drive, &acc_no_src, &src_root, "dst_parent")
        .await
        .unwrap_err();
    srv_handle.abort();
    assert!(
        err.to_string().contains("读取权限"),
        "expected missing source read permission error, got: {}",
        err
    );
    assert_eq!(
        folder_calls.load(Ordering::SeqCst),
        before_folders,
        "must fail fast before creating orphaned destination folder when no account can read src_drive"
    );
}
