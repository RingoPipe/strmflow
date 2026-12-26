use crate::api::*;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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

    // POST /api/fm/roots policy tests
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

    // GET /api/fm/raw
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

    // GET /api/fm/preview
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

    // GET /api/fm/list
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

    // GET /api/fm/search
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

    // PUT /api/fm/file-content (save_file_content)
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

    // POST /api/fm/mkdir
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

    // POST /api/fm/rename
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

    // POST /api/fm/batch-rename/execute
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

    // POST /api/fm/delete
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

    // POST /api/fm/copy & POST /api/fm/move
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

    // POST /api/fm/sync (sync_selected_from_cloud)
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

    // POST /api/fm/compare-strm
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

    // POST /api/fm/local-organize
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
async fn test_fm_roots_add_validation_duplicate_and_delete() {
    use crate::api::test_support::{build_test_api_state, read_json_body};
    use tower::ServiceExt;

    let data_tmp = tempfile::tempdir().unwrap();
    let media_tmp = tempfile::tempdir().unwrap();
    let root_dir = media_tmp.path().join("media-lib");
    std::fs::create_dir_all(&root_dir).unwrap();

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.logging.log_save_enabled = false;
    let mut state = build_test_api_state(data_tmp.path(), &cfg);
    state.coord.allowed_local_roots = vec![media_tmp.path().to_path_buf()];
    let app = build_router(state);

    let empty_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/fm/roots")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"name":"","path":"   "}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(empty_resp.status(), StatusCode::BAD_REQUEST);

    let add_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/fm/roots")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "name": "   ",
                        "path": root_dir.to_string_lossy()
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(add_resp.status(), StatusCode::OK);
    let added = read_json_body(add_resp).await;
    let added_id = added["id"].as_str().unwrap().to_string();
    assert!(added_id.starts_with("fmroot-"));
    assert_eq!(added["name"], "media-lib");

    let dup_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/fm/roots")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "name": "Duplicate",
                        "path": root_dir.to_string_lossy()
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dup_resp.status(), StatusCode::BAD_REQUEST);

    let del_resp = app
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/fm/roots/{}", added_id))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);
    assert_eq!(read_json_body(del_resp).await["ok"], true);
}
