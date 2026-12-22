use super::*;
use crate::api::test_support::*;
use crate::api::*;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use chrono::Utc;
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

#[tokio::test]
async fn test_api_fm_root_confinement_and_add_root_policy() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allow_base = tmp.path().join("media_base");
    let allowed_root = allow_base.join("library");
    let addable_sub = allow_base.join("extra_root");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(allowed_root.join("nested")).unwrap();
    std::fs::create_dir_all(&addable_sub).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let allowed_file = allowed_root.join("hello.txt");
    std::fs::write(&allowed_file, "hello-world").unwrap();
    let outside_file = outside_dir.join("secret.txt");
    std::fs::write(&outside_file, "host-secret").unwrap();

    #[cfg(unix)]
    let symlink_escape = {
        let p = allowed_root.join("escape_link.txt");
        std::os::unix::fs::symlink(&outside_file, &p).unwrap();
        p
    };
    #[cfg(unix)]
    let symlink_dir_escape = {
        let p = allowed_root.join("escape_dir");
        std::os::unix::fs::symlink(&outside_dir, &p).unwrap();
        p
    };

    let db_path = data_dir.join("strmflow.db");
    let db = crate::db::Database::open(&db_path).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "root-lib".into(),
        name: "Library".into(),
        path: allowed_root.to_string_lossy().to_string(),
    });
    db.save_config(&cfg).await.unwrap();

    // Seed a minimal DriveRecord for /fm/sync and /fm/compare-strm
    db.upsert_account(&GoogleAccount {
        id: "acc-fm".into(),
        name: "Test".into(),
        email: "t@example.com".into(),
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
    })
    .await
    .unwrap();
    db.upsert_drive(&DriveRecord {
        drive_id: "drv-fm".into(),
        account_id: "acc-fm".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "Movies".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: String::new(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
    })
    .await
    .unwrap();

    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);
    let import_root = coord
        .db
        .data_dir()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let state = ApiState {
        coord,
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        webhook_grace: Arc::new(Mutex::new(WebhookGraceState::default())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        allowed_local_roots: vec![allow_base.clone()],
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
        import_root,
        metrics_handle: crate::metrics::install_prometheus_recorder()
            .expect("install prometheus recorder"),
        metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
        sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
            SYNC_ALL_INCREMENTAL_CONCURRENCY,
        )),
        workflow_webhook_semaphore: Arc::new(tokio::sync::Semaphore::new(
            WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
        )),
        blocking_fs_semaphore: Arc::new(tokio::sync::Semaphore::new(BLOCKING_FS_CONCURRENCY)),
        archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
            ARCHIVE_DOWNLOAD_CONCURRENCY,
        )),
        shutdown_rx,
    };
    let app = build_router(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{}", addr);
    let client = reqwest::Client::new();

    let assert_rejected = |status: reqwest::StatusCode, label: &str| {
        assert!(
            status == reqwest::StatusCode::BAD_REQUEST || status == reqwest::StatusCode::FORBIDDEN,
            "expected 400 or 403 for {}, got {}",
            label,
            status
        );
    };

    // 1. POST /api/fm/roots policy tests
    let r_data = client
        .post(format!("{}/api/fm/roots", base))
        .json(&json!({ "name": "Data", "path": data_dir.to_string_lossy() }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_data.status(), reqwest::StatusCode::FORBIDDEN);

    #[cfg(unix)]
    {
        let r_sys = client
            .post(format!("{}/api/fm/roots", base))
            .json(&json!({ "name": "Etc", "path": "/etc" }))
            .send()
            .await
            .unwrap();
        assert_eq!(r_sys.status(), reqwest::StatusCode::FORBIDDEN);
    }

    #[cfg(windows)]
    {
        let r_sys = client
            .post(format!("{}/api/fm/roots", base))
            .json(&json!({ "name": "CDrive", "path": "C:\\" }))
            .send()
            .await
            .unwrap();
        assert_eq!(r_sys.status(), reqwest::StatusCode::FORBIDDEN);
    }

    let r_out = client
        .post(format!("{}/api/fm/roots", base))
        .json(&json!({ "name": "Outside", "path": outside_dir.to_string_lossy() }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_out.status(), reqwest::StatusCode::FORBIDDEN);

    let r_ok = client
        .post(format!("{}/api/fm/roots", base))
        .json(&json!({ "name": "Extra", "path": addable_sub.to_string_lossy() }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_ok.status(), reqwest::StatusCode::OK);

    // Build disallowed path variants: outside, `..` traversal, data_dir, and symlink escape
    let traversal_file = format!("{}/../../outside/secret.txt", allowed_root.display());
    let traversal_dir = format!("{}/../../outside", allowed_root.display());
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut bad_files = vec![
        outside_file.to_string_lossy().to_string(),
        traversal_file.clone(),
        db_path.to_string_lossy().to_string(),
    ];
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut bad_dirs = vec![
        outside_dir.to_string_lossy().to_string(),
        traversal_dir.clone(),
        data_dir.to_string_lossy().to_string(),
    ];
    #[cfg(unix)]
    {
        bad_files.push(symlink_escape.to_string_lossy().to_string());
        bad_dirs.push(symlink_dir_escape.to_string_lossy().to_string());
    }

    // 2. GET /api/fm/raw
    for p in &bad_files {
        let resp = client
            .get(format!("{}/api/fm/raw", base))
            .query(&[("medium", "local"), ("item_id", p.as_str())])
            .send()
            .await
            .unwrap();
        assert_rejected(resp.status(), &format!("GET /api/fm/raw {}", p));
    }
    let ok_raw = client
        .get(format!("{}/api/fm/raw", base))
        .query(&[
            ("medium", "local"),
            ("item_id", allowed_file.to_string_lossy().as_ref()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(ok_raw.status(), reqwest::StatusCode::OK);
    assert_eq!(ok_raw.text().await.unwrap(), "hello-world");

    // 3. GET /api/fm/preview
    for p in &bad_files {
        let resp = client
            .get(format!("{}/api/fm/preview", base))
            .query(&[("medium", "local"), ("item_id", p.as_str())])
            .send()
            .await
            .unwrap();
        assert_rejected(resp.status(), &format!("GET /api/fm/preview {}", p));
    }
    let ok_prev = client
        .get(format!("{}/api/fm/preview", base))
        .query(&[
            ("medium", "local"),
            ("item_id", allowed_file.to_string_lossy().as_ref()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(ok_prev.status(), reqwest::StatusCode::OK);

    // 4. GET /api/fm/list
    for d in &bad_dirs {
        let resp = client
            .get(format!("{}/api/fm/list", base))
            .query(&[("medium", "local"), ("path", d.as_str())])
            .send()
            .await
            .unwrap();
        assert_rejected(resp.status(), &format!("GET /api/fm/list {}", d));
    }
    let ok_list = client
        .get(format!("{}/api/fm/list", base))
        .query(&[
            ("medium", "local"),
            ("path", allowed_root.to_string_lossy().as_ref()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(ok_list.status(), reqwest::StatusCode::OK);

    // 5. GET /api/fm/search
    for d in &bad_dirs {
        let resp = client
            .get(format!("{}/api/fm/search", base))
            .query(&[
                ("medium", "local"),
                ("root_path", d.as_str()),
                ("q", "secret"),
            ])
            .send()
            .await
            .unwrap();
        assert_rejected(resp.status(), &format!("GET /api/fm/search {}", d));
    }
    let ok_search = client
        .get(format!("{}/api/fm/search", base))
        .query(&[
            ("medium", "local"),
            ("root_path", allowed_root.to_string_lossy().as_ref()),
            ("q", "hello"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(ok_search.status(), reqwest::StatusCode::OK);

    // 6. PUT /api/fm/file-content (save_file_content)
    for p in &bad_files {
        let resp = client
            .put(format!("{}/api/fm/file-content", base))
            .json(&json!({
                "medium": "local",
                "item_id": p,
                "content": "pwned"
            }))
            .send()
            .await
            .unwrap();
        assert_rejected(resp.status(), &format!("PUT /api/fm/file-content {}", p));
    }
    let new_allowed_file = allowed_root.join("created.txt");
    let ok_save = client
        .put(format!("{}/api/fm/file-content", base))
        .json(&json!({
            "medium": "local",
            "item_id": new_allowed_file.to_string_lossy(),
            "content": "saved-ok"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok_save.status(), reqwest::StatusCode::OK);
    assert_eq!(
        std::fs::read_to_string(&new_allowed_file).unwrap(),
        "saved-ok"
    );

    // 7. POST /api/fm/mkdir
    for d in &bad_dirs {
        let resp = client
            .post(format!("{}/api/fm/mkdir", base))
            .json(&json!({
                "medium": "local",
                "parent_path": d,
                "name": "evil_sub"
            }))
            .send()
            .await
            .unwrap();
        assert_rejected(resp.status(), &format!("POST /api/fm/mkdir {}", d));
    }
    let ok_mkdir = client
        .post(format!("{}/api/fm/mkdir", base))
        .json(&json!({
            "medium": "local",
            "parent_path": allowed_root.to_string_lossy(),
            "name": "good_sub"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok_mkdir.status(), reqwest::StatusCode::OK);

    // 8. POST /api/fm/rename
    for p in &bad_files {
        let resp = client
            .post(format!("{}/api/fm/rename", base))
            .json(&json!({
                "medium": "local",
                "item_id": p,
                "new_name": "renamed.txt"
            }))
            .send()
            .await
            .unwrap();
        assert_rejected(resp.status(), &format!("POST /api/fm/rename {}", p));
    }
    let ok_rename = client
        .post(format!("{}/api/fm/rename", base))
        .json(&json!({
            "medium": "local",
            "item_id": new_allowed_file.to_string_lossy(),
            "new_name": "created_renamed.txt"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok_rename.status(), reqwest::StatusCode::OK);

    // 9. POST /api/fm/batch-rename/execute
    for p in &bad_files {
        let resp = client
            .post(format!("{}/api/fm/batch-rename/execute", base))
            .json(&json!({
                "medium": "local",
                "items": [{
                    "id": p,
                    "old_name": "secret.txt",
                    "new_name": "hacked.txt",
                    "changed": true,
                    "conflict": null
                }]
            }))
            .send()
            .await
            .unwrap();
        assert_rejected(
            resp.status(),
            &format!("POST /api/fm/batch-rename/execute {}", p),
        );
    }

    // 10. POST /api/fm/delete
    for p in &bad_files {
        let resp = client
            .post(format!("{}/api/fm/delete", base))
            .json(&json!({
                "medium": "local",
                "item_ids": [p]
            }))
            .send()
            .await
            .unwrap();
        assert_rejected(resp.status(), &format!("POST /api/fm/delete {}", p));
    }
    assert!(outside_file.exists());

    // 11. POST /api/fm/copy & POST /api/fm/move
    for p in &bad_files {
        let resp_cp = client
            .post(format!("{}/api/fm/copy", base))
            .json(&json!({
                "src_medium": "local",
                "dst_medium": "local",
                "item_ids": [p],
                "dst_path": allowed_root.join("nested").to_string_lossy()
            }))
            .send()
            .await
            .unwrap();
        assert_rejected(resp_cp.status(), &format!("POST /api/fm/copy src {}", p));

        let resp_mv = client
            .post(format!("{}/api/fm/move", base))
            .json(&json!({
                "src_medium": "local",
                "dst_medium": "local",
                "item_ids": [p],
                "dst_path": allowed_root.join("nested").to_string_lossy()
            }))
            .send()
            .await
            .unwrap();
        assert_rejected(resp_mv.status(), &format!("POST /api/fm/move src {}", p));
    }
    for d in &bad_dirs {
        let resp_cp = client
            .post(format!("{}/api/fm/copy", base))
            .json(&json!({
                "src_medium": "local",
                "dst_medium": "local",
                "item_ids": [allowed_file.to_string_lossy()],
                "dst_path": d
            }))
            .send()
            .await
            .unwrap();
        assert_rejected(resp_cp.status(), &format!("POST /api/fm/copy dst {}", d));
    }

    // 12. POST /api/fm/sync (sync_selected_from_cloud)
    for d in &bad_dirs {
        let resp = client
            .post(format!("{}/api/fm/sync", base))
            .json(&json!({
                "drive_id": "drv-fm",
                "item_ids": [],
                "output_dir": d,
                "dry_run": true
            }))
            .send()
            .await
            .unwrap();
        assert_rejected(resp.status(), &format!("POST /api/fm/sync {}", d));
    }
    let ok_sync = client
        .post(format!("{}/api/fm/sync", base))
        .json(&json!({
            "drive_id": "drv-fm",
            "item_ids": [],
            "output_dir": allowed_root.join("sync_out").to_string_lossy(),
            "dry_run": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok_sync.status(), reqwest::StatusCode::OK);

    // 13. POST /api/fm/compare-strm
    for d in &bad_dirs {
        let resp = client
            .post(format!("{}/api/fm/compare-strm", base))
            .json(&json!({
                "drive_id": "drv-fm",
                "local_strm_dir": d
            }))
            .send()
            .await
            .unwrap();
        assert_rejected(resp.status(), &format!("POST /api/fm/compare-strm {}", d));
    }
    let ok_cmp = client
        .post(format!("{}/api/fm/compare-strm", base))
        .json(&json!({
            "drive_id": "drv-fm",
            "local_strm_dir": allowed_root.to_string_lossy()
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok_cmp.status(), reqwest::StatusCode::OK);

    // 14. POST /api/fm/local-organize
    for d in &bad_dirs {
        let resp = client
            .post(format!("{}/api/fm/local-organize", base))
            .json(&json!({
                "root_path": d,
                "dry_run": true
            }))
            .send()
            .await
            .unwrap();
        assert_rejected(resp.status(), &format!("POST /api/fm/local-organize {}", d));
    }
    let ok_org = client
        .post(format!("{}/api/fm/local-organize", base))
        .json(&json!({
            "root_path": allowed_root.to_string_lossy(),
            "dry_run": true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok_org.status(), reqwest::StatusCode::OK);

    server.abort();
}

#[tokio::test]
async fn test_api_fm_http_security_boundaries_oneshot() {
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allowed_root = tmp.path().join("library");
    let src_dir = allowed_root.join("src");
    let dst_dir = allowed_root.join("dst");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&src_dir).unwrap();
    std::fs::create_dir_all(&dst_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let src_file = src_dir.join("clip.mkv");
    let dst_existing = dst_dir.join("clip.mkv");
    std::fs::write(&src_file, "SRC_BYTES").unwrap();
    std::fs::write(&dst_existing, "DST_KEEP").unwrap();

    let batch_a = allowed_root.join("batch_a.txt");
    let batch_b = allowed_root.join("batch_b.txt");
    std::fs::write(&batch_a, "ALPHA").unwrap();
    std::fs::write(&batch_b, "BETA").unwrap();

    let outside_secret = outside_dir.join("secret.txt");
    std::fs::write(&outside_secret, "SECRET").unwrap();

    #[cfg(unix)]
    let escaping_link = {
        let p = allowed_root.join("escape.txt");
        std::os::unix::fs::symlink(&outside_secret, &p).unwrap();
        p
    };

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-lib".into(),
        name: "Library".into(),
        path: allowed_root.to_string_lossy().to_string(),
    });
    let mut state = build_test_api_state(&data_dir, &cfg);
    state.allowed_local_roots = vec![allowed_root.clone()];
    let db = state.coord.db.clone();

    // Seed a read-only locked cloud account & drive, plus a writable destination drive
    db.upsert_account(&GoogleAccount {
        id: "acc-ro".into(),
        name: "Locked".into(),
        email: "locked@example.com".into(),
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
        read_only_lock: true,
        created_at: Utc::now(),
    })
    .await
    .unwrap();
    db.upsert_account(&GoogleAccount {
        id: "acc-rw".into(),
        name: "Writable".into(),
        email: "rw@example.com".into(),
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
    })
    .await
    .unwrap();
    let drv = DriveRecord {
        drive_id: "drv-ro".into(),
        account_id: "acc-ro".into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "LockedMovies".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        last_full_sync_at: None,
        last_inc_sync_at: None,
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 2,
    };
    db.upsert_drive(&drv).await.unwrap();
    let mut drv_rw = drv.clone();
    drv_rw.drive_id = "drv-rw".into();
    drv_rw.account_id = "acc-rw".into();
    drv_rw.drive_name = "WritableMovies".into();
    drv_rw.total_nodes = 0;
    db.upsert_drive(&drv_rw).await.unwrap();
    db.replace_drive_tree(
        &drv,
        &[
            CloudNode {
                id: "node-ro-1".into(),
                drive_id: "drv-ro".into(),
                parent_id: "drv-ro".into(),
                name: "movie.nfo".into(),
                mime_type: "text/plain".into(),
                is_dir: false,
                size: 10,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "node-trav-dir".into(),
                drive_id: "drv-ro".into(),
                parent_id: "drv-ro".into(),
                name: "..".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ],
    )
    .await
    .unwrap();

    let app = build_router(state);

    let post_json = |uri: &str, payload: serde_json::Value| {
        Request::builder()
            .method("POST")
            .uri(uri)
            .header("content-type", "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap()
    };
    let put_json = |uri: &str, payload: serde_json::Value| {
        Request::builder()
            .method("PUT")
            .uri(uri)
            .header("content-type", "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap()
    };

    // 1. Invalid names rejected (400)
    for bad_name in ["..", ".", "a/b", "a\\b", ""] {
        let r = app
            .clone()
            .oneshot(post_json(
                "/api/fm/mkdir",
                json!({
                    "medium": "local",
                    "parent_path": allowed_root.to_string_lossy(),
                    "name": bad_name
                }),
            ))
            .await
            .unwrap();
        assert_eq!(
            r.status(),
            StatusCode::BAD_REQUEST,
            "mkdir bad name '{}'",
            bad_name
        );

        let r = app
            .clone()
            .oneshot(post_json(
                "/api/fm/rename",
                json!({
                    "medium": "local",
                    "item_id": batch_a.to_string_lossy(),
                    "new_name": bad_name
                }),
            ))
            .await
            .unwrap();
        assert_eq!(
            r.status(),
            StatusCode::BAD_REQUEST,
            "rename bad name '{}'",
            bad_name
        );
    }

    // 2. Protected system paths rejected (403)
    #[cfg(unix)]
    for sys_path in ["/etc", "/etc/passwd", "/tmp/../etc/passwd"] {
        let r = app
            .clone()
            .oneshot(post_json(
                "/api/fm/delete",
                json!({ "medium": "local", "item_ids": [sys_path] }),
            ))
            .await
            .unwrap();
        assert_eq!(
            r.status(),
            StatusCode::FORBIDDEN,
            "delete protected {}",
            sys_path
        );

        let r = app
            .clone()
            .oneshot(put_json(
                "/api/fm/file-content",
                json!({ "medium": "local", "item_id": sys_path, "content": "x" }),
            ))
            .await
            .unwrap();
        assert_eq!(
            r.status(),
            StatusCode::FORBIDDEN,
            "save protected {}",
            sys_path
        );
    }

    // 3. Out-of-root paths & escaping symlinks rejected (403)
    let r_out = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/fm/raw?medium=local&item_id={}",
                    url::form_urlencoded::byte_serialize(
                        outside_secret.to_string_lossy().as_bytes()
                    )
                    .collect::<String>()
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r_out.status(), StatusCode::FORBIDDEN);

    #[cfg(unix)]
    {
        let r_sym = app
            .clone()
            .oneshot(post_json(
                "/api/fm/delete",
                json!({
                    "medium": "local",
                    "item_ids": [escaping_link.to_string_lossy()]
                }),
            ))
            .await
            .unwrap();
        assert_eq!(r_sym.status(), StatusCode::FORBIDDEN);
        assert!(outside_secret.exists());
    }

    // 4. Local copy & move collision protection (no silent overwrite)
    for uri in ["/api/fm/copy", "/api/fm/move"] {
        let r = app
            .clone()
            .oneshot(post_json(
                uri,
                json!({
                    "src_medium": "local",
                    "item_ids": [src_file.to_string_lossy()],
                    "dst_medium": "local",
                    "dst_path": dst_dir.to_string_lossy()
                }),
            ))
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(r.into_body(), 1024 * 64)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["succeeded"], 0, "{} must not overwrite", uri);
        assert_eq!(body["failed"], 1, "{} must report collision failure", uri);
        assert_eq!(std::fs::read_to_string(&dst_existing).unwrap(), "DST_KEEP");
        assert_eq!(std::fs::read_to_string(&src_file).unwrap(), "SRC_BYTES");
    }

    // 5. Local batch-rename phase-two rollback
    let r_rb = app
        .clone()
        .oneshot(post_json(
            "/api/fm/batch-rename/execute",
            json!({
                "medium": "local",
                "drive_id": "",
                "items": [{
                    "id": batch_a.to_string_lossy(),
                    "parent_id": allowed_root.to_string_lossy(),
                    "old_name": "batch_a.txt",
                    "new_name": "batch_b.txt",
                    "is_dir": false,
                    "changed": true,
                    "conflict": null
                }]
            }),
        ))
        .await
        .unwrap();
    assert_eq!(r_rb.status(), StatusCode::OK);
    let rb_bytes = axum::body::to_bytes(r_rb.into_body(), 1024 * 64)
        .await
        .unwrap();
    let rb_body: serde_json::Value = serde_json::from_slice(&rb_bytes).unwrap();
    assert_eq!(rb_body["succeeded"], 0);
    assert_eq!(rb_body["failed"], 1);
    assert_eq!(std::fs::read_to_string(&batch_a).unwrap(), "ALPHA");
    assert_eq!(std::fs::read_to_string(&batch_b).unwrap(), "BETA");
    assert!(
        !std::fs::read_dir(&allowed_root)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with(".__sf_tmp_")),
        "no .__sf_tmp_* temp files may remain"
    );

    // 6. Cloud-to-local download symlink trap rejection
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside_dir, dst_dir.join("\u{FF0E}\u{FF0E}")).unwrap();
        let r_dl = app
            .clone()
            .oneshot(post_json(
                "/api/fm/copy",
                json!({
                    "src_medium": "gdrive",
                    "src_drive_id": "drv-ro",
                    "item_ids": ["node-trav-dir"],
                    "dst_medium": "local",
                    "dst_path": dst_dir.to_string_lossy()
                }),
            ))
            .await
            .unwrap();
        assert_eq!(r_dl.status(), StatusCode::OK);
        let dl_bytes = axum::body::to_bytes(r_dl.into_body(), 1024 * 64)
            .await
            .unwrap();
        let dl_body: serde_json::Value = serde_json::from_slice(&dl_bytes).unwrap();
        assert!(dl_body["failed"].as_u64().unwrap_or(0) >= 1);
    }

    // 7. Locked cloud writes all return 403 FORBIDDEN
    let locked_calls = vec![
        (
            "cloud mkdir",
            post_json(
                "/api/fm/mkdir",
                json!({
                    "medium": "gdrive",
                    "drive_id": "drv-ro",
                    "parent_id": "drv-ro",
                    "name": "LockedDir"
                }),
            ),
        ),
        (
            "cloud rename",
            post_json(
                "/api/fm/rename",
                json!({
                    "medium": "gdrive",
                    "drive_id": "drv-ro",
                    "item_id": "node-ro-1",
                    "new_name": "new.nfo"
                }),
            ),
        ),
        (
            "cloud batch-rename",
            post_json(
                "/api/fm/batch-rename/execute",
                json!({
                    "medium": "gdrive",
                    "drive_id": "drv-ro",
                    "items": [{
                        "id": "node-ro-1",
                        "parent_id": "drv-ro",
                        "old_name": "movie.nfo",
                        "new_name": "movie2.nfo",
                        "is_dir": false,
                        "changed": true,
                        "conflict": null
                    }]
                }),
            ),
        ),
        (
            "cloud delete",
            post_json(
                "/api/fm/delete",
                json!({
                    "medium": "gdrive",
                    "drive_id": "drv-ro",
                    "item_ids": ["node-ro-1"]
                }),
            ),
        ),
        (
            "gdrive->gdrive copy",
            post_json(
                "/api/fm/copy",
                json!({
                    "src_medium": "gdrive",
                    "src_drive_id": "drv-ro",
                    "item_ids": ["node-ro-1"],
                    "dst_medium": "gdrive",
                    "dst_drive_id": "drv-ro",
                    "dst_folder_id": "drv-ro"
                }),
            ),
        ),
        (
            "gdrive->gdrive move",
            post_json(
                "/api/fm/move",
                json!({
                    "src_medium": "gdrive",
                    "src_drive_id": "drv-ro",
                    "item_ids": ["node-ro-1"],
                    "dst_medium": "gdrive",
                    "dst_drive_id": "drv-ro",
                    "dst_folder_id": "drv-ro"
                }),
            ),
        ),
        (
            "cloud save-content",
            put_json(
                "/api/fm/file-content",
                json!({
                    "medium": "gdrive",
                    "drive_id": "drv-ro",
                    "item_id": "node-ro-1",
                    "content": "blocked"
                }),
            ),
        ),
        (
            "local->gdrive upload",
            post_json(
                "/api/fm/copy",
                json!({
                    "src_medium": "local",
                    "item_ids": [src_file.to_string_lossy()],
                    "dst_medium": "gdrive",
                    "dst_drive_id": "drv-ro",
                    "dst_folder_id": "drv-ro"
                }),
            ),
        ),
        (
            "gdrive->gdrive cross-drive move with empty src_drive_id",
            post_json(
                "/api/fm/move",
                json!({
                    "src_medium": "gdrive",
                    "src_drive_id": "",
                    "item_ids": ["node-ro-1"],
                    "dst_medium": "gdrive",
                    "dst_drive_id": "drv-rw",
                    "dst_folder_id": "drv-rw"
                }),
            ),
        ),
        (
            "gdrive->gdrive cross-drive delete_source with spoofed src_drive_id",
            post_json(
                "/api/fm/copy",
                json!({
                    "src_medium": "gdrive",
                    "src_drive_id": "drv-rw",
                    "item_ids": ["node-ro-1"],
                    "dst_medium": "gdrive",
                    "dst_drive_id": "drv-rw",
                    "dst_folder_id": "drv-rw",
                    "delete_source": true
                }),
            ),
        ),
    ];

    for (label, req) in locked_calls {
        let r = app.clone().oneshot(req).await.unwrap();
        assert_eq!(
            r.status(),
            StatusCode::FORBIDDEN,
            "{} must return 403 FORBIDDEN when read_only_lock=true",
            label
        );
    }
}

#[test]
fn is_safe_raster_image_content_type_rejects_svg_and_octet_stream() {
    for safe in [
        "image/jpeg",
        "image/png",
        "image/webp",
        "image/gif",
        "image/avif",
        "IMAGE/PNG; charset=binary",
    ] {
        assert!(
            is_safe_raster_image_content_type(safe),
            "{} should be treated as a safe raster image",
            safe
        );
    }
    for unsafe_ct in [
        "image/svg+xml",
        "image/svg+xml; charset=utf-8",
        "application/octet-stream",
        "text/html",
        "application/javascript",
        "",
    ] {
        assert!(
            !is_safe_raster_image_content_type(unsafe_ct),
            "{} must not be treated as a safe raster image",
            unsafe_ct
        );
    }
}

#[tokio::test]
async fn fm_raw_file_sandboxes_svg_and_preserves_raster_images() {
    use tower::ServiceExt;

    let root = std::env::temp_dir().join(format!("strmflow-fm-raw-svg-test-{}", Uuid::new_v4()));
    let data_dir = root.join("data");
    let media_dir = root.join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();

    let svg_body = r#"<svg xmlns="http://www.w3.org/2000/svg" data-test="inert-svg-marker"/>"#;
    let svg_lower = media_dir.join("poster.svg");
    let svg_upper = media_dir.join("BANNER.SVG");
    let html_file = media_dir.join("page.html");
    std::fs::write(&svg_lower, svg_body).unwrap();
    std::fs::write(&svg_upper, svg_body).unwrap();
    std::fs::write(&html_file, "<html><body>hello</body></html>").unwrap();

    let raster_cases = [
        ("thumb.jpg", "image/jpeg", b"\xff\xd8\xff\xe0".as_slice()),
        ("cover.jpeg", "image/jpeg", b"\xff\xd8\xff\xe1".as_slice()),
        ("logo.png", "image/png", b"\x89PNG\r\n\x1a\n".as_slice()),
        (
            "art.webp",
            "image/webp",
            b"RIFF\x00\x00\x00\x00WEBP".as_slice(),
        ),
        ("anim.gif", "image/gif", b"GIF89a".as_slice()),
    ];
    for (name, _, bytes) in &raster_cases {
        std::fs::write(media_dir.join(name), bytes).unwrap();
    }

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-media".into(),
        name: "Media".into(),
        path: media_dir.to_string_lossy().to_string(),
    });
    let mut state = build_test_api_state(&data_dir, &cfg);
    state.allowed_local_roots = vec![media_dir.clone()];
    let app = build_router(state);

    let encode_item = |p: &Path| {
        url::form_urlencoded::byte_serialize(p.to_string_lossy().as_bytes()).collect::<String>()
    };

    // 1. SVG (both .svg and .SVG) and non-raster files must be sandboxed and forced to download
    for non_raster in [&svg_lower, &svg_upper, &html_file] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!(
                        "/api/fm/raw?medium=local&item_id={}",
                        encode_item(non_raster)
                    ))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "raw fetch for {:?}",
            non_raster
        );

        let ctype = resp
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert_eq!(ctype, "application/octet-stream");
        assert!(!ctype.to_ascii_lowercase().contains("image/svg+xml"));

        assert_eq!(
            resp.headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        let csp = resp
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert_eq!(csp, "default-src 'none'; sandbox");
        assert!(csp.contains("sandbox"));
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_DISPOSITION)
                .and_then(|v| v.to_str().ok()),
            Some("attachment")
        );
        assert_eq!(
            resp.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
    }

    // 2. Raster images keep expected MIME types, include nosniff + sandbox CSP, and omit attachment
    for (name, expected_ct, expected_bytes) in &raster_cases {
        let path = media_dir.join(name);
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!(
                        "/api/fm/raw?medium=local&item_id={}",
                        encode_item(&path)
                    ))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "raw fetch for {}", name);
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some(*expected_ct)
        );
        assert_eq!(
            resp.headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some("default-src 'none'; sandbox")
        );
        assert!(
            resp.headers().get(header::CONTENT_DISPOSITION).is_none(),
            "raster image {} should not force attachment disposition",
            name
        );
        let body = axum::body::to_bytes(resp.into_body(), 1024 * 64)
            .await
            .unwrap();
        assert_eq!(body.as_ref(), *expected_bytes);
    }

    // 3. Preview endpoint serves SVG safely as text and raster images as image
    let svg_preview = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/fm/preview?medium=local&item_id={}",
                    encode_item(&svg_lower)
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(svg_preview.status(), StatusCode::OK);
    let svg_preview_json: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(svg_preview.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(svg_preview_json["preview_kind"], "text");
    assert_eq!(svg_preview_json["content"], svg_body);

    let png_preview = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/fm/preview?medium=local&item_id={}",
                    encode_item(&media_dir.join("logo.png"))
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(png_preview.status(), StatusCode::OK);
    let png_preview_json: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(png_preview.into_body(), 1024 * 64)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(png_preview_json["preview_kind"], "image");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn test_build_attachment_disposition_edge_cases() {
    let basic = build_attachment_disposition("movie.mkv")
        .to_str()
        .unwrap()
        .to_string();
    assert_eq!(
        basic,
        "attachment; filename=\"movie.mkv\"; filename*=UTF-8''movie%2Emkv"
    );

    let special = build_attachment_disposition("a\"b\\c;d/e\r\n\x07.txt")
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        special.starts_with("attachment; filename=\"a_b_c_d_e___.txt\"; filename*=UTF-8''"),
        "unexpected disposition: {}",
        special
    );
    assert!(!special.contains('\r') && !special.contains('\n'));

    let unicode = build_attachment_disposition("剧集 01.mkv")
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        unicode.starts_with(
            "attachment; filename=\"___01.mkv\"; filename*=UTF-8''%E5%89%A7%E9%9B%86%2001%2Emkv"
        ),
        "unexpected unicode disposition: {}",
        unicode
    );

    let empty = build_attachment_disposition("   ")
        .to_str()
        .unwrap()
        .to_string();
    assert_eq!(
        empty,
        "attachment; filename=\"download.bin\"; filename*=UTF-8''download%2Ebin"
    );

    let long_name = "x".repeat(220);
    let truncated = build_attachment_disposition(&long_name)
        .to_str()
        .unwrap()
        .to_string();
    let expected_prefix = format!("attachment; filename=\"{}\";", "x".repeat(180));
    assert!(truncated.starts_with(&expected_prefix));
}

#[tokio::test]
async fn test_archive_token_store_prunes_expired_and_evicts_oldest() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();
    let sample_file = media_dir.join("clip.txt");
    std::fs::write(&sample_file, b"payload").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-token".into(),
        name: "Media".into(),
        path: media_dir.to_string_lossy().to_string(),
    });
    let mut state = build_test_api_state(&data_dir, &cfg);
    state.coord.allowed_local_roots = vec![media_dir.clone()];

    let plan = Arc::new(
        crate::filemanager::prepare_archive_plan(
            &state.coord,
            &crate::filemanager::FmDownloadArchiveReq {
                medium: "local".into(),
                drive_id: String::new(),
                item_ids: vec![sample_file.to_string_lossy().to_string()],
                format: "zip".into(),
                archive_name: Some("pack".into()),
            },
        )
        .await
        .expect("prepare plan"),
    );

    let store = ArchiveTokenStore::new(Duration::from_secs(10), 2);
    let t0 = Instant::now();
    store.insert_at("tok-1".into(), Arc::clone(&plan), t0);
    store.insert_at("tok-2".into(), Arc::clone(&plan), t0);
    assert_eq!(store.len(), 2);

    // Inserting at capacity with identical Instant deterministically evicts tok-1 via seq.
    store.insert_at("tok-3".into(), Arc::clone(&plan), t0);
    assert_eq!(store.len(), 2);
    assert!(store.get_at("tok-1", t0).is_none());
    assert!(store.get_at("tok-2", t0).is_some());
    assert!(store.get_at("tok-3", t0).is_some());

    // After TTL elapses, expired entries are pruned before capacity eviction.
    let t_expired = t0 + Duration::from_secs(11);
    assert!(store.get_at("tok-2", t_expired).is_none());
    assert_eq!(store.len(), 0);

    // Capacity 0 clamps to 1 so inserts remain bounded and functional.
    let clamped = ArchiveTokenStore::new(Duration::from_secs(10), 0);
    clamped.insert_at("a".into(), Arc::clone(&plan), t0);
    clamped.insert_at("b".into(), Arc::clone(&plan), t0);
    assert_eq!(clamped.len(), 1);
    assert!(clamped.get_at("a", t0).is_none());
    assert!(clamped.get_at("b", t0).is_some());
}

#[test]
fn test_fm_err_maps_timeout_unavailable_and_access_denied() {
    let (code_denied, body_denied) = fm_err(format!(
        "{}越界路径",
        crate::filemanager::ACCESS_DENIED_PREFIX
    ));
    assert_eq!(code_denied, StatusCode::FORBIDDEN);
    assert!(body_denied
        .0
        .get("error")
        .and_then(|v| v.as_str())
        .is_some_and(crate::filemanager::is_access_denied_error));

    let (code_timeout, body_timeout) = fm_err(format!(
        "{}本地目录浏览超时",
        crate::filemanager::BLOCKING_FS_TIMEOUT_PREFIX
    ));
    assert_eq!(code_timeout, StatusCode::GATEWAY_TIMEOUT);
    assert!(body_timeout
        .0
        .get("error")
        .and_then(|v| v.as_str())
        .is_some_and(crate::filemanager::is_blocking_fs_timeout_error));

    let (code_unavail, body_unavail) = fm_err(format!(
        "{}队列繁忙",
        crate::filemanager::BLOCKING_FS_UNAVAILABLE_PREFIX
    ));
    assert_eq!(code_unavail, StatusCode::SERVICE_UNAVAILABLE);
    assert!(body_unavail
        .0
        .get("error")
        .and_then(|v| v.as_str())
        .is_some_and(crate::filemanager::is_blocking_fs_unavailable_error));

    let (code_bad, _) = fm_err("普通参数错误");
    assert_eq!(code_bad, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn test_fm_routes_share_blocking_fs_semaphore_and_keep_sqlite_responsive() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    std::fs::write(media_dir.join("movie.mkv"), b"data").unwrap();

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.logging.log_save_enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-sem".into(),
        name: "Media".into(),
        path: media_dir.to_string_lossy().to_string(),
    });

    let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
    let mut state = build_test_api_state(&data_dir, &cfg);
    state.allowed_local_roots = vec![media_dir.clone()];
    state.coord = state
        .coord
        .with_blocking_fs_timeouts(Duration::from_millis(80), Duration::from_millis(160));
    state.blocking_fs_semaphore = Arc::clone(&bounded_sem);
    let app = build_router(state);

    let media_q = url::form_urlencoded::byte_serialize(media_dir.to_string_lossy().as_bytes())
        .collect::<String>();
    let outside_q = url::form_urlencoded::byte_serialize(outside_dir.to_string_lossy().as_bytes())
        .collect::<String>();

    let held = Arc::clone(&bounded_sem).acquire_owned().await.unwrap();

    // Saturated blocking_fs_semaphore returns 503 while SQLite routes stay responsive.
    let list_sat = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/fm/list?medium=local&path={}", media_q))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_sat.status(), StatusCode::SERVICE_UNAVAILABLE);
    let sat_json = read_json_body(list_sat).await;
    assert!(sat_json["error"]
        .as_str()
        .is_some_and(crate::filemanager::is_blocking_fs_unavailable_error));

    let tasks_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/tasks")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(tasks_resp.status(), StatusCode::OK);

    drop(held);

    // Once the permit is released, file manager listing succeeds again.
    let list_ok = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/fm/list?medium=local&path={}", media_q))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_ok.status(), StatusCode::OK);

    // Confinement 403 Forbidden is preserved for both empty and non-empty search queries.
    let search_empty_denied = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/fm/search?medium=local&root_path={}&q=",
                    outside_q
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(search_empty_denied.status(), StatusCode::FORBIDDEN);

    let search_kw_denied = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/fm/search?medium=local&root_path={}&q=movie",
                    outside_q
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(search_kw_denied.status(), StatusCode::FORBIDDEN);

    // Closed semaphore returns 503 for fm_list_media and fm_add_root as well.
    bounded_sem.close();
    let media_closed = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/fm/media")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(media_closed.status(), StatusCode::SERVICE_UNAVAILABLE);

    let add_root_closed = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/fm/roots")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "name": "Closed", "path": media_dir.to_string_lossy() }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(add_root_closed.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn test_archive_download_concurrency_429_and_release() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();

    // Use a 2 MiB payload so the producer fills the bounded channel and waits on backpressure.
    let payload: Vec<u8> = (0..(2 * 1024 * 1024))
        .map(|i| ((i * 73 + 19) % 251) as u8)
        .collect();
    let big_file = media_dir.join("large.bin");
    std::fs::write(&big_file, &payload).unwrap();

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.logging.log_save_enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-conc".into(),
        name: "Media".into(),
        path: media_dir.to_string_lossy().to_string(),
    });
    let mut state = build_test_api_state(&data_dir, &cfg);
    state.allowed_local_roots = vec![media_dir.clone()];
    let sem = Arc::new(tokio::sync::Semaphore::new(1));
    state.archive_download_semaphore = Arc::clone(&sem);
    let app = build_router(state);

    let prepare = |format: &str| {
        let app = app.clone();
        let path = big_file.to_string_lossy().to_string();
        let fmt = format.to_string();
        async move {
            let resp = app
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/fm/download-archive/prepare")
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({
                                "medium": "local",
                                "item_ids": [path],
                                "format": fmt,
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
            let body = read_json_body(resp).await;
            body["token"].as_str().unwrap().to_string()
        }
    };

    let tok1 = prepare("zip_store").await;
    let tok2 = prepare("zip").await;

    // Start the first stream without draining its body so it holds the single permit.
    let resp1 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/fm/download-archive/{}", tok1))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp1.status(), StatusCode::OK);
    assert_eq!(sem.available_permits(), 0);

    // HEAD probes do not require a stream permit and do not consume the token.
    let head_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("HEAD")
                .uri(format!("/api/fm/download-archive/{}", tok2))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(head_resp.status(), StatusCode::OK);

    // A second GET while saturated fails fast with 429 and Retry-After without consuming tok2.
    let limited = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/fm/download-archive/{}", tok2))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    let retry_after = limited
        .headers()
        .get(header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .expect("429 response must include numeric Retry-After header");
    assert!(retry_after >= 1);

    // Dropping the first response cancels its producer and releases the permit.
    drop(resp1);
    let permit_released = tokio::time::timeout(Duration::from_secs(5), async {
        let permit = Arc::clone(&sem).acquire_owned().await.unwrap();
        drop(permit);
    })
    .await;
    assert!(
        permit_released.is_ok(),
        "semaphore permit must be released promptly when active stream drops"
    );

    // Retrying tok2 succeeds because the 429 response did not consume it.
    let resp2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/fm/download-archive/{}", tok2))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    let bytes2 = axum::body::to_bytes(resp2.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    assert!(!bytes2.is_empty());
}

#[tokio::test]
async fn test_archive_token_head_preservation_tar_reuse_and_non_range_single_use() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();

    let sample = media_dir.join("clip.txt");
    std::fs::write(&sample, b"hello-token-lifecycle-payload").unwrap();

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.logging.log_save_enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-tok".into(),
        name: "Media".into(),
        path: media_dir.to_string_lossy().to_string(),
    });
    let mut state = build_test_api_state(&data_dir, &cfg);
    state.allowed_local_roots = vec![media_dir.clone()];
    let app = build_router(state);

    let prepare = |format: &str| {
        let app = app.clone();
        let path = sample.to_string_lossy().to_string();
        let fmt = format.to_string();
        async move {
            let resp = app
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/fm/download-archive/prepare")
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({
                                "medium": "local",
                                "item_ids": [path],
                                "format": fmt,
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
            read_json_body(resp).await["token"]
                .as_str()
                .unwrap()
                .to_string()
        }
    };

    // Non-range formats allow repeated HEAD probes, succeed once on GET, then return 404.
    for fmt in ["zip", "zip_store", "tar_gz"] {
        let tok = prepare(fmt).await;
        for _ in 0..2 {
            let head = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("HEAD")
                        .uri(format!("/api/fm/download-archive/{}", tok))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                head.status(),
                StatusCode::OK,
                "HEAD must succeed for {}",
                fmt
            );
        }

        let first_get = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(format!("/api/fm/download-archive/{}", tok))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(first_get.status(), StatusCode::OK, "first GET for {}", fmt);
        let body = axum::body::to_bytes(first_get.into_body(), 1024 * 1024)
            .await
            .unwrap();
        assert!(!body.is_empty());

        let second_get = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(format!("/api/fm/download-archive/{}", tok))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            second_get.status(),
            StatusCode::NOT_FOUND,
            "second GET must be rejected for single-use format {}",
            fmt
        );
    }

    // TAR tokens remain reusable across HEAD and multiple byte-range GET requests.
    let tar_tok = prepare("tar").await;
    let head = app
        .clone()
        .oneshot(
            Request::builder()
                .method("HEAD")
                .uri(format!("/api/fm/download-archive/{}", tar_tok))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(head.status(), StatusCode::OK);
    let total_len: usize = head
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse().ok())
        .expect("TAR HEAD must return Content-Length");

    let part1 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/fm/download-archive/{}", tar_tok))
                .header(header::RANGE, "bytes=0-511")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(part1.status(), StatusCode::PARTIAL_CONTENT);
    let b1 = axum::body::to_bytes(part1.into_body(), 1024 * 1024)
        .await
        .unwrap();
    assert_eq!(b1.len(), 512);

    let part2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/fm/download-archive/{}", tar_tok))
                .header(header::RANGE, format!("bytes=512-{}", total_len - 1))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(part2.status(), StatusCode::PARTIAL_CONTENT);
    let b2 = axum::body::to_bytes(part2.into_body(), 1024 * 1024)
        .await
        .unwrap();
    assert_eq!(b1.len() + b2.len(), total_len);
}

#[tokio::test]
async fn test_archive_download_shutdown_rejects_503_and_drains_active_producers() {
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let media_dir = tmp.path().join("media");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&media_dir).unwrap();

    let payload: Vec<u8> = (0..(2 * 1024 * 1024))
        .map(|i| ((i * 53 + 11) % 251) as u8)
        .collect();
    let big_file = media_dir.join("shutdown_test.bin");
    std::fs::write(&big_file, &payload).unwrap();

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.logging.log_save_enabled = false;
    cfg.file_manager_roots.push(FileManagerRoot {
        id: "r-sd".into(),
        name: "Media".into(),
        path: media_dir.to_string_lossy().to_string(),
    });
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let mut state = build_test_api_state(&data_dir, &cfg);
    state.coord = state.coord.with_shutdown_rx(shutdown_rx.clone());
    state.shutdown_rx = shutdown_rx;
    state.allowed_local_roots = vec![media_dir.clone()];
    let coord = state.coord.clone();
    let sem = Arc::clone(&state.archive_download_semaphore);
    let app = build_router(state);

    let prep = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/fm/download-archive/prepare")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "medium": "local",
                        "item_ids": [big_file.to_string_lossy()],
                        "format": "zip",
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(prep.status(), StatusCode::OK);
    let tok_active = read_json_body(prep).await["token"]
        .as_str()
        .unwrap()
        .to_string();

    let prep2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/fm/download-archive/prepare")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "medium": "local",
                        "item_ids": [big_file.to_string_lossy()],
                        "format": "tar",
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(prep2.status(), StatusCode::OK);
    let tok_after_shutdown = read_json_body(prep2).await["token"]
        .as_str()
        .unwrap()
        .to_string();

    // Hold the active response body without draining so the producer stays blocked on backpressure.
    let _active_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/fm/download-archive/{}", tok_active))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(_active_resp.status(), StatusCode::OK);
    assert_eq!(sem.available_permits(), ARCHIVE_DOWNLOAD_CONCURRENCY - 1);

    // Broadcast shutdown and verify new archive downloads fail with 503.
    let _ = shutdown_tx.send(true);
    let rejected = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/fm/download-archive/{}", tok_after_shutdown))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rejected.status(), StatusCode::SERVICE_UNAVAILABLE);

    // Active producer must stop and drain even while the client has not dropped the response body.
    assert!(
        coord.drain_background_tasks(Duration::from_secs(5)).await,
        "archive producer background tasks must drain within timeout on shutdown"
    );
    assert_eq!(sem.available_permits(), ARCHIVE_DOWNLOAD_CONCURRENCY);
}
