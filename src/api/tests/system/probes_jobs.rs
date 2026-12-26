use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use crate::gdrive::GoogleDriveHub;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn test_healthz_and_readyz_unauthenticated_draining_and_db_failure() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("health_probe.db");
    let db = crate::db::Database::open(&db_path).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "super-secret-api-token".to_string();
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let state = ApiState {
        coord,
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        webhook_grace: Arc::new(Mutex::new(WebhookGraceState::default())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        allowed_local_roots: Vec::new(),
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
        metrics_handle: crate::metrics::install_prometheus_recorder()
            .expect("install test prometheus recorder"),
        metrics_overrides: MetricsRuntimeOverrides::default(),
        import_root: tmp.path().to_path_buf(),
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
    let mut app = build_router(state);

    // Unauthenticated /healthz and /readyz return 200 even when auth is enabled.
    let health_resp = tower::Service::call(
        &mut app,
        Request::builder()
            .method("GET")
            .uri("/healthz")
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(health_resp.status(), StatusCode::OK);
    let health_body = read_json_body(health_resp).await;
    assert_eq!(health_body["status"], "ok");

    let ready_resp = tower::Service::call(
        &mut app,
        Request::builder()
            .method("GET")
            .uri("/readyz")
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(ready_resp.status(), StatusCode::OK);
    let ready_body = read_json_body(ready_resp).await;
    assert_eq!(ready_body["status"], "ready");

    // Protected API must still reject unauthenticated requests.
    let status_unauth = tower::Service::call(
        &mut app,
        Request::builder()
            .method("GET")
            .uri("/api/system/status")
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(status_unauth.status(), StatusCode::UNAUTHORIZED);

    // Flipping shutdown immediately causes /readyz -> 503 while /healthz remains 200.
    shutdown_tx.send(true).unwrap();
    let draining_resp = tower::Service::call(
        &mut app,
        Request::builder()
            .method("GET")
            .uri("/readyz")
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(draining_resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    let draining_body = read_json_body(draining_resp).await;
    assert_eq!(draining_body["status"], "draining");

    let health_during_drain = tower::Service::call(
        &mut app,
        Request::builder()
            .method("GET")
            .uri("/healthz")
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(health_during_drain.status(), StatusCode::OK);

    // When SQLite check fails, /readyz returns 503 without leaking paths or secrets.
    shutdown_tx.send(false).unwrap();
    let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
    raw_conn.execute("DROP TABLE app_kv", []).unwrap();
    drop(raw_conn);

    let unready_resp = tower::Service::call(
        &mut app,
        Request::builder()
            .method("GET")
            .uri("/readyz")
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(unready_resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    let unready_bytes = axum::body::to_bytes(unready_resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let unready_text = String::from_utf8_lossy(&unready_bytes);
    assert!(
        !unready_text.contains("health_probe.db") && !unready_text.contains("super-secret"),
        "unready response must not leak DB paths or secrets: {}",
        unready_text
    );
    let unready_json: serde_json::Value = serde_json::from_slice(&unready_bytes).unwrap();
    assert_eq!(unready_json["status"], "unready");
}

#[tokio::test]
async fn test_healthz_returns_stable_boot_id_and_version() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = crate::db::Database::open(&tmp.path().join("health_boot.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let state = ApiState {
        coord,
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        webhook_grace: Arc::new(Mutex::new(WebhookGraceState::default())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        allowed_local_roots: Vec::new(),
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
        metrics_handle: crate::metrics::install_prometheus_recorder()
            .expect("install test prometheus recorder"),
        metrics_overrides: MetricsRuntimeOverrides::default(),
        import_root: tmp.path().to_path_buf(),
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
    let mut app = build_router(state);

    let resp1 = tower::Service::call(
        &mut app,
        Request::builder()
            .method("GET")
            .uri("/healthz")
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(resp1.status(), StatusCode::OK);
    let body1 = read_json_body(resp1).await;
    assert_eq!(body1["status"], "ok");
    assert_eq!(body1["version"], crate::updater::current_version());
    let boot1 = body1["boot_id"].as_str().expect("boot_id must be a string");
    assert!(!boot1.is_empty());
    assert_eq!(boot1, crate::updater::process_boot_id());

    let resp2 = tower::Service::call(
        &mut app,
        Request::builder()
            .method("GET")
            .uri("/healthz")
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    let body2 = read_json_body(resp2).await;
    assert_eq!(body2["boot_id"], boot1);
}

#[tokio::test]
async fn test_system_status_reports_degraded_on_db_error() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("status_degraded.db");
    let db = crate::db::Database::open(&db_path).unwrap();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "status-test-token".to_string();
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let state = ApiState {
        coord,
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        webhook_grace: Arc::new(Mutex::new(WebhookGraceState::default())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        allowed_local_roots: Vec::new(),
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
        metrics_handle: crate::metrics::install_prometheus_recorder()
            .expect("install test prometheus recorder"),
        metrics_overrides: MetricsRuntimeOverrides::default(),
        import_root: tmp.path().to_path_buf(),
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
    let mut app = build_router(state);

    // Healthy SQLite -> 200 online.
    let ok_resp = tower::Service::call(
        &mut app,
        Request::builder()
            .method("GET")
            .uri("/api/system/status")
            .header(header::AUTHORIZATION, "Bearer status-test-token")
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(ok_resp.status(), StatusCode::OK);
    let ok_body = read_json_body(ok_resp).await;
    assert_eq!(ok_body["status"], "online");
    assert_eq!(ok_body["db_ok"], true);

    // Drop sync_history so count_completed_runs() returns Err.
    let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
    raw_conn.execute("DROP TABLE sync_history", []).unwrap();
    drop(raw_conn);

    let degraded_resp = tower::Service::call(
        &mut app,
        Request::builder()
            .method("GET")
            .uri("/api/system/status")
            .header(header::AUTHORIZATION, "Bearer status-test-token")
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(degraded_resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    let degraded_body = read_json_body(degraded_resp).await;
    assert_eq!(degraded_body["status"], "degraded");
    assert_eq!(degraded_body["db_ok"], false);
    assert!(degraded_body["error"].is_string());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_readyz_stays_responsive_during_heavy_sqlite_hot_paths() {
    use tempfile::TempDir;
    use tower::ServiceExt;

    let tmp = TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "readyz-load-token".to_string();
    let state = build_test_api_state(tmp.path(), &cfg);

    // Seed two drives with 1,500 nodes each for delete_drive and list_all_drive_nodes.
    for (did, name) in [
        ("drv_heavy_del", "HeavyDel"),
        ("drv_heavy_scan", "HeavyScan"),
    ] {
        let drv = DriveRecord {
            drive_id: did.to_string(),
            account_id: "acc-1".to_string(),
            drive_name: name.to_string(),
            is_team_drive: true,
            start_page_token: "10".to_string(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            remark: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "manual".to_string(),
            pull_concurrency: 0,
            pull_calibrated_at: None,
            watch_account_id: String::new(),
            pull_stream_cap: 0,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        };
        let mut nodes = Vec::with_capacity(1500);
        for i in 0..1500usize {
            nodes.push(CloudNode {
                id: format!("{}_node_{}", did, i),
                drive_id: did.to_string(),
                parent_id: did.to_string(),
                name: format!("movie_{:04}.mkv", i),
                mime_type: "video/x-matroska".to_string(),
                is_dir: false,
                size: 1024,
                md5_checksum: format!("md5_{}", i),
                modified_time: 1_700_000_000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            });
        }
        state
            .coord
            .db
            .replace_drive_tree(&drv, &nodes)
            .await
            .unwrap();
    }

    let valid_pem = crate::gdrive::test_sa_private_key_pem();
    let bulk_sas: Vec<serde_json::Value> = (0..8)
        .map(|i| {
            serde_json::json!({
                "client_email": format!("bulk-sa-{}@demo.iam.gserviceaccount.com", i),
                "private_key": valid_pem,
                "project_id": "proj-load",
                "client_id": format!("cid-{}", i),
                "token_uri": "https://oauth2.googleapis.com/token"
            })
        })
        .collect();
    let import_body = serde_json::json!({
        "sa_json_text": serde_json::Value::Array(bulk_sas).to_string(),
        "new_pool_name": "BulkLoadPool"
    })
    .to_string();

    let app = build_router(state.clone());

    // Launch delete_drive, repeated list_all_drive_nodes, and bulk import_service_accounts concurrently.
    let app_del = app.clone();
    let del_task = tokio::spawn(async move {
        let req = Request::builder()
            .method("DELETE")
            .uri("/api/drives/drv_heavy_del")
            .header(header::AUTHORIZATION, "Bearer readyz-load-token")
            .body(Body::empty())
            .unwrap();
        let resp = app_del.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    });

    let db_scan = state.coord.db.clone();
    let scan_task = tokio::spawn(async move {
        for _ in 0..4 {
            let nodes = db_scan
                .list_all_drive_nodes("drv_heavy_scan")
                .await
                .unwrap();
            assert_eq!(nodes.len(), 1501);
        }
    });

    let app_imp = app.clone();
    let imp_task = tokio::spawn(async move {
        let req = Request::builder()
            .method("POST")
            .uri("/api/accounts/import-sa")
            .header(header::AUTHORIZATION, "Bearer readyz-load-token")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(import_body))
            .unwrap();
        let resp = app_imp.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    });

    // Probe /readyz concurrently on the 2-worker Tokio runtime and verify no worker starvation.
    let mut latencies_ms = Vec::with_capacity(16);
    for _ in 0..16 {
        let t0 = std::time::Instant::now();
        let req = Request::builder()
            .method("GET")
            .uri("/readyz")
            .body(Body::empty())
            .unwrap();
        let resp = tokio::time::timeout(Duration::from_secs(3), app.clone().oneshot(req))
            .await
            .expect("/readyz must not stall during heavy SQLite hot paths")
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        latencies_ms.push(t0.elapsed().as_millis());
    }

    del_task.await.unwrap();
    scan_task.await.unwrap();
    imp_task.await.unwrap();

    latencies_ms.sort_unstable();
    let p95 = latencies_ms[(latencies_ms.len() * 95 / 100).min(latencies_ms.len() - 1)];
    assert!(
        p95 < 1000,
        "/readyz P95 latency should stay responsive under heavy SQLite load (got {}ms, all={:?})",
        p95,
        latencies_ms
    );
}

#[tokio::test]
async fn test_http_jobs_routes_auth_csrf_and_handler() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = true;
    cfg.auth.password = hash_password("JobsPass-001!");
    cfg.auth.api_token = "jobs-token-001".to_string();
    db.save_config(&cfg).await.unwrap();

    let login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"admin","password":"JobsPass-001!"}"#,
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
        ("GET", "/api/jobs/active"),
        ("POST", "/api/jobs/job-1/pause"),
        ("POST", "/api/jobs/job-1/resume"),
        ("POST", "/api/jobs/job-1/cancel"),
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
    for uri in [
        "/api/jobs/job-1/pause",
        "/api/jobs/job-1/resume",
        "/api/jobs/job-1/cancel",
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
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
            "POST {} must reject cross-origin cookie mutations",
            uri
        );
    }

    // Authenticated GET /api/jobs/active -> 200 empty array
    let list_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/jobs/active")
                .header(header::AUTHORIZATION, "Bearer jobs-token-001")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_resp.status(), StatusCode::OK);
    let list_body = read_json_body(list_resp).await;
    assert_eq!(list_body.as_array().unwrap().len(), 0);

    // Authenticated POST pause/resume/cancel on nonexistent job -> 400 from handler
    for uri in [
        "/api/jobs/nonexistent-job/pause",
        "/api/jobs/nonexistent-job/resume",
        "/api/jobs/nonexistent-job/cancel",
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(uri)
                    .header(header::HOST, "127.0.0.1:8686")
                    .header(header::ORIGIN, "http://127.0.0.1:8686")
                    .header("sec-fetch-site", "same-origin")
                    .header(header::COOKIE, &cookie_pair)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "POST {} for nonexistent job should reach handler and return 400",
            uri
        );
    }
}

#[tokio::test]
async fn test_custom_gd_webhook_path_records_bounded_metrics_and_skips_static_ui() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "webhook-metrics-token".to_string();
    cfg.server.gd_webhook_path = "/hooks/custom-gd-events-987".to_string();
    cfg.server.gd_webhook_secret = "expected-secret".to_string();
    cfg.server.metrics_loopback_only = false;

    let state = build_test_api_state(tmp.path(), &cfg);

    let _metrics_guard = PROMETHEUS_METRICS_TEST_LOCK.lock().await;
    let before_body = state.metrics_handle.render();
    let req_prefix =
        "strmflow_http_requests_total{method=\"POST\",route=\"/gd-webhook\",status_class=\"4xx\"}";
    let dur_prefix =
        "strmflow_http_request_duration_seconds_count{method=\"POST\",route=\"/gd-webhook\",status_class=\"4xx\"}";
    let before_req_count = parse_prom_metric_value(&before_body, req_prefix).unwrap_or(0.0);
    let before_dur_count = parse_prom_metric_value(&before_body, dur_prefix).unwrap_or(0.0);

    // POST to the custom gd_webhook_path traverses fallback_router and must record under /gd-webhook.
    let webhook_req = Request::builder()
        .method("POST")
        .uri("/hooks/custom-gd-events-987")
        .body(Body::empty())
        .unwrap();
    let (st, _, _) = call_router(state.clone(), webhook_req).await;
    assert!(
        st.is_client_error(),
        "missing webhook headers should return 4xx, got {}",
        st
    );

    // Static UI fallback request must not emit raw URI route labels.
    let static_req = Request::builder()
        .method("GET")
        .uri("/assets/unmatched-static-probe-42.js")
        .body(Body::empty())
        .unwrap();
    let _ = call_router(state.clone(), static_req).await;

    let scrape_req = Request::builder()
        .method("GET")
        .uri("/metrics")
        .header(header::AUTHORIZATION, "Bearer webhook-metrics-token")
        .body(Body::empty())
        .unwrap();
    let (scrape_st, _, body) = call_router(state, scrape_req).await;
    assert_eq!(scrape_st, StatusCode::OK);

    let after_req_count = parse_prom_metric_value(&body, req_prefix).unwrap_or(0.0);
    let after_dur_count = parse_prom_metric_value(&body, dur_prefix).unwrap_or(0.0);
    assert!(
        after_req_count >= before_req_count + 1.0,
        "custom gd_webhook_path must increment strmflow_http_requests_total under route=\"/gd-webhook\" (before={}, after={})",
        before_req_count,
        after_req_count
    );
    assert!(
        after_dur_count >= before_dur_count + 1.0,
        "custom gd_webhook_path must record strmflow_http_request_duration_seconds under route=\"/gd-webhook\" (before={}, after={})",
        before_dur_count,
        after_dur_count
    );
    assert!(
        !body.contains("/hooks/custom-gd-events-987"),
        "raw custom webhook path must not appear as a Prometheus route label"
    );
    assert!(
        !body.contains("/assets/unmatched-static-probe-42.js"),
        "static UI fallback URI must not appear as a Prometheus route label"
    );
}

#[tokio::test]
async fn test_system_status_and_metrics_expose_log_writer_drops_and_errors() {
    let tmp = tempfile::TempDir::new().unwrap();
    let data_dir = tmp.path().join("data");
    let log_dir = tmp.path().join("logs");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&log_dir).unwrap();
    // Create a directory where today's log file would be opened so OpenOptions::open fails deterministically.
    let today_log_blocker = log_dir.join(format!(
        "strmflow-{}.log",
        chrono::Utc::now().format("%Y-%m-%d")
    ));
    std::fs::create_dir_all(&today_log_blocker).unwrap();

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "log-status-token".to_string();
    cfg.logging.log_save_enabled = true;
    cfg.logging.log_dir = log_dir.to_string_lossy().to_string();
    cfg.server.metrics_loopback_only = false;

    let state = build_test_api_state(&data_dir, &cfg);
    let _metrics_guard = PROMETHEUS_METRICS_TEST_LOCK.lock().await;
    let before_metrics = state.metrics_handle.render();
    let before_dropped =
        parse_prom_metric_value(&before_metrics, "strmflow_log_dropped_events_total")
            .unwrap_or(0.0);
    let before_write_errors =
        parse_prom_metric_value(&before_metrics, "strmflow_log_write_errors_total").unwrap_or(0.0);

    state
        .coord
        .emit_log("INFO", "DiskErrTest", "trigger-open-failure");
    state.coord.flush_and_close_log_writer().await;

    assert!(
        state.coord.disk_log_write_errors() >= 1,
        "expected disk_log_write_errors >= 1 after open failure"
    );

    let status_req = Request::builder()
        .method("GET")
        .uri("/api/system/status")
        .header(header::AUTHORIZATION, "Bearer log-status-token")
        .body(Body::empty())
        .unwrap();
    let (st, _, status_body) = call_router(state.clone(), status_req).await;
    assert_eq!(st, StatusCode::OK);
    let status_json: serde_json::Value = serde_json::from_str(&status_body).unwrap();
    assert_eq!(status_json["dropped_log_events"].as_u64(), Some(0));
    assert!(
        status_json["disk_log_write_errors"].as_u64().unwrap_or(0) >= 1,
        "expected /api/system/status to report disk_log_write_errors >= 1, got: {}",
        status_body
    );

    let metrics_req = Request::builder()
        .method("GET")
        .uri("/metrics")
        .header(header::AUTHORIZATION, "Bearer log-status-token")
        .body(Body::empty())
        .unwrap();
    let (m_st, _, metrics_body) = call_router(state.clone(), metrics_req).await;
    assert_eq!(m_st, StatusCode::OK);
    let after_dropped = parse_prom_metric_value(&metrics_body, "strmflow_log_dropped_events_total")
        .expect("expected /metrics to expose strmflow_log_dropped_events_total");
    let after_write_errors =
        parse_prom_metric_value(&metrics_body, "strmflow_log_write_errors_total")
            .expect("expected /metrics to expose strmflow_log_write_errors_total");
    assert!(
        after_dropped >= before_dropped,
        "expected monotonic strmflow_log_dropped_events_total (before={}, after={})",
        before_dropped,
        after_dropped
    );
    assert!(
        after_write_errors >= before_write_errors + 1.0,
        "expected /metrics to increment strmflow_log_write_errors_total (before={}, after={}):\n{}",
        before_write_errors,
        after_write_errors,
        metrics_body
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_jobs_control_and_history_http_error_and_auth_boundaries() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "jobs-boundary-token".into();
    let state = build_test_api_state(tmp.path(), &cfg);

    // Protected job and history routes must reject unauthenticated requests with 401.
    for (method, uri) in [
        ("GET", "/api/jobs/active"),
        ("GET", "/api/history"),
        ("POST", "/api/jobs/non-existent/pause"),
        ("POST", "/api/jobs/non-existent/resume"),
        ("POST", "/api/jobs/non-existent/cancel"),
    ] {
        let (status, _, _) = call_router(
            state.clone(),
            Request::builder()
                .method(method)
                .uri(uri)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {uri}");
    }

    // Pausing, resuming, or cancelling a missing job returns 400 with a JSON error field.
    for action in ["pause", "resume", "cancel"] {
        let uri = format!("/api/jobs/missing-job-404/{action}");
        let (status, _, body) = call_router(
            state.clone(),
            Request::builder()
                .method("POST")
                .uri(&uri)
                .header(header::AUTHORIZATION, "Bearer jobs-boundary-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "action={action} body={body}"
        );
        let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(
            parsed
                .get("error")
                .and_then(|v| v.as_str())
                .is_some_and(|s| !s.is_empty()),
            "expected non-empty JSON error for {uri}, got {body}"
        );
    }

    state.coord.shutdown_log_writer().await;
}
