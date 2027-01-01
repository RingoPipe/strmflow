use crate::api::test_support::*;
use crate::models::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};

#[tokio::test]
async fn test_http_task_create_and_update_validation() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let token = db.load_config().unwrap().auth.api_token;
    let strm_tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = strm_tmp.path().join("strm_out");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let base_task = sample_valid_sync_task(&strm_dir);

    type TaskMutator = fn(&mut SyncTask);
    let invalid_cases: Vec<(&str, TaskMutator)> = vec![
        ("negative max_delete_ratio", |t| t.max_delete_ratio = -0.1),
        ("max_delete_ratio > 1.0", |t| t.max_delete_ratio = 1.5),
        ("num_threads > 512", |t| t.num_threads = 513),
        ("meta_download_cap > 512", |t| t.meta_download_cap = 513),
        ("empty strm_output_dir", |t| t.strm_output_dir.clear()),
        ("traversal in strm_output_dir", |t| {
            t.strm_output_dir = "/tmp/strm/../escape".into()
        }),
        ("traversal in local_mount_root", |t| {
            t.local_mount_root = "/mnt/../escape".into()
        }),
        ("traversal in folder_mappings.strm_sub_dir", |t| {
            t.folder_mappings[0].strm_sub_dir = "../escape".into()
        }),
        ("control chars in cloud_base_url", |t| {
            t.cloud_base_url = "smb://nas.local/media\r\ninjected".into()
        }),
    ];

    for (label, mutate) in invalid_cases {
        let mut candidate = base_task.clone();
        mutate(&mut candidate);
        let body = serde_json::to_string(&candidate).unwrap();

        let create_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/tasks")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::from(body.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            create_resp.status(),
            StatusCode::BAD_REQUEST,
            "POST /api/tasks must reject {} with 400",
            label
        );

        let update_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/tasks/task-valid-1")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            update_resp.status(),
            StatusCode::BAD_REQUEST,
            "PUT /api/tasks/:id must reject {} with 400",
            label
        );
    }

    // Absolute strm_sub_dir override pointing to a protected system directory is rejected by root confinement (403)
    let mut protected_override = base_task.clone();
    protected_override.folder_mappings[0].strm_sub_dir = "/etc".into();
    let protected_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/tasks")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(
                    serde_json::to_string(&protected_override).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(protected_resp.status(), StatusCode::FORBIDDEN);

    // Valid create and update succeed with 200 (including multi-SA 320 caps, custom schemes, and absolute strm_sub_dir override)
    let create_ok = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/tasks")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(serde_json::to_string(&base_task).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_ok.status(), StatusCode::OK);

    let override_dir = strm_tmp.path().join("strm_4k");
    let mut updated = base_task;
    updated.name = "Movies Sync Updated".into();
    updated.num_threads = 320;
    updated.meta_download_cap = 320;
    updated.cloud_link_type = CloudLinkType::Custom;
    updated.cloud_base_url = "smb://nas.local/media".into();
    updated.folder_mappings[0].strm_sub_dir = override_dir.to_string_lossy().to_string();
    let update_ok = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/tasks/task-valid-1")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(serde_json::to_string(&updated).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(update_ok.status(), StatusCode::OK);

    let list_resp = app
        .oneshot(
            Request::builder()
                .uri("/api/tasks")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_resp.status(), StatusCode::OK);
    let tasks = read_json_body(list_resp).await;
    assert_eq!(tasks[0]["name"], "Movies Sync Updated");
}

