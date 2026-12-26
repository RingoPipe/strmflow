use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn test_proxy_emby_poster_endpoint_hardening() {
    use tower::ServiceExt;

    async fn stub_poster(AxumPath(item_id): AxumPath<String>) -> Response {
        match item_id.as_str() {
            "jpeg" => (
                [(header::CONTENT_TYPE, "IMAGE/JPEG; charset=binary")],
                b"fake-jpeg".to_vec(),
            )
                .into_response(),
            "png" => ([(header::CONTENT_TYPE, "image/png")], b"fake-png".to_vec()).into_response(),
            "webp" => (
                [(header::CONTENT_TYPE, "image/webp")],
                b"fake-webp".to_vec(),
            )
                .into_response(),
            "gif" => ([(header::CONTENT_TYPE, "image/gif")], b"fake-gif".to_vec()).into_response(),
            "avif" => (
                [(header::CONTENT_TYPE, "image/avif")],
                b"fake-avif".to_vec(),
            )
                .into_response(),
            "canary123" => (
                [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                r#"<div data-marker="inert">canary</div>"#,
            )
                .into_response(),
            "svg123" => (
                [(header::CONTENT_TYPE, "image/svg+xml")],
                "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>",
            )
                .into_response(),
            "noct" => Response::builder()
                .status(StatusCode::OK)
                .body(Body::from(b"no-content-type".to_vec()))
                .unwrap(),
            "oversized" => (
                [(header::CONTENT_TYPE, "image/jpeg")],
                vec![0x55u8; IntegrationDispatcher::MAX_EMBY_POSTER_BYTES + 1],
            )
                .into_response(),
            "oversized_chunked" => {
                let chunk_size = 64 * 1024;
                let total_chunks = (IntegrationDispatcher::MAX_EMBY_POSTER_BYTES / chunk_size) + 2;
                let chunks =
                    (0..total_chunks).map(move |_| Ok::<_, Infallible>(vec![0x66u8; chunk_size]));
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "image/png")
                    .body(Body::from_stream(futures::stream::iter(chunks)))
                    .unwrap()
            }
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }

    let stub_app = Router::new().route("/emby/Items/:item_id/Images/Primary", get(stub_poster));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, stub_app).await;
    });

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "poster-test-token".into();
    cfg.emby_servers = vec![EmbyServerConfig {
        id: "emby-test".into(),
        name: "Stub Emby".into(),
        server_type: crate::models::MediaServerType::Emby,
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "stub-key".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: vec![],
    }];
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state);

    // Allowed raster image types succeed with canonical Content-Type and hardening headers
    for (item_id, expected_ct, expected_body) in [
        ("jpeg", "image/jpeg", b"fake-jpeg".as_slice()),
        ("png", "image/png", b"fake-png".as_slice()),
        ("webp", "image/webp", b"fake-webp".as_slice()),
        ("gif", "image/gif", b"fake-gif".as_slice()),
        ("avif", "image/avif", b"fake-avif".as_slice()),
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/emby/poster/emby-test/{}", item_id))
                    .header(header::AUTHORIZATION, "Bearer poster-test-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "item {} should succeed",
            item_id
        );
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some(expected_ct)
        );
        assert_eq!(
            resp.headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        assert_eq!(
            resp.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("private, max-age=3600, stale-while-revalidate=600")
        );
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(body.as_ref(), expected_body);
    }

    // Rejected active MIME types, missing Content-Type, and oversized bodies must not return 200
    for rejected_id in [
        "canary123",
        "svg123",
        "noct",
        "oversized",
        "oversized_chunked",
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/emby/poster/emby-test/{}", rejected_id))
                    .header(header::AUTHORIZATION, "Bearer poster-test-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_ne!(
            resp.status(),
            StatusCode::OK,
            "rejected item {} must not return 200",
            rejected_id
        );
        let ctype = resp
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            !ctype.contains("text/html") && !ctype.contains("image/svg+xml"),
            "rejected item {} leaked unsafe Content-Type: {}",
            rejected_id,
            ctype
        );
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let body_str = String::from_utf8_lossy(&body);
        assert!(
            !body_str.contains("canary") && !body_str.contains("<svg"),
            "rejected item {} leaked upstream payload",
            rejected_id
        );
    }
}

