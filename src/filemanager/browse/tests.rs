use super::super::*;
use super::*;
use crate::db::Database;
use crate::models::*;

#[tokio::test]
async fn test_describe_drive_carrier_masks_account_email() {
    let tmp = std::env::temp_dir().join(format!(
        "strmflow_fm_mask_email_{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&tmp).unwrap();
    let db = Database::open(&tmp.join("test.db")).unwrap();
    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    let drive = DriveRecord {
        drive_id: "drv-email-1".into(),
        account_id: "acc-1".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "Media Drive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
    };
    let acc = GoogleAccount {
        id: "acc-1".into(),
        name: "Primary".into(),
        email: "alice.example99@gmail.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rtok".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: true,
        oauth_scopes: String::new(),
        created_at: chrono::Utc::now(),
    };

    let meta = describe_drive_carrier(&coord, &drive, Some(&acc)).await;
    assert_eq!(meta.account_email, "ali***99@gmail.com");
    assert!(!meta.account_email.contains("alice.example99"));

    let unbound = describe_drive_carrier(&coord, &drive, None).await;
    assert!(unbound.account_email.is_empty());

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn storage_media_reports_exists_and_init_local_root_creates_missing_root() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let missing_root = tmp.path().join("fresh_strm_output");
    std::fs::create_dir_all(&data_dir).unwrap();

    let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.strm_defaults.default_strm_output_root = missing_root.to_string_lossy().to_string();
    db.save_config(&cfg).await.unwrap();

    let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);
    let media = list_storage_media(&coord).await.unwrap();
    let default_strm = media
        .iter()
        .find(|m| m.id == "default-strm")
        .expect("default-strm medium should exist in list");
    assert!(
        !default_strm.exists,
        "missing default STRM root must report exists = false"
    );

    let created = init_local_root(&coord, &default_strm.root_path)
        .await
        .unwrap();
    assert!(!created.is_empty());
    assert!(missing_root.exists() && missing_root.is_dir());

    let media_after = list_storage_media(&coord).await.unwrap();
    let default_strm_after = media_after
        .iter()
        .find(|m| m.id == "default-strm")
        .expect("default-strm medium should exist after init");
    assert!(
        default_strm_after.exists,
        "initialized default STRM root must report exists = true"
    );

    // Unconfigured paths must be rejected
    let unconfigured = tmp.path().join("unconfigured_dir");
    let err = init_local_root(&coord, &unconfigured.to_string_lossy())
        .await
        .unwrap_err();
    assert!(err.to_string().contains(ACCESS_DENIED_PREFIX));
    assert!(!unconfigured.exists());
}

#[tokio::test]
async fn test_preview_file_bounds_oversized_local_text_and_sets_editable() {
    const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&root_dir).unwrap();

    let big_file = root_dir.join("huge.log");
    let mut big_data = vec![b'A'; MAX_TEXT_BYTES];
    big_data.extend_from_slice(&vec![b'B'; 4096]);
    std::fs::write(&big_file, &big_data).unwrap();

    let small_file = root_dir.join("small.txt");
    std::fs::write(&small_file, b"hello strmflow").unwrap();

    let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r1".into(),
        name: "Media".into(),
        path: root_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();
    let coord = SyncCoordinator::new(
        db,
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    );

    let big_resp = preview_file(
        &coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: big_file.to_string_lossy().to_string(),
        },
    )
    .await
    .unwrap();
    assert_eq!(big_resp.preview_kind, "text");
    assert_eq!(big_resp.size, big_data.len() as i64);
    assert_eq!(big_resp.content.len(), MAX_TEXT_BYTES);
    assert!(
        !big_resp.editable,
        "oversized text file must not be editable"
    );
    assert!(big_resp.content.bytes().all(|b| b == b'A'));

    let small_resp = preview_file(
        &coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: small_file.to_string_lossy().to_string(),
        },
    )
    .await
    .unwrap();
    assert_eq!(small_resp.preview_kind, "text");
    assert_eq!(small_resp.content, "hello strmflow");
    assert!(small_resp.editable, "small text file must be editable");
}