#[tokio::test]
async fn test_http_approvals_routes_auth_csrf_and_handler() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = true;
    cfg.auth.password = hash_password("ApprovalsPass-001!");
    cfg.auth.api_token = "approvals-token-001".to_string();
    db.save_config(&cfg).await.unwrap();

    let login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"admin","password":"ApprovalsPass-001!"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_resp.status(), StatusCode::OK);
    let cookie_pair = login_resp
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();

    // Unauthenticated requests -> 401
    for (method, uri) in [
        ("GET", "/api/approvals"),
        ("POST", "/api/approvals/batch-1/approve"),
        ("POST", "/api/approvals/batch-1/approve/start"),
        ("DELETE", "/api/approvals/batch-1"),
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "{} {} must reject unauthenticated requests",
            method,
            uri
        );
    }

    // Cookie-authenticated mutations without valid CSRF -> 403
    for (method, uri) in [
        ("POST", "/api/approvals/batch-1/approve"),
        ("POST", "/api/approvals/batch-1/approve/start"),
        ("DELETE", "/api/approvals/batch-1"),
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header(header::HOST, "127.0.0.1:8686")
                    .header(header::ORIGIN, "https://evil.example")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "{} {} must reject cross-origin cookie mutations",
            method,
            uri
        );
    }

    // Authenticated GET /api/approvals -> 200 empty array
    let list_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/approvals")
                .header(header::AUTHORIZATION, "Bearer approvals-token-001")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_resp.status(), StatusCode::OK);
    let list_body = read_json_body(list_resp).await;
    assert_eq!(list_body.as_array().unwrap().len(), 0);

    // Authenticated POST /api/approvals/:id/approve (nonexistent batch) -> 400 from handler
    let approve_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/approvals/missing-batch/approve")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::ORIGIN, "http://127.0.0.1:8686")
                .header("sec-fetch-site", "same-origin")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(approve_resp.status(), StatusCode::BAD_REQUEST);

    // Authenticated DELETE /api/approvals/:id -> 200 { ok: true }
    let reject_resp = app
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/approvals/missing-batch")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::ORIGIN, "http://127.0.0.1:8686")
                .header("sec-fetch-site", "same-origin")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reject_resp.status(), StatusCode::OK);
    let reject_body = read_json_body(reject_resp).await;
    assert_eq!(reject_body["ok"], true);
}