#[tokio::test]
async fn test_clear_file_logs_flushes_and_recreates_today_log() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let log_dir = tmp.path().join("logs");
    let db = crate::db::Database::open(&data_dir.join("clear_logs.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = true;
    cfg.logging.log_dir = log_dir.to_string_lossy().to_string();
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let state = ApiState {
        coord: coord.clone(),
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        webhook_grace: Arc::new(Mutex::new(WebhookGraceState::default())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
        import_root: tmp.path().to_path_buf(),
        metrics_handle: crate::metrics::install_prometheus_recorder()
            .expect("install prometheus recorder"),
        metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
        allowed_local_roots: Vec::new(),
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

    coord.emit_log("INFO", "ClearLogsTest", "before-clear-entry");
    let today_file = log_dir.join(format!(
        "strmflow-{}.log",
        chrono::Utc::now().format("%Y-%m-%d")
    ));
    let mut initial = String::new();
    for _ in 0..40 {
        if let Ok(s) = std::fs::read_to_string(&today_file) {
            if s.contains("before-clear-entry") {
                initial = s;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(initial.contains("before-clear-entry"));

    let Json(resp) = clear_file_logs(State(state)).await.unwrap();
    assert_eq!(resp["removed_files"].as_u64(), Some(1));

    coord.emit_log("INFO", "ClearLogsTest", "after-clear-entry");
    let mut after = String::new();
    for _ in 0..40 {
        if let Ok(s) = std::fs::read_to_string(&today_file) {
            if s.contains("after-clear-entry") {
                after = s;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        after.contains("after-clear-entry"),
        "expected recreated today log file to contain after-clear-entry, got: {}",
        after
    );
    assert!(
        !after.contains("before-clear-entry"),
        "expected old log content to be cleared, got: {}",
        after
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_clear_file_logs_revalidates_log_dir_and_preserves_non_logs_and_symlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allow_base = tmp.path().join("allowed");
    let outside_dir = tmp.path().join("outside");
    let valid_log_dir = allow_base.join("logs");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allow_base).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    std::fs::create_dir_all(&valid_log_dir).unwrap();

    // Populate outside_dir with canary.txt and a fake strmflow log
    let outside_canary = outside_dir.join("canary.txt");
    let outside_log = outside_dir.join("strmflow-2026-01-01.log");
    std::fs::write(&outside_canary, "outside-canary").unwrap();
    std::fs::write(&outside_log, "outside-log").unwrap();

    // Part A: Tampered/legacy DB config pointing outside --allowed-local-roots
    let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = false;
    cfg.logging.log_save_enabled = true;
    cfg.logging.log_dir = outside_dir.to_string_lossy().to_string();
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db.clone(),
        crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_allowed_local_roots(vec![allow_base.clone()]);

    // emit_log must skip disk write when logging.log_dir fails confinement
    coord.emit_log("INFO", "ConfinementTest", "must-not-be-written-outside");
    coord.flush_and_close_log_writer().await;
    let outside_today = outside_dir.join(format!(
        "strmflow-{}.log",
        chrono::Utc::now().format("%Y-%m-%d")
    ));
    assert!(
        !outside_today.exists(),
        "emit_log must not create log files outside allowed roots"
    );

    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let state = ApiState {
        coord: coord.clone(),
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        webhook_grace: Arc::new(Mutex::new(WebhookGraceState::default())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
        import_root: data_dir,
        metrics_handle: crate::metrics::install_prometheus_recorder()
            .expect("install prometheus recorder"),
        metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
        allowed_local_roots: vec![allow_base.clone()],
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

    let err = clear_file_logs(State(state.clone())).await.unwrap_err();
    assert_eq!(err.0, StatusCode::FORBIDDEN);
    assert!(
        outside_canary.exists(),
        "outside canary.txt must remain intact"
    );
    assert!(outside_log.exists(), "outside log must remain intact");

    // Part B: Valid log_dir inside --allowed-local-roots deletes only regular strmflow-*.log files
    let valid_daily = valid_log_dir.join("strmflow-2026-01-01.log");
    let valid_rotated = valid_log_dir.join("strmflow-2026-01-01.1.log");
    let inside_canary = valid_log_dir.join("canary.txt");
    let other_log = valid_log_dir.join("other.log");
    std::fs::write(&valid_daily, "daily").unwrap();
    std::fs::write(&valid_rotated, "rotated").unwrap();
    std::fs::write(&inside_canary, "keep-me").unwrap();
    std::fs::write(&other_log, "keep-other").unwrap();

    #[cfg(unix)]
    let symlink_log = {
        let link = valid_log_dir.join("strmflow-2026-01-02.log");
        std::os::unix::fs::symlink(&outside_canary, &link).unwrap();
        link
    };

    let mut valid_cfg = db.load_config().unwrap();
    valid_cfg.logging.log_dir = valid_log_dir.to_string_lossy().to_string();
    db.save_config(&valid_cfg).await.unwrap();
    coord.update_logging_config(valid_cfg.logging.clone());

    let Json(resp) = clear_file_logs(State(state)).await.unwrap();
    assert_eq!(resp["removed_files"].as_u64(), Some(2));
    assert!(
        !valid_daily.exists(),
        "daily strmflow log should be removed"
    );
    assert!(
        !valid_rotated.exists(),
        "rotated strmflow log should be removed"
    );
    assert!(inside_canary.exists(), "canary.txt must be preserved");
    assert!(
        other_log.exists(),
        "non-strmflow .log file must be preserved"
    );
    #[cfg(unix)]
    {
        assert!(
            std::fs::symlink_metadata(&symlink_log).is_ok(),
            "symlink matching strmflow-*.log must not be deleted"
        );
        assert!(
            outside_canary.exists(),
            "symlink target outside_canary must remain intact"
        );
    }

    coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_clear_file_logs_respects_blocking_fs_semaphore() {
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let work_tmp = tempfile::TempDir::new().unwrap();
    let log_dir = work_tmp.path().join("logs");
    std::fs::create_dir_all(&log_dir).unwrap();
    std::fs::write(log_dir.join("strmflow-2026-01-01.log"), "old log\n").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.logging.log_dir = log_dir.to_string_lossy().to_string();
    let token = cfg.auth.api_token.clone();
    let mut state = build_test_api_state(tmp.path(), &cfg);
    let coord = state.coord.clone();
    let bounded_sem = Arc::new(tokio::sync::Semaphore::new(1));
    state.blocking_fs_semaphore = Arc::clone(&bounded_sem);

    let held_permit = bounded_sem.clone().acquire_owned().await.unwrap();
    let app = build_router(state);

    let mut handle = tokio::spawn(async move {
        app.oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logs/clear-files")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
    });

    assert!(
        tokio::time::timeout(Duration::from_millis(80), &mut handle)
            .await
            .is_err(),
        "clear_file_logs must wait when blocking_fs_semaphore is exhausted"
    );

    drop(held_permit);
    let resp = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("clear_file_logs must complete once permit is released")
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_log_level_api_auth_validation_persistence_and_log_dir_preservation() {
    let tmp = tempfile::TempDir::new().unwrap();
    let custom_log_dir = tmp.path().join("preserved_logs");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "log-level-api-token".to_string();
    cfg.logging.log_level = "info".to_string();
    cfg.logging.log_save_enabled = true;
    cfg.logging.log_dir = custom_log_dir.to_string_lossy().to_string();

    let reloaded: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let reloaded_sink = Arc::clone(&reloaded);
    let reloader: crate::logging::LogFilterReloader = Arc::new(move |filter| {
        reloaded_sink.lock().push(filter.to_string());
        Ok(())
    });

    let mut state = build_test_api_state(tmp.path(), &cfg);
    state.coord = state.coord.with_log_filter_reloader(reloader);

    let auth_header = format!("Bearer {}", cfg.auth.api_token);

    // Unauthenticated GET and PUT are rejected by auth_guard_middleware with 401.
    let unauth_get = Request::builder()
        .method("GET")
        .uri("/api/logs/level")
        .body(Body::empty())
        .unwrap();
    let (st, _, _) = call_router(state.clone(), unauth_get).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    let unauth_put = Request::builder()
        .method("PUT")
        .uri("/api/logs/level")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"level":"debug"}"#))
        .unwrap();
    let (st, _, _) = call_router(state.clone(), unauth_put).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Authenticated GET reports initial configured and effective levels.
    let auth_get = Request::builder()
        .method("GET")
        .uri("/api/logs/level")
        .header(header::AUTHORIZATION, &auth_header)
        .body(Body::empty())
        .unwrap();
    let (st, _, body) = call_router(state.clone(), auth_get).await;
    assert_eq!(st, StatusCode::OK);
    let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(parsed["configured_level"], "info");
    assert_eq!(parsed["effective_level"], "info");
    assert_eq!(parsed["overridden"], false);

    // Invalid directives return 400 without mutating SQLite or invoking the reloader.
    for invalid in [
        "",
        "   ",
        "notalevel",
        "strmflow=",
        "=debug",
        "info,,strmflow=debug",
    ] {
        let req = Request::builder()
            .method("PUT")
            .uri("/api/logs/level")
            .header(header::AUTHORIZATION, &auth_header)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "level": invalid }).to_string()))
            .unwrap();
        let (st, _, _) = call_router(state.clone(), req).await;
        assert_eq!(
            st,
            StatusCode::BAD_REQUEST,
            "invalid directive {:?} should return 400",
            invalid
        );
    }
    assert_eq!(
        state.coord.db.load_config().unwrap().logging.log_level,
        "info"
    );
    assert!(reloaded.lock().is_empty());

    // Valid named and target=level directives persist trimmed values to SQLite and preserve log_dir.
    for (input, expected) in [
        ("  debug  ", "debug"),
        ("warn,strmflow=debug", "warn,strmflow=debug"),
    ] {
        let req = Request::builder()
            .method("PUT")
            .uri("/api/logs/level")
            .header(header::AUTHORIZATION, &auth_header)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "level": input }).to_string()))
            .unwrap();
        let (st, _, body) = call_router(state.clone(), req).await;
        assert_eq!(st, StatusCode::OK);
        let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(parsed["configured_level"], expected);
        assert_eq!(parsed["effective_level"], expected);
        assert_eq!(parsed["overridden"], false);
        assert_eq!(
            state.coord.db.load_config().unwrap().logging.log_level,
            expected
        );
    }
    assert_eq!(reloaded.lock().len(), 2);
    assert_eq!(
        state.coord.logging_config().log_dir,
        custom_log_dir.to_string_lossy()
    );
    assert!(state.coord.logging_config().log_save_enabled);

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_log_level_api_confirmation_logs_and_override_suppression() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "log-level-confirm-token".to_string();
    cfg.logging.log_level = "info".to_string();

    let reloaded: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let reloaded_sink = Arc::clone(&reloaded);
    let reloader: crate::logging::LogFilterReloader = Arc::new(move |filter| {
        reloaded_sink.lock().push(filter.to_string());
        Ok(())
    });

    let mut state = build_test_api_state(tmp.path(), &cfg);
    state.coord = state.coord.with_log_filter_reloader(reloader);
    let auth_header = format!("Bearer {}", cfg.auth.api_token);

    // Non-overridden PUT emits DEBUG confirmation logs for debug/trace and INFO for other levels.
    for (level, expected_event_level) in [
        ("debug", "DEBUG"),
        ("trace", "DEBUG"),
        ("info", "INFO"),
        ("warn,strmflow=debug", "INFO"),
    ] {
        state.coord.clear_buffered_logs();
        let req = Request::builder()
            .method("PUT")
            .uri("/api/logs/level")
            .header(header::AUTHORIZATION, &auth_header)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({ "level": level }).to_string()))
            .unwrap();
        let (st, _, _) = call_router(state.clone(), req).await;
        assert_eq!(st, StatusCode::OK);

        let logs = state.coord.get_buffered_logs();
        assert_eq!(
            logs.len(),
            1,
            "expected exactly one confirmation log for level {}",
            level
        );
        assert_eq!(logs[0].level, expected_event_level);
        assert_eq!(logs[0].scope, "Logging");
    }

    // With a startup override active, GET/PUT report overridden=true, skip reload, and suppress confirmation logs.
    let mut overridden_state = state.clone();
    overridden_state.coord = overridden_state.coord.with_log_level_override("warn");
    overridden_state.coord.clear_buffered_logs();
    let reload_count_before = reloaded.lock().len();

    let get_req = Request::builder()
        .method("GET")
        .uri("/api/logs/level")
        .header(header::AUTHORIZATION, &auth_header)
        .body(Body::empty())
        .unwrap();
    let (st, _, body) = call_router(overridden_state.clone(), get_req).await;
    assert_eq!(st, StatusCode::OK);
    let get_json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(get_json["effective_level"], "warn");
    assert_eq!(get_json["overridden"], true);

    let put_req = Request::builder()
        .method("PUT")
        .uri("/api/logs/level")
        .header(header::AUTHORIZATION, &auth_header)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "level": "debug" }).to_string()))
        .unwrap();
    let (st, _, body) = call_router(overridden_state.clone(), put_req).await;
    assert_eq!(st, StatusCode::OK);
    let put_json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(put_json["configured_level"], "debug");
    assert_eq!(put_json["effective_level"], "warn");
    assert_eq!(put_json["overridden"], true);
    assert_eq!(
        overridden_state
            .coord
            .db
            .load_config()
            .unwrap()
            .logging
            .log_level,
        "debug"
    );
    assert_eq!(reloaded.lock().len(), reload_count_before);
    assert!(
        overridden_state.coord.get_buffered_logs().is_empty(),
        "confirmation logs must be suppressed when log_level_override is active"
    );

    state.coord.shutdown_log_writer().await;
}