#[tokio::test]
async fn test_open_raw_stream_local_streaming_and_32mb_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let root_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&root_dir).unwrap();

    // 200 KiB PNG file (> 3x 64 KiB stream chunks)
    let img_path = root_dir.join("poster.png");
    let img_bytes: Vec<u8> = (0..(200 * 1024)).map(|i| (i % 251) as u8).collect();
    std::fs::write(&img_path, &img_bytes).unwrap();

    // Sparse > 32 MB file to verify limit enforcement without allocating 32 MB in RAM
    let huge_path = root_dir.join("oversized.jpg");
    let huge_f = std::fs::File::create(&huge_path).unwrap();
    huge_f.set_len(32 * 1024 * 1024 + 1).unwrap();

    let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r1".into(),
        name: "Media".into(),
        path: root_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();
    let coord = SyncCoordinator::new(
        db,
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    );

    let (body, ctype) = open_raw_stream(
        &coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: img_path.to_string_lossy().to_string(),
        },
    )
    .await
    .unwrap();
    assert_eq!(ctype, "image/png");
    let collected = axum::body::to_bytes(body, 1024 * 1024).await.unwrap();
    assert_eq!(collected.as_ref(), img_bytes.as_slice());

    let err = open_raw_stream(
        &coord,
        &FmPreviewQuery {
            medium: "local".into(),
            drive_id: String::new(),
            item_id: huge_path.to_string_lossy().to_string(),
        },
    )
    .await
    .expect_err("files over 32MB must be rejected");
    assert!(err.to_string().contains("32MB"));
}

#[derive(Clone, Copy)]
enum SaveFaultKind {
    Forbidden403,
    RateLimit429,
    AuthDead401,
}

fn save_fault_response(
    kind: SaveFaultKind,
) -> (axum::http::StatusCode, axum::Json<serde_json::Value>) {
    match kind {
        SaveFaultKind::Forbidden403 => (
            axum::http::StatusCode::FORBIDDEN,
            axum::Json(serde_json::json!({
                "error": { "code": 403, "message": "insufficientFilePermissions" }
            })),
        ),
        SaveFaultKind::RateLimit429 => (
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            axum::Json(serde_json::json!({
                "error": { "code": 429, "message": "rateLimitExceeded" }
            })),
        ),
        SaveFaultKind::AuthDead401 => (
            axum::http::StatusCode::UNAUTHORIZED,
            axum::Json(serde_json::json!({
                "error": { "code": 401, "message": "Invalid Credentials" }
            })),
        ),
    }
}

async fn setup_save_failover_env(
    db: &Database,
    base_url: &str,
) -> (SyncCoordinator, GoogleAccount, GoogleAccount) {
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
        qps_limit: Some(500.0),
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
        id: "pool_save".into(),
        name: "SavePool".into(),
        description: String::new(),
        account_ids: vec![acc_w1.id.clone(), acc_w2.id.clone()],
        strategy: PoolScheduleStrategy::Failover,
        max_concurrency: 4,
        cooldown_base_secs: 5,
        created_at: chrono::Utc::now(),
    };
    db.upsert_pool(&pool).await.unwrap();

    let drive = DriveRecord {
        drive_id: "drv_save".into(),
        drive_name: "SaveDrive".into(),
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
    db.replace_drive_tree(
        &drive,
        &[CloudNode {
            id: "note_1".into(),
            drive_id: "drv_save".into(),
            parent_id: "drv_save".into(),
            name: "note.txt".into(),
            mime_type: "text/plain".into(),
            is_dir: false,
            size: 5,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }],
    )
    .await
    .unwrap();

    let gdrive =
        crate::gdrive::GoogleDriveHub::new_with_base_urls("", 500.0, base_url, base_url).unwrap();
    gdrive.set_retry_backoff_ms(0);
    gdrive.seed_test_access_token(&acc_w1.id, "tok_w1");
    gdrive.seed_test_access_token(&acc_w2.id, "tok_w2");
    let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
    (
        SyncCoordinator::new(db.clone(), gdrive, dispatcher),
        acc_w1,
        acc_w2,
    )
}