#[tokio::test]
async fn test_http_task_folder_mapping_local_mount_path_confinement() {
    use tower::ServiceExt;

    let data_tmp = tempfile::TempDir::new().unwrap();
    let allowed_tmp = tempfile::TempDir::new().unwrap();
    let outside_tmp = tempfile::TempDir::new().unwrap();

    let allowed_root = allowed_tmp.path().join("allowed");
    let strm_dir = allowed_root.join("strm_out");
    let valid_mount_dir = allowed_root.join("mounts").join("movies");
    let nonexistent_mount_dir = allowed_root.join("mounts").join("future_mount");
    let outside_dir = outside_tmp.path().join("outside_secret");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&valid_mount_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    std::fs::write(outside_dir.join("canary.txt"), b"secret-canary").unwrap();

    let cfg = AppConfig::default();
    let token = cfg.auth.api_token.clone();
    let mut state = build_test_api_state(data_tmp.path(), &cfg);
    state.allowed_local_roots = vec![allowed_root.clone()];
    state.coord.allowed_local_roots = vec![allowed_root.clone()];
    let coord = state.coord.clone();
    let app = crate::api::build_router(state);

    let mut base_task = sample_valid_sync_task(&strm_dir);
    base_task.strm_mode = StrmMode::Local;
    base_task.meta_download_source = MetaDownloadSource::LocalMount;
    base_task.meta_exts = ".txt;.nfo".into();
    base_task.folder_mappings[0].local_mount_path = valid_mount_dir.to_string_lossy().to_string();

    // Seed a valid task so PUT /api/tasks/:id tests update an existing record.
    let seed_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/tasks")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(serde_json::to_string(&base_task).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(seed_resp.status(), StatusCode::OK);

    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut disallowed_paths: Vec<(&str, String)> = vec![
        ("protected system directory", "/etc".into()),
        (
            "application data-dir",
            data_tmp.path().to_string_lossy().to_string(),
        ),
        (
            "directory outside allowed-local-roots",
            outside_dir.to_string_lossy().to_string(),
        ),
    ];

    #[cfg(unix)]
    {
        let escape_link = allowed_root.join("mounts").join("symlink_escape");
        std::os::unix::fs::symlink(&outside_dir, &escape_link).unwrap();
        disallowed_paths.push((
            "symlink escaping allowed-local-roots",
            escape_link.to_string_lossy().to_string(),
        ));
    }

    for (label, bad_mount_path) in &disallowed_paths {
        let mut candidate = base_task.clone();
        candidate.id = format!("task-bad-{}", label.replace(' ', "-"));
        candidate.folder_mappings[0].local_mount_path = bad_mount_path.clone();
        let body = serde_json::to_string(&candidate).unwrap();

        let create_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/tasks")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::from(body.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            create_resp.status(),
            StatusCode::FORBIDDEN,
            "POST /api/tasks must reject local_mount_path ({}) with 403",
            label
        );

        let update_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/tasks/task-valid-1")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            update_resp.status(),
            StatusCode::FORBIDDEN,
            "PUT /api/tasks/:id must reject local_mount_path ({}) with 403",
            label
        );
    }

    // Valid existing and non-existent local_mount_path inside --allowed-local-roots succeed on POST and PUT.
    for (label, good_mount_path) in [
        ("existing inside allowed-local-roots", &valid_mount_dir),
        (
            "non-existent inside allowed-local-roots",
            &nonexistent_mount_dir,
        ),
    ] {
        let mut create_task = base_task.clone();
        create_task.id = format!("task-good-{}", label.replace(' ', "-"));
        create_task.folder_mappings[0].local_mount_path =
            good_mount_path.to_string_lossy().to_string();
        let create_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/tasks")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::from(serde_json::to_string(&create_task).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            create_resp.status(),
            StatusCode::OK,
            "POST /api/tasks must allow local_mount_path ({})",
            label
        );

        let update_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/tasks/task-valid-1")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::from(serde_json::to_string(&create_task).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            update_resp.status(),
            StatusCode::OK,
            "PUT /api/tasks/:id must allow local_mount_path ({})",
            label
        );
    }

    // Defense-in-depth: a task persisted directly in SQLite with a disallowed local_mount_path
    // must still be blocked at FullLocal sync execution time before WalkDir reads outside files.
    let mut persisted_bad_task = base_task.clone();
    persisted_bad_task.id = "task-persisted-outside".into();
    persisted_bad_task.drive_id.clear();
    persisted_bad_task.folder_mappings[0].strm_sub_dir = "escaped".into();
    persisted_bad_task.folder_mappings[0].local_mount_path =
        outside_dir.to_string_lossy().to_string();
    coord.db.upsert_task(&persisted_bad_task).await.unwrap();

    let sync_err = coord
        .run_task_full_sync(
            &persisted_bad_task.id,
            SyncTriggerMode::FullLocal,
            false,
            false,
        )
        .await
        .expect_err("FullLocal sync must reject persisted local_mount_path outside allowlist");
    assert!(
        crate::filemanager::is_access_denied_error(&sync_err.to_string()),
        "expected access-denied error, got: {}",
        sync_err
    );
    assert!(
        !strm_dir.join("escaped").join("canary.txt").exists(),
        "canary.txt from disallowed mount path must not be copied into strm_output_dir"
    );

    // Defense-in-depth: a valid local_mount_path inside --allowed-local-roots succeeds in FullLocal sync.
    std::fs::write(valid_mount_dir.join("allowed.txt"), b"ok-meta").unwrap();
    let mut persisted_good_task = base_task;
    persisted_good_task.id = "task-persisted-inside".into();
    persisted_good_task.drive_id.clear();
    persisted_good_task.folder_mappings[0].strm_sub_dir = "inside".into();
    persisted_good_task.folder_mappings[0].local_mount_path =
        valid_mount_dir.to_string_lossy().to_string();
    coord.db.upsert_task(&persisted_good_task).await.unwrap();

    let stats = coord
        .run_task_full_sync(
            &persisted_good_task.id,
            SyncTriggerMode::FullLocal,
            false,
            false,
        )
        .await
        .expect("FullLocal sync must succeed for local_mount_path inside allowlist");
    assert_eq!(stats.meta_downloaded, 1);
    assert_eq!(
        std::fs::read_to_string(strm_dir.join("inside").join("allowed.txt")).unwrap(),
        "ok-meta"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_create_and_update_task_respect_blocking_fs_semaphore() {
    use std::sync::Arc;
    use std::time::Duration;
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let work_tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = work_tmp.path().join("strm_out");
    std::fs::create_dir_all(&strm_dir).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    let token = cfg.auth.api_token.clone();
    let mut state = build_test_api_state(tmp.path(), &cfg);
    let coord = state.coord.clone();
    let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
    state.blocking_fs_semaphore = Arc::clone(&bounded_sem);

    let app = crate::api::build_router(state);
    let task = sample_valid_sync_task(&strm_dir);
    let body = serde_json::to_string(&task).unwrap();

    // Verify POST /api/tasks waits when blocking_fs_semaphore is exhausted.
    let held_create = bounded_sem.clone().acquire_owned().await.unwrap();
    let app_create = app.clone();
    let token_create = token.clone();
    let body_create = body.clone();
    let mut create_handle = tokio::spawn(async move {
        app_create
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/tasks")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token_create))
                    .body(Body::from(body_create))
                    .unwrap(),
            )
            .await
            .unwrap()
    });
    assert!(
        tokio::time::timeout(Duration::from_millis(80), &mut create_handle)
            .await
            .is_err(),
        "create_task must wait when blocking_fs_semaphore is exhausted"
    );
    drop(held_create);
    let create_resp = tokio::time::timeout(Duration::from_secs(2), create_handle)
        .await
        .expect("create_task must complete once permit is released")
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::OK);

    // Verify PUT /api/tasks/:id waits when blocking_fs_semaphore is exhausted.
    let held_update = bounded_sem.clone().acquire_owned().await.unwrap();
    let mut update_handle = tokio::spawn(async move {
        app.oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("/api/tasks/{}", task.id))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap()
    });
    assert!(
        tokio::time::timeout(Duration::from_millis(80), &mut update_handle)
            .await
            .is_err(),
        "update_task must wait when blocking_fs_semaphore is exhausted"
    );
    drop(held_update);
    let update_resp = tokio::time::timeout(Duration::from_secs(2), update_handle)
        .await
        .expect("update_task must complete once permit is released")
        .unwrap();
    assert_eq!(update_resp.status(), StatusCode::OK);
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_http_async_task_run_start_and_status() {
    use std::time::Duration;
    use tower::ServiceExt;

    let db_tmp = tempfile::TempDir::new().unwrap();
    let media_tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = media_tmp.path().join("strm_out");
    let mount_dir = media_tmp.path().join("mount_src");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::write(mount_dir.join("Movie.mkv"), b"video-placeholder").unwrap();

    let cfg = AppConfig::default();
    let token = cfg.auth.api_token.clone();
    let mut state = build_test_api_state(db_tmp.path(), &cfg);
    state.allowed_local_roots = vec![media_tmp.path().to_path_buf()];
    state.coord.allowed_local_roots = vec![media_tmp.path().to_path_buf()];
    let coord = state.coord.clone();

    let mut task = sample_valid_sync_task(&strm_dir);
    task.id = "task-async-1".into();
    task.drive_id = String::new();
    task.local_mount_root = mount_dir.to_string_lossy().to_string();
    task.folder_mappings = vec![];
    task.strm_mode = StrmMode::Local;
    task.min_video_size_mb = 0;
    coord.db.upsert_task(&task).await.unwrap();

    let app = crate::api::build_router(state);

    // Unknown task -> 404
    let missing_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/tasks/nonexistent/run/start")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(r#"{"mode":"full_local","dry_run":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_resp.status(), StatusCode::NOT_FOUND);

    // Unknown job_id -> 404
    let missing_job = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/tasks/runs/no-such-job")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_job.status(), StatusCode::NOT_FOUND);

    // Duplicate guard when task_sync job is already active
    let held_job = coord.begin_job("task_sync", &task.id, &task.name, "测试中", "运行中");
    let dup_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/tasks/task-async-1/run/start")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(r#"{"mode":"full_local","dry_run":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dup_resp.status(), StatusCode::OK);
    let dup_json = read_json_body(dup_resp).await;
    assert_eq!(dup_json["started"], false);
    assert_eq!(dup_json["job_id"], held_job.id());
    drop(held_job);

    // Launch real async dry-run full_local sync and poll until completed
    let start_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/tasks/task-async-1/run/start")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(r#"{"mode":"full_local","dry_run":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(start_resp.status(), StatusCode::OK);
    let start_json = read_json_body(start_resp).await;
    assert_eq!(start_json["started"], true);
    let job_id = start_json["job_id"].as_str().unwrap().to_string();
    assert!(!job_id.is_empty());

    let mut final_outcome = serde_json::Value::Null;
    for _ in 0..50 {
        let status_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(format!("/api/tasks/runs/{}", job_id))
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(status_resp.status(), StatusCode::OK);
        let body = read_json_body(status_resp).await;
        if body["status"] != "running" {
            final_outcome = body;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    assert_eq!(
        final_outcome["status"], "completed",
        "unexpected outcome: {}",
        final_outcome
    );
    assert_eq!(final_outcome["task_id"], "task-async-1");
    assert_eq!(final_outcome["stats"]["dry_run"], true);
    assert_eq!(final_outcome["stats"]["strm_created"], 1);
    coord.drain_background_tasks(Duration::from_secs(2)).await;
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_http_reject_approval_batch_conflict_while_claimed() {
    use tower::ServiceExt;

    let data_tmp = tempfile::TempDir::new().unwrap();
    let strm_tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    let token = cfg.auth.api_token.clone();
    let state = build_test_api_state(data_tmp.path(), &cfg);
    let coord = state.coord.clone();
    let db = coord.db.clone();
    let app = crate::api::build_router(state);

    let mut task = sample_valid_sync_task(strm_tmp.path());
    task.oversized_meta_approval_enabled = true;
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch-http-conflict".into(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: chrono::Utc::now(),
        reason: "oversized meta awaiting approval".into(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: vec![PendingOversizedMetaItem {
            item_key: "big-http.nfo".into(),
            drive_id: task.drive_id.clone(),
            file_id: "file-http-1".into(),
            rel_path: "big-http.nfo".into(),
            full_cloud_path: "/big-http.nfo".into(),
            dst_path: strm_tmp
                .path()
                .join("big-http.nfo")
                .to_string_lossy()
                .to_string(),
            local_mount_root: String::new(),
            use_local_mount: false,
            file_size: 3 * 1024 * 1024,
            limit_mb: 1,
        }],
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    let claim_guard = coord
        .try_claim_pending_approval(&batch.id)
        .expect("claim guard");

    let conflict_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/approvals/{}?mute=true", batch.id))
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(conflict_resp.status(), StatusCode::CONFLICT);
    let conflict_body = read_json_body(conflict_resp).await;
    assert_eq!(
        conflict_body["error"],
        crate::engine::ApprovalBatchInFlightError::new(&batch.id).to_string()
    );

    assert!(db.get_pending_approval(&batch.id).await.unwrap().is_some());
    assert!(db
        .list_ignored_oversized_meta(&task.id)
        .await
        .unwrap()
        .is_empty());
    assert!(
        db.get_task(&task.id)
            .await
            .unwrap()
            .unwrap()
            .oversized_meta_approval_enabled
    );

    drop(claim_guard);

    let ok_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/approvals/{}?mute=true", batch.id))
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_resp.status(), StatusCode::OK);
    let ok_body = read_json_body(ok_resp).await;
    assert_eq!(ok_body["ok"], true);

    assert!(db.get_pending_approval(&batch.id).await.unwrap().is_none());
    assert_eq!(
        db.list_ignored_oversized_meta(&task.id)
            .await
            .unwrap()
            .get("big-http.nfo"),
        Some(&(3 * 1024 * 1024))
    );
    assert!(
        !db.get_task(&task.id)
            .await
            .unwrap()
            .unwrap()
            .oversized_meta_approval_enabled
    );

    let idempotent_resp = app
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/approvals/{}", batch.id))
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(idempotent_resp.status(), StatusCode::OK);
    let idempotent_body = read_json_body(idempotent_resp).await;
    assert_eq!(idempotent_body["ok"], true);
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_http_task_mount_path_trimming_and_field_error_diagnostics() {
    use tower::ServiceExt;

    let data_tmp = tempfile::TempDir::new().unwrap();
    let allowed_tmp = tempfile::TempDir::new().unwrap();
    let outside_tmp = tempfile::TempDir::new().unwrap();

    let allowed_root = allowed_tmp.path().join("allowed");
    let strm_dir = allowed_root.join("strm_out");
    let mount_root_dir = allowed_root.join("mounts").join("root");
    let override_mount_dir = allowed_root.join("mounts").join("override");
    let outside_dir = outside_tmp.path().join("outside");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_root_dir).unwrap();
    std::fs::create_dir_all(&override_mount_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let cfg = AppConfig::default();
    let token = cfg.auth.api_token.clone();
    let mut state = build_test_api_state(data_tmp.path(), &cfg);
    state.allowed_local_roots = vec![allowed_root.clone()];
    state.coord.allowed_local_roots = vec![allowed_root.clone()];
    let coord = state.coord.clone();
    let app = crate::api::build_router(state);

    let mut create_task = sample_valid_sync_task(&strm_dir);
    create_task.id = "task-trim-1".into();
    create_task.local_mount_root = format!("  {}  ", mount_root_dir.to_string_lossy());
    create_task.folder_mappings = vec![
        TaskFolderMapping {
            cloud_path: "/Anime".into(),
            cloud_folder_id: "fld-1".into(),
            strm_sub_dir: "Anime".into(),
            local_mount_path: "   \t  ".into(),
        },
        TaskFolderMapping {
            cloud_path: "/Movies".into(),
            cloud_folder_id: "fld-2".into(),
            strm_sub_dir: "Movies".into(),
            local_mount_path: format!("  {}  ", override_mount_dir.to_string_lossy()),
        },
    ];

    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/tasks")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(serde_json::to_string(&create_task).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::OK);
    let created_body = read_json_body(create_resp).await;
    assert_eq!(
        created_body["local_mount_root"],
        mount_root_dir.to_string_lossy().as_ref()
    );
    assert_eq!(created_body["folder_mappings"][0]["local_mount_path"], "");
    assert_eq!(
        created_body["folder_mappings"][1]["local_mount_path"],
        override_mount_dir.to_string_lossy().as_ref()
    );

    // PUT trims whitespace-only local_mount_root and local_mount_path cleanly
    let mut update_task = create_task.clone();
    update_task.local_mount_root = "   ".into();
    update_task.folder_mappings[1].local_mount_path = " \n ".into();
    let update_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/tasks/task-trim-1")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(serde_json::to_string(&update_task).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(update_resp.status(), StatusCode::OK);
    let updated_body = read_json_body(update_resp).await;
    assert_eq!(updated_body["local_mount_root"], "");
    assert_eq!(updated_body["folder_mappings"][1]["local_mount_path"], "");

    let stored = coord.db.get_task("task-trim-1").await.unwrap().unwrap();
    assert_eq!(stored.local_mount_root, "");
    assert_eq!(stored.folder_mappings[0].local_mount_path, "");
    assert_eq!(stored.folder_mappings[1].local_mount_path, "");

    // Error responses include the failing field name while preserving 403 status
    let mut bad_mapping_task = create_task.clone();
    bad_mapping_task.local_mount_root = mount_root_dir.to_string_lossy().to_string();
    bad_mapping_task.folder_mappings[0].local_mount_path =
        outside_dir.to_string_lossy().to_string();
    let bad_mapping_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/tasks/task-trim-1")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(
                    serde_json::to_string(&bad_mapping_task).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_mapping_resp.status(), StatusCode::FORBIDDEN);
    let bad_mapping_body = read_json_body(bad_mapping_resp).await;
    let bad_mapping_err = bad_mapping_body["error"].as_str().unwrap_or_default();
    assert!(
        bad_mapping_err.contains("folder_mappings[0].local_mount_path"),
        "expected failing field name in error, got: {}",
        bad_mapping_err
    );

    let mut bad_root_task = create_task;
    bad_root_task.local_mount_root = outside_dir.to_string_lossy().to_string();
    bad_root_task.folder_mappings[0].local_mount_path.clear();
    bad_root_task.folder_mappings[1].local_mount_path.clear();
    let bad_root_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/tasks")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(serde_json::to_string(&bad_root_task).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_root_resp.status(), StatusCode::FORBIDDEN);
    let bad_root_body = read_json_body(bad_root_resp).await;
    let bad_root_err = bad_root_body["error"].as_str().unwrap_or_default();
    assert!(
        bad_root_err.contains("local_mount_root"),
        "expected failing field name in error, got: {}",
        bad_root_err
    );
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_http_async_approval_start_duplicate_and_background_completion() {
    use std::time::Duration;
    use tower::ServiceExt;

    let data_tmp = tempfile::TempDir::new().unwrap();
    let media_tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = media_tmp.path().join("strm_out");
    let mount_dir = media_tmp.path().join("mount_src");
    std::fs::create_dir_all(&strm_dir).unwrap();
    std::fs::create_dir_all(&mount_dir).unwrap();
    std::fs::write(mount_dir.join("ep1.mka"), b"oversized-meta-payload").unwrap();

    let cfg = AppConfig::default();
    let token = cfg.auth.api_token.clone();
    let state = build_test_api_state(data_tmp.path(), &cfg);
    let coord = state.coord.clone();
    let db = coord.db.clone();
    let app = crate::api::build_router(state);

    // Missing batch -> 404
    let missing_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/approvals/missing-batch/approve/start")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_resp.status(), StatusCode::NOT_FOUND);

    let mut task = sample_valid_sync_task(&strm_dir);
    task.id = "task-async-appr".into();
    task.oversized_meta_approval_enabled = true;
    db.upsert_task(&task).await.unwrap();

    let batch = PendingApprovalBatch {
        id: "batch-async-meta".into(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: chrono::Utc::now(),
        reason: "oversized meta batch".into(),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: vec![PendingOversizedMetaItem {
            item_key: "ep1.mka".into(),
            drive_id: task.drive_id.clone(),
            file_id: "file-ep1".into(),
            rel_path: "ep1.mka".into(),
            full_cloud_path: "/ep1.mka".into(),
            dst_path: strm_dir.join("ep1.mka").to_string_lossy().to_string(),
            local_mount_root: mount_dir.to_string_lossy().to_string(),
            use_local_mount: true,
            file_size: 256 * 1024 * 1024,
            limit_mb: 100,
        }],
        media_migration_items: Vec::new(),
    };
    db.save_pending_approval(&batch).await.unwrap();

    // Already claimed batch -> 409 Conflict
    let claim_guard = coord
        .try_claim_pending_approval(&batch.id)
        .expect("claim guard");
    let conflict_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/approvals/{}/approve/start", batch.id))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(r#"{"selected_keys":["ep1.mka"]}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(conflict_resp.status(), StatusCode::CONFLICT);
    drop(claim_guard);

    let empty_sel_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/approvals/{}/approve/start", batch.id))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(r#"{"selected_keys":[]}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(empty_sel_resp.status(), StatusCode::BAD_REQUEST);
    assert!(!strm_dir.join("ep1.mka").exists());
    assert!(db.get_pending_approval(&batch.id).await.unwrap().is_some());

    // Start async approval and verify immediate job_id response + background completion
    let start_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/approvals/{}/approve/start", batch.id))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(r#"{"selected_keys":["ep1.mka"]}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(start_resp.status(), StatusCode::OK);
    let start_json = read_json_body(start_resp).await;
    assert_eq!(start_json["started"], true);
    assert!(!start_json["job_id"].as_str().unwrap_or_default().is_empty());

    assert!(coord.drain_background_tasks(Duration::from_secs(5)).await);
    assert_eq!(
        std::fs::read_to_string(strm_dir.join("ep1.mka")).unwrap(),
        "oversized-meta-payload"
    );
    assert!(db.get_pending_approval(&batch.id).await.unwrap().is_none());
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_http_task_mount_check_group_id_validation() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let token = db.load_config().unwrap().auth.api_token;
    let strm_tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = strm_tmp.path().join("strm_mount_task");
    std::fs::create_dir_all(&strm_dir).unwrap();

    let mut cfg = db.load_config().unwrap();
    cfg.mount_checks = vec![CloudStatusRule {
        id: "mc-valid-1".into(),
        name: "主挂载检测".into(),
        enabled: true,
        sign_file: String::new(),
        sign_file_url: String::new(),
    }];
    db.save_config(&cfg).await.unwrap();

    let mut invalid_task = sample_valid_sync_task(&strm_dir);
    invalid_task.id = "task-mc-1".into();
    invalid_task.mount_check_group_id = "mc-nonexistent".into();
    let invalid_body = serde_json::to_string(&invalid_task).unwrap();

    // POST /api/tasks rejects unknown mount_check_group_id with 400.
    let create_bad = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/tasks")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(invalid_body.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_bad.status(), StatusCode::BAD_REQUEST);
    let create_bad_json = read_json_body(create_bad).await;
    assert!(create_bad_json["error"]
        .as_str()
        .unwrap_or_default()
        .contains("mc-nonexistent"));

    // PUT /api/tasks/:id rejects unknown mount_check_group_id with 400.
    let update_bad = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/tasks/task-mc-1")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(invalid_body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(update_bad.status(), StatusCode::BAD_REQUEST);
    let update_bad_json = read_json_body(update_bad).await;
    assert!(update_bad_json["error"]
        .as_str()
        .unwrap_or_default()
        .contains("mc-nonexistent"));

    // Existing mount_check_group_id succeeds on POST /api/tasks.
    let mut valid_task = sample_valid_sync_task(&strm_dir);
    valid_task.id = "task-mc-1".into();
    valid_task.mount_check_group_id = " mc-valid-1 ".into();
    let create_ok = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/tasks")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(serde_json::to_string(&valid_task).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_ok.status(), StatusCode::OK);
    let created_json = read_json_body(create_ok).await;
    assert_eq!(created_json["mount_check_group_id"], "mc-valid-1");

    // Empty mount_check_group_id succeeds on PUT /api/tasks/:id (unbinding).
    valid_task.mount_check_group_id.clear();
    let update_ok = app
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/tasks/task-mc-1")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(serde_json::to_string(&valid_task).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(update_ok.status(), StatusCode::OK);
    let updated_json = read_json_body(update_ok).await;
    assert_eq!(updated_json["mount_check_group_id"], "");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_task_create_and_update_recheck_mount_check_group_after_blocking_fs() {
    use std::sync::Arc;
    use std::time::Duration;
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let work_tmp = tempfile::TempDir::new().unwrap();
    let strm_dir = work_tmp.path().join("strm_mount_race");
    std::fs::create_dir_all(&strm_dir).unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.mount_checks = vec![CloudStatusRule {
        id: "mc-race".into(),
        name: "并发检测组".into(),
        enabled: true,
        sign_file: String::new(),
        sign_file_url: String::new(),
    }];
    let token = cfg.auth.api_token.clone();
    let mut state = build_test_api_state(tmp.path(), &cfg);
    let coord = state.coord.clone();
    let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
    state.blocking_fs_semaphore = Arc::clone(&bounded_sem);

    let app = crate::api::build_router(state);

    // Pause POST /api/tasks in blocking FS validation while mc-race is deleted from config.
    let held_create = bounded_sem.clone().acquire_owned().await.unwrap();
    let mut create_task_req = sample_valid_sync_task(&strm_dir);
    create_task_req.id = "task-race-create".into();
    create_task_req.mount_check_group_id = "mc-race".into();
    let create_body = serde_json::to_string(&create_task_req).unwrap();

    let app_create = app.clone();
    let token_create = token.clone();
    let mut create_handle = tokio::spawn(async move {
        app_create
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/tasks")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {}", token_create))
                    .body(Body::from(create_body))
                    .unwrap(),
            )
            .await
            .unwrap()
    });
    assert!(
        tokio::time::timeout(Duration::from_millis(80), &mut create_handle)
            .await
            .is_err(),
        "create_task must pause on blocking_fs_semaphore"
    );

    coord
        .db
        .update_config(|live| {
            live.mount_checks.clear();
            Ok(())
        })
        .await
        .unwrap();

    drop(held_create);
    let create_resp = tokio::time::timeout(Duration::from_secs(2), create_handle)
        .await
        .expect("create_task must complete once permit is released")
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::BAD_REQUEST);
    let create_err = read_json_body(create_resp).await;
    assert!(create_err["error"]
        .as_str()
        .unwrap_or_default()
        .contains("mc-race"));
    assert!(
        coord
            .db
            .get_task("task-race-create")
            .await
            .unwrap()
            .is_none(),
        "task referencing concurrently deleted rule must not be persisted on create"
    );

    // Restore mc-race, seed an unbound task, then pause PUT /api/tasks/:id while mc-race is deleted.
    coord
        .db
        .update_config(|live| {
            live.mount_checks = vec![CloudStatusRule {
                id: "mc-race".into(),
                name: "并发检测组".into(),
                enabled: true,
                sign_file: String::new(),
                sign_file_url: String::new(),
            }];
            Ok(())
        })
        .await
        .unwrap();
    let mut existing_task = sample_valid_sync_task(&strm_dir);
    existing_task.id = "task-race-update".into();
    existing_task.mount_check_group_id.clear();
    coord.db.upsert_task(&existing_task).await.unwrap();

    let held_update = bounded_sem.clone().acquire_owned().await.unwrap();
    let mut update_task_req = existing_task.clone();
    update_task_req.mount_check_group_id = "mc-race".into();
    let update_body = serde_json::to_string(&update_task_req).unwrap();

    let mut update_handle = tokio::spawn(async move {
        app.oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/tasks/task-race-update")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::from(update_body))
                .unwrap(),
        )
        .await
        .unwrap()
    });
    assert!(
        tokio::time::timeout(Duration::from_millis(80), &mut update_handle)
            .await
            .is_err(),
        "update_task must pause on blocking_fs_semaphore"
    );

    coord
        .db
        .update_config(|live| {
            live.mount_checks.clear();
            Ok(())
        })
        .await
        .unwrap();

    drop(held_update);
    let update_resp = tokio::time::timeout(Duration::from_secs(2), update_handle)
        .await
        .expect("update_task must complete once permit is released")
        .unwrap();
    assert_eq!(update_resp.status(), StatusCode::BAD_REQUEST);
    let update_err = read_json_body(update_resp).await;
    assert!(update_err["error"]
        .as_str()
        .unwrap_or_default()
        .contains("mc-race"));
    let persisted = coord
        .db
        .get_task("task-race-update")
        .await
        .unwrap()
        .expect("existing task must remain present");
    assert_eq!(
        persisted.mount_check_group_id, "",
        "existing task must not be updated to reference concurrently deleted rule"
    );

    coord.shutdown_log_writer().await;
}