async fn run_save_cloud_fault_case(fault: SaveFaultKind) {
    use axum::{
        extract::Path as AxumPath,
        http::HeaderMap,
        routing::{patch, post},
        Json, Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("save_fault.db")).unwrap();
    let w1_hits = Arc::new(AtomicUsize::new(0));
    let w2_hits = Arc::new(AtomicUsize::new(0));

    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                (
                    axum::http::StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "invalid_grant" })),
                )
            }),
        )
        .route(
            "/upload/drive/v3/files/:id",
            patch({
                let w1_hits = w1_hits.clone();
                let w2_hits = w2_hits.clone();
                move |AxumPath(id): AxumPath<String>, headers: HeaderMap| {
                    let w1_hits = w1_hits.clone();
                    let w2_hits = w2_hits.clone();
                    async move {
                        let auth = headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if auth == "Bearer tok_w1" {
                            w1_hits.fetch_add(1, Ordering::SeqCst);
                            return save_fault_response(fault);
                        }
                        w2_hits.fetch_add(1, Ordering::SeqCst);
                        (
                            axum::http::StatusCode::OK,
                            Json(serde_json::json!({
                                "id": id,
                                "name": "note.txt",
                                "parents": ["drv_save"],
                                "mimeType": "text/plain",
                                "size": "15",
                                "modifiedTime": "2026-01-01T00:00:00Z"
                            })),
                        )
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_url = format!("http://{}", addr);
    let (coord, acc_w1, acc_w2) = setup_save_failover_env(&db, &base_url).await;

    save_file_content(
        &coord,
        &FmSaveContentReq {
            medium: "gdrive".into(),
            drive_id: "drv_save".into(),
            item_id: "note_1".into(),
            content: "updated content".into(),
        },
    )
    .await
    .unwrap();

    let saved = db.get_node("note_1").await.unwrap().unwrap();
    assert_eq!(saved.size, 15);
    let w1_after_first = w1_hits.load(Ordering::SeqCst);
    assert!(w1_after_first >= 1);
    assert_eq!(w2_hits.load(Ordering::SeqCst), 1);

    let snaps = coord
        .gdrive
        .pool()
        .get_account_health_snapshots(&[acc_w1.clone(), acc_w2.clone()]);
    let s1 = snaps.iter().find(|s| s.account_id == acc_w1.id).unwrap();
    let s2 = snaps.iter().find(|s| s.account_id == acc_w2.id).unwrap();
    assert!(s1.total_errors >= 1);
    assert!(s2.total_requests >= 1);
    assert_eq!(s2.total_errors, 0);
    match fault {
        SaveFaultKind::Forbidden403 => assert!(s1.consecutive_failures >= 1),
        SaveFaultKind::RateLimit429 => {
            assert_eq!(s1.status, "cooling");
            assert!(s1.cooldown_remaining_secs > 0);
        }
        SaveFaultKind::AuthDead401 => {
            assert_eq!(s1.status, "dead");
            assert!(s1.dead_reason.is_some());
        }
    }

    save_file_content(
        &coord,
        &FmSaveContentReq {
            medium: "gdrive".into(),
            drive_id: "drv_save".into(),
            item_id: "note_1".into(),
            content: "second update!!".into(),
        },
    )
    .await
    .unwrap();
    srv.abort();

    assert_eq!(w1_hits.load(Ordering::SeqCst), w1_after_first);
    assert_eq!(w2_hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn test_save_cloud_file_content_pooled_failover_on_403_429_401() {
    run_save_cloud_fault_case(SaveFaultKind::Forbidden403).await;
    run_save_cloud_fault_case(SaveFaultKind::RateLimit429).await;
    run_save_cloud_fault_case(SaveFaultKind::AuthDead401).await;
}

#[tokio::test]
async fn test_search_files_empty_query_cloud_truncation_and_cached_list() {
    use crate::models::{CloudNode, DriveRecord, FileManagerRoot, GoogleAccount, GoogleAuthType};

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let db = crate::db::Database::open(&data_dir.join("browse_cloud.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r1".into(),
        name: "Media".into(),
        path: media_dir.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    let acc = GoogleAccount {
        id: "acc_b".into(),
        name: "BrowseAcc".into(),
        email: "browse@example.com".into(),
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
        created_at: chrono::Utc::now(),
    };
    let drive = DriveRecord {
        drive_id: "drv_b".into(),
        drive_name: "BrowseDrive".into(),
        account_id: acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "tok_b".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        last_full_sync_at: None,
        last_inc_sync_at: None,
        total_nodes: 3,
        provider_type: Default::default(),
        provider_config_json: "{}".into(),
    };
    db.upsert_account(&acc).await.unwrap();
    db.upsert_drive(&drive).await.unwrap();
    let mk_node =
        |id: &str, parent_id: &str, name: &str, is_dir: bool, size: i64, mime: &str| CloudNode {
            id: id.into(),
            drive_id: "drv_b".into(),
            parent_id: parent_id.into(),
            name: name.into(),
            is_dir,
            size,
            md5_checksum: String::new(),
            modified_time: 100,
            mime_type: mime.into(),
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        };
    db.upsert_nodes_batch(&[
        mk_node(
            "dir_movies",
            "drv_b",
            "Movies",
            true,
            0,
            "application/vnd.google-apps.folder",
        ),
        mk_node(
            "vid_1",
            "dir_movies",
            "Dune.Part1.mkv",
            false,
            2048,
            "video/x-matroska",
        ),
        mk_node(
            "vid_2",
            "dir_movies",
            "Dune.Part2.mkv",
            false,
            4096,
            "video/x-matroska",
        ),
    ])
    .await
    .unwrap();

    let coord = SyncCoordinator::new(
        db,
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        crate::integrations::IntegrationDispatcher::new().unwrap(),
    );

    let empty_allowed = search_files(
        &coord,
        &FmSearchQuery {
            medium: "local".into(),
            drive_id: String::new(),
            root_path: media_dir.to_string_lossy().to_string(),
            q: "   ".into(),
            kind: "all".into(),
            limit: 10,
        },
    )
    .await
    .unwrap();
    assert!(empty_allowed.entries.is_empty());
    assert!(!empty_allowed.truncated);

    let empty_denied = search_files(
        &coord,
        &FmSearchQuery {
            medium: "local".into(),
            drive_id: String::new(),
            root_path: outside_dir.to_string_lossy().to_string(),
            q: "".into(),
            kind: "all".into(),
            limit: 10,
        },
    )
    .await
    .unwrap_err();
    assert!(crate::filemanager::security::is_access_denied_error(
        &empty_denied.to_string()
    ));

    // limit=0 clamps to 1 so two matching Dune files trigger truncation.
    let cloud_search = search_files(
        &coord,
        &FmSearchQuery {
            medium: "gdrive".into(),
            drive_id: "drv_b".into(),
            root_path: String::new(),
            q: "Dune".into(),
            kind: "video".into(),
            limit: 0,
        },
    )
    .await
    .unwrap();
    assert_eq!(cloud_search.medium, "gdrive");
    assert_eq!(cloud_search.entries.len(), 1);
    assert!(cloud_search.truncated);

    let listed = list_directory(
        &coord,
        &FmListQuery {
            medium: "gdrive".into(),
            drive_id: "drv_b".into(),
            path: String::new(),
            folder_id: "dir_movies".into(),
            live: false,
        },
    )
    .await
    .unwrap();
    assert_eq!(listed.source, "tree");
    assert_eq!(listed.current_path, "/BrowseDrive/Movies");
    assert_eq!(listed.breadcrumbs.len(), 2);
    assert_eq!(listed.entries.len(), 2);

    assert!(list_directory(
        &coord,
        &FmListQuery {
            medium: "gdrive".into(),
            drive_id: "no_such_drive".into(),
            path: String::new(),
            folder_id: String::new(),
            live: false,
        },
    )
    .await
    .is_err());

    coord.shutdown_log_writer().await;
}
