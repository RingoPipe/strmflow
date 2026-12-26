use super::super::*;
use crate::api::config::{merge_preserved_config_secrets, redact_config};
use crate::api::test_support::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use chrono::Utc;
use serde_json::json;
use std::net::SocketAddr;
use std::time::Duration;

#[tokio::test]
async fn test_metrics_endpoint_auth_loopback_and_overrides() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    // Enable UI auth with a DIFFERENT token to verify /metrics is decoupled from auth_guard_middleware.
    cfg.auth.enabled = true;
    cfg.auth.api_token = "ui-only-token".to_string();
    cfg.server.metrics_enabled = true;
    cfg.server.metrics_token = "prom-scrape-secret".to_string();
    cfg.server.metrics_loopback_only = false;

    let state = build_test_api_state(tmp.path(), &cfg);

    // Missing bearer token -> 401
    let req_no_auth = Request::builder()
        .method("GET")
        .uri("/metrics")
        .body(Body::empty())
        .unwrap();
    let (st, hdrs, _) = call_router(state.clone(), req_no_auth).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert_eq!(
        hdrs.get(header::WWW_AUTHENTICATE)
            .and_then(|v| v.to_str().ok()),
        Some("Bearer")
    );

    // UI token (wrong for /metrics) -> 401
    let req_ui_tok = Request::builder()
        .method("GET")
        .uri("/metrics")
        .header(header::AUTHORIZATION, "Bearer ui-only-token")
        .body(Body::empty())
        .unwrap();
    let (st, _, _) = call_router(state.clone(), req_ui_tok).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Matching metrics bearer token -> 200 with Prometheus content-type
    let req_ok = Request::builder()
        .method("GET")
        .uri("/metrics")
        .header(header::AUTHORIZATION, "Bearer prom-scrape-secret")
        .body(Body::empty())
        .unwrap();
    let (st, hdrs, body) = call_router(state.clone(), req_ok).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        hdrs.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()),
        Some("text/plain; version=0.0.4; charset=utf-8")
    );
    assert!(body.contains("strmflow_process_uptime_seconds"));

    // Loopback-only restriction: non-loopback rejected with 401, loopback accepted with 200
    let mut loopback_state = state.clone();
    loopback_state.metrics_overrides.loopback_only = Some(true);

    let mut req_remote = Request::builder()
        .method("GET")
        .uri("/metrics")
        .header(header::AUTHORIZATION, "Bearer prom-scrape-secret")
        .body(Body::empty())
        .unwrap();
    req_remote
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([203, 0, 113, 10], 45678))));
    let (st, _, _) = call_router(loopback_state.clone(), req_remote).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    let mut req_local = Request::builder()
        .method("GET")
        .uri("/metrics")
        .header(header::AUTHORIZATION, "Bearer prom-scrape-secret")
        .body(Body::empty())
        .unwrap();
    req_local
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 45678))));
    let (st, _, _) = call_router(loopback_state, req_local).await;
    assert_eq!(st, StatusCode::OK);

    // Disabled via CLI override -> 404
    let mut disabled_state = state.clone();
    disabled_state.metrics_overrides.enabled = Some(false);
    let req_disabled = Request::builder()
        .method("GET")
        .uri("/metrics")
        .header(header::AUTHORIZATION, "Bearer prom-scrape-secret")
        .body(Body::empty())
        .unwrap();
    let (st, _, _) = call_router(disabled_state, req_disabled).await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Secret redaction & preservation on blank update
    let redacted = redact_config(cfg.clone());
    assert!(redacted.server.metrics_token.is_empty());
    let preserved = merge_preserved_config_secrets(redacted, &cfg);
    assert_eq!(preserved.server.metrics_token, "prom-scrape-secret");
}

#[tokio::test]
async fn test_metrics_endpoint_fail_closed_defaults() {
    // Legacy serialized ServerConfig without metrics_* fields must deserialize fail-closed.
    let legacy_server: ServerConfig = serde_json::from_value(json!({
        "public_url": "",
        "gd_webhook_path": "/gd-webhook",
        "gd_webhook_secret": "sec"
    }))
    .unwrap();
    assert!(legacy_server.metrics_enabled);
    assert!(legacy_server.metrics_loopback_only);
    assert!(legacy_server.metrics_token.is_empty());

    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    assert!(cfg.auth.enabled);
    assert!(cfg.server.metrics_loopback_only);
    let state = build_test_api_state(tmp.path(), &cfg);

    // Unauthenticated scrape with no ConnectInfo -> 401
    let req_no_ci = Request::builder()
        .method("GET")
        .uri("/metrics")
        .body(Body::empty())
        .unwrap();
    let (st, _, _) = call_router(state.clone(), req_no_ci).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Unauthenticated scrape from remote IP -> 401
    let mut req_remote_unauth = Request::builder()
        .method("GET")
        .uri("/metrics")
        .body(Body::empty())
        .unwrap();
    req_remote_unauth
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([203, 0, 113, 10], 55555))));
    let (st, _, _) = call_router(state.clone(), req_remote_unauth).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Default config (metrics_loopback_only = true, metrics_token = "", auth.enabled = true):
    //    unauthenticated loopback clients (IPv4, IPv6, and IPv4-mapped IPv6) are rejected with
    //    401 + WWW-Authenticate (preventing local reverse proxy bypass), while loopback clients
    //    with Bearer auth.api_token succeed with 200.
    let v4_mapped_loopback = std::net::Ipv4Addr::LOCALHOST.to_ipv6_mapped();
    for peer in [
        SocketAddr::from(([127, 0, 0, 1], 55556)),
        SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], 55559)),
        SocketAddr::new(std::net::IpAddr::V6(v4_mapped_loopback), 55560),
    ] {
        let mut req_unauth = Request::builder()
            .method("GET")
            .uri("/metrics")
            .body(Body::empty())
            .unwrap();
        req_unauth.extensions_mut().insert(ConnectInfo(peer));
        let (st, hdrs, _) = call_router(state.clone(), req_unauth).await;
        assert_eq!(
            st,
            StatusCode::UNAUTHORIZED,
            "expected 401 for unauthenticated loopback peer {}",
            peer
        );
        assert_eq!(
            hdrs.get(header::WWW_AUTHENTICATE)
                .and_then(|v| v.to_str().ok()),
            Some("Bearer")
        );

        let mut req_auth = Request::builder()
            .method("GET")
            .uri("/metrics")
            .header(
                header::AUTHORIZATION,
                format!("Bearer {}", cfg.auth.api_token),
            )
            .body(Body::empty())
            .unwrap();
        req_auth.extensions_mut().insert(ConnectInfo(peer));
        let (st, _, body) = call_router(state.clone(), req_auth).await;
        assert_eq!(
            st,
            StatusCode::OK,
            "expected 200 for authenticated loopback peer {}",
            peer
        );
        assert!(body.contains("strmflow_process_uptime_seconds"));
    }

    // Authenticated with auth.api_token from remote IP -> still 401 due to default loopback_only
    let mut req_remote_auth = Request::builder()
        .method("GET")
        .uri("/metrics")
        .header(
            header::AUTHORIZATION,
            format!("Bearer {}", cfg.auth.api_token),
        )
        .body(Body::empty())
        .unwrap();
    req_remote_auth
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([203, 0, 113, 10], 55557))));
    let (st, _, _) = call_router(state.clone(), req_remote_auth).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Explicit metrics_loopback_only = false + empty metrics_token + auth.enabled = true:
    //    unauthenticated requests (remote, missing ConnectInfo, and loopback) are rejected with
    //    401 + WWW-Authenticate, while valid auth.api_token succeeds.
    let mut non_loopback_state = state.clone();
    non_loopback_state.metrics_overrides.loopback_only = Some(false);
    let mut req_remote_no_tok = Request::builder()
        .method("GET")
        .uri("/metrics")
        .body(Body::empty())
        .unwrap();
    req_remote_no_tok
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([203, 0, 113, 10], 55562))));
    let (st, hdrs, _) = call_router(non_loopback_state.clone(), req_remote_no_tok).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert_eq!(
        hdrs.get(header::WWW_AUTHENTICATE)
            .and_then(|v| v.to_str().ok()),
        Some("Bearer")
    );

    let req_no_ci_unauth = Request::builder()
        .method("GET")
        .uri("/metrics")
        .body(Body::empty())
        .unwrap();
    let (st, _, _) = call_router(non_loopback_state.clone(), req_no_ci_unauth).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    let mut req_remote_api_tok = Request::builder()
        .method("GET")
        .uri("/metrics")
        .header(
            header::AUTHORIZATION,
            format!("Bearer {}", cfg.auth.api_token),
        )
        .body(Body::empty())
        .unwrap();
    req_remote_api_tok
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([203, 0, 113, 10], 55563))));
    let (st, _, _) = call_router(non_loopback_state.clone(), req_remote_api_tok).await;
    assert_eq!(st, StatusCode::OK);

    let mut req_loopback_no_tok = Request::builder()
        .method("GET")
        .uri("/metrics")
        .body(Body::empty())
        .unwrap();
    req_loopback_no_tok
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 55564))));
    let (st, hdrs, _) = call_router(non_loopback_state, req_loopback_no_tok).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert_eq!(
        hdrs.get(header::WWW_AUTHENTICATE)
            .and_then(|v| v.to_str().ok()),
        Some("Bearer")
    );

    // Auth enabled with empty api_token and empty metrics_token ->
    //    fail closed (401) for both remote and loopback clients.
    let tmp_empty = tempfile::TempDir::new().unwrap();
    let mut empty_tok_cfg = AppConfig::default();
    empty_tok_cfg.auth.enabled = true;
    empty_tok_cfg.auth.api_token.clear();
    empty_tok_cfg.server.metrics_loopback_only = false;
    let empty_tok_state = build_test_api_state(tmp_empty.path(), &empty_tok_cfg);
    for peer in [
        SocketAddr::from(([203, 0, 113, 10], 55561)),
        SocketAddr::from(([127, 0, 0, 1], 55565)),
    ] {
        let mut req_empty = Request::builder()
            .method("GET")
            .uri("/metrics")
            .body(Body::empty())
            .unwrap();
        req_empty.extensions_mut().insert(ConnectInfo(peer));
        let (st, hdrs, _) = call_router(empty_tok_state.clone(), req_empty).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);
        assert_eq!(
            hdrs.get(header::WWW_AUTHENTICATE)
                .and_then(|v| v.to_str().ok()),
            Some("Bearer")
        );
    }

    // Explicit opt-out: auth disabled + loopback_only disabled + no metrics_token -> 200
    let tmp_open = tempfile::TempDir::new().unwrap();
    let mut open_cfg = AppConfig::default();
    open_cfg.auth.enabled = false;
    open_cfg.server.metrics_loopback_only = false;
    let open_state = build_test_api_state(tmp_open.path(), &open_cfg);
    let req_open = Request::builder()
        .method("GET")
        .uri("/metrics")
        .body(Body::empty())
        .unwrap();
    let (st, _, _) = call_router(open_state, req_open).await;
    assert_eq!(st, StatusCode::OK);
}

#[tokio::test]
async fn test_metrics_exposition_covers_all_subsystems_and_naming() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    let state = build_test_api_state(tmp.path(), &cfg);

    // Trigger HTTP middleware on both outer and nested routes
    let req_auth_status = Request::builder()
        .method("GET")
        .uri("/api/auth/status")
        .body(Body::empty())
        .unwrap();
    let (st, _, _) = call_router(state.clone(), req_auth_status).await;
    assert_eq!(st, StatusCode::OK);

    let req_sys_status = Request::builder()
        .method("GET")
        .uri("/api/system/status")
        .header(
            header::AUTHORIZATION,
            format!("Bearer {}", cfg.auth.api_token),
        )
        .body(Body::empty())
        .unwrap();
    let (st, _, _) = call_router(state.clone(), req_sys_status).await;
    assert_eq!(st, StatusCode::OK);

    // Trigger Google Drive metrics (AccountCallGuard, rate slot wait, retries, pool error)
    let call_ok = state
        .coord
        .gdrive
        .pool()
        .begin_account_call("acc_metrics_1");
    call_ok.mark_success();
    let call_err = state
        .coord
        .gdrive
        .pool()
        .begin_account_call("acc_metrics_1");
    call_err.mark_error();
    state.coord.gdrive.pool().record_pool_error(
        "acc_metrics_1",
        "drv_metrics_1",
        crate::gdrive::PoolErrorKind::RateLimited,
        10,
        "429 rateLimitExceeded",
    );
    crate::metrics::record_gdrive_rate_slot_wait(Duration::from_millis(25));
    crate::metrics::record_gdrive_retry("GET", "429");
    crate::metrics::record_gdrive_retry("POST", "403_rate_limit");
    crate::metrics::record_gdrive_retry("PATCH", "5xx");
    crate::metrics::record_gdrive_download_size_limit_rejection("content_length");

    // Trigger Sync & Workflow metrics
    crate::metrics::record_sync_run("full_tree", "success", 1.25);
    crate::metrics::record_workflow_run("success", 0.42);
    crate::metrics::record_oversized_meta_skipped("full", "cloud");
    crate::metrics::record_oversized_meta_action("enqueued");

    // Trigger SQLite reader, writer, and pending approval batch gauge
    let _ = state.coord.db.list_drives().await.unwrap();
    let batch = PendingApprovalBatch {
        id: "batch-metrics-test".into(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: "task-1".into(),
        task_name: "Task 1".into(),
        created_at: Utc::now(),
        reason: "test".into(),
        breaker_meta: None,
        delete_strm_paths: vec!["/tmp/a.strm".into()],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    state.coord.db.save_pending_approval(&batch).await.unwrap();
    let oversized_batch = PendingApprovalBatch {
        id: "batch-oversized-metrics-test".into(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: "task-1".into(),
        task_name: "Task 1".into(),
        created_at: Utc::now(),
        reason: "oversized test".into(),
        breaker_meta: None,
        delete_strm_paths: vec![],
        delete_folder_paths: vec![],
        delete_meta_paths: vec![],
        oversized_meta_items: vec![PendingOversizedMetaItem {
            item_key: "big.nfo".into(),
            drive_id: "drv-1".into(),
            file_id: "file-1".into(),
            rel_path: "big.nfo".into(),
            full_cloud_path: "/big.nfo".into(),
            dst_path: "/tmp/big.nfo".into(),
            local_mount_root: String::new(),
            use_local_mount: false,
            file_size: 20 * 1024 * 1024,
            limit_mb: 10,
        }],
        media_migration_items: Vec::new(),
    };
    state
        .coord
        .db
        .save_pending_approval(&oversized_batch)
        .await
        .unwrap();

    // Scrape /metrics (default config requires loopback peer + auth.api_token when metrics_token is unset)
    let mut req_metrics = Request::builder()
        .method("GET")
        .uri("/metrics")
        .header(
            header::AUTHORIZATION,
            format!("Bearer {}", cfg.auth.api_token),
        )
        .body(Body::empty())
        .unwrap();
    req_metrics
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 45679))));
    let (st, _, body) = call_router(state.clone(), req_metrics).await;
    assert_eq!(st, StatusCode::OK);

    // Clean up pending approval batches
    let _ = state
        .coord
        .db
        .take_pending_approval("batch-metrics-test")
        .await;
    let _ = state
        .coord
        .db
        .take_pending_approval("batch-oversized-metrics-test")
        .await;

    // Verify all expected metric families appear in Prometheus output
    for expected in [
        "strmflow_http_requests_total",
        "strmflow_http_request_duration_seconds_bucket",
        "strmflow_gdrive_api_calls_total",
        "strmflow_gdrive_api_call_duration_seconds_bucket",
        "strmflow_gdrive_rate_slot_wait_seconds_bucket",
        "strmflow_gdrive_retries_total",
        "strmflow_gdrive_pool_errors_total",
        "strmflow_gdrive_download_size_limit_rejections_total",
        "strmflow_sync_runs_total",
        "strmflow_sync_duration_seconds_bucket",
        "strmflow_workflow_runs_total",
        "strmflow_workflow_duration_seconds_bucket",
        "strmflow_pending_approval_batches",
        "strmflow_pending_oversized_meta_batches",
        "strmflow_oversized_meta_skipped_total",
        "strmflow_oversized_meta_actions_total",
        "strmflow_sqlite_reader_wait_seconds_bucket",
        "strmflow_sqlite_active_readers",
        "strmflow_sqlite_writer_wait_seconds_bucket",
        "strmflow_sqlite_wal_size_bytes",
        "strmflow_process_uptime_seconds",
    ] {
        assert!(
            body.contains(expected),
            "expected metric `{}` in /metrics output:\n{}",
            expected,
            body
        );
    }

    // Verify matched route patterns are recorded and /metrics self-scrapes are excluded
    assert!(body.contains("route=\"/api/auth/status\""));
    assert!(body.contains("route=\"/api/system/status\""));
    assert!(!body.contains("route=\"/metrics\""));

    // Verify every exported sample line uses `strmflow_` prefix and snake_case naming
    for line in body.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let metric_name = line.split(['{', ' ']).next().unwrap_or("");
        assert!(
            metric_name.starts_with("strmflow_"),
            "metric `{}` must start with strmflow_",
            metric_name
        );
        assert!(
            metric_name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
            "metric `{}` must be snake_case",
            metric_name
        );
    }
}

#[tokio::test]
async fn test_active_job_guard_gauge_tracks_lifecycle_to_zero() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    let state = build_test_api_state(tmp.path(), &cfg);
    let kind = "metrics_test_job";
    let prefix = format!("strmflow_active_jobs{{kind=\"{}\"}}", kind);

    let guard = state
        .coord
        .begin_job(kind, "t1", "Target 1", "Testing", "running");
    let body_active = state.metrics_handle.render();
    assert_eq!(
        parse_prom_metric_value(&body_active, &prefix),
        Some(1.0),
        "active job gauge should be 1 while ActiveJobGuard is alive"
    );

    drop(guard);
    let body_after = state.metrics_handle.render();
    assert_eq!(
        parse_prom_metric_value(&body_after, &prefix),
        Some(0.0),
        "active job gauge should return to 0 when ActiveJobGuard is dropped"
    );
}

#[tokio::test]
async fn test_incremental_overflow_counter_monotonic_beyond_500_history_cap() {
    let _metrics_guard = PROMETHEUS_METRICS_TEST_LOCK.lock().await;
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    let state = build_test_api_state(tmp.path(), &cfg);

    // Fill sync_history beyond the 500-row cap
    for i in 0..505usize {
        let stats = SyncExecutionStats {
            task_id: format!("task-{}", i),
            task_name: "CapTest".into(),
            mode: "incremental".into(),
            ..Default::default()
        };
        state.coord.db.append_history(&stats).await.unwrap();
    }
    let (_, hist_total) = state.coord.db.count_completed_runs().await.unwrap();
    assert_eq!(hist_total, 500, "sync_history should remain capped at 500");

    let before = parse_prom_metric_value(
        &state.metrics_handle.render(),
        "strmflow_sync_incremental_overflow_total",
    )
    .unwrap_or(0.0);

    // Simulate INCREMENTAL_BACKLOG_OVERFLOW fallback after history cap is reached
    crate::metrics::record_sync_incremental_overflow();

    let after = parse_prom_metric_value(
        &state.metrics_handle.render(),
        "strmflow_sync_incremental_overflow_total",
    )
    .unwrap_or(0.0);
    assert!(
        after >= before + 1.0,
        "strmflow_sync_incremental_overflow_total must increment monotonically beyond 500-row history cap (before={}, after={})",
        before,
        after
    );
}

#[tokio::test]
async fn test_metrics_scrape_does_not_block_on_sqlite_writer_mutex() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    let state = build_test_api_state(tmp.path(), &cfg);

    // Hold an active SQLite write transaction on Database.writer from a dedicated OS thread
    // so no MutexGuard is held across an async suspension point.
    let (locked_tx, locked_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let db_holder = state.coord.db.clone();
    let holder = std::thread::spawn(move || {
        let writer_guard = db_holder.lock_writer_raw();
        writer_guard.execute_batch("BEGIN IMMEDIATE").unwrap();
        let _ = locked_tx.send(());
        let _ = release_rx.recv();
        writer_guard.execute_batch("ROLLBACK").unwrap();
    });
    locked_rx.await.unwrap();

    let mut req = Request::builder()
        .method("GET")
        .uri("/metrics")
        .header(
            header::AUTHORIZATION,
            format!("Bearer {}", cfg.auth.api_token),
        )
        .body(Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 45680))));
    let scrape_fut = call_router(state.clone(), req);
    let (st, _, body) = tokio::time::timeout(Duration::from_millis(500), scrape_fut)
        .await
        .expect("GET /metrics must not block on held SQLite writer Mutex");

    let _ = release_tx.send(());
    holder.join().unwrap();

    assert_eq!(st, StatusCode::OK);
    assert!(body.contains("strmflow_sqlite_wal_size_bytes"));
    assert!(body.contains("strmflow_process_uptime_seconds"));
}

#[tokio::test]
async fn test_get_metrics_reports_wal_size_bytes_async() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.server.metrics_enabled = true;
    cfg.server.metrics_token = "wal-metrics-token".to_string();
    cfg.server.metrics_loopback_only = false;

    let state = build_test_api_state(tmp.path(), &cfg);
    state.coord.db.save_config(&cfg).await.unwrap();

    let expected_wal = state.coord.db.wal_size_bytes_async().await;
    assert!(
        expected_wal > 0,
        "WAL file should be non-empty after writes"
    );
    assert_eq!(expected_wal, state.coord.db.wal_size_bytes());

    let req = Request::builder()
        .method("GET")
        .uri("/metrics")
        .header(header::AUTHORIZATION, "Bearer wal-metrics-token")
        .body(Body::empty())
        .unwrap();
    let (status, _, body) = call_router(state, req).await;
    assert_eq!(status, StatusCode::OK);
    let reported = parse_prom_metric_value(&body, "strmflow_sqlite_wal_size_bytes")
        .expect("strmflow_sqlite_wal_size_bytes must be present in /metrics");
    assert!(
        reported >= 0.0,
        "strmflow_sqlite_wal_size_bytes must be non-negative, got {}",
        reported
    );
}

#[tokio::test]
async fn test_http_metrics_build_header_presence_and_metrics_omission() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "build-header-token".to_string();
    cfg.server.metrics_enabled = true;
    cfg.server.metrics_loopback_only = true;

    let state = build_test_api_state(tmp.path(), &cfg);
    let auth_header = format!("Bearer {}", cfg.auth.api_token);
    let expected_ver = env!("CARGO_PKG_VERSION");

    // Non-/metrics routes include x-strmflow-build prefixed with CARGO_PKG_VERSION.
    let health_req = Request::builder()
        .method("GET")
        .uri("/healthz")
        .body(Body::empty())
        .unwrap();
    let (st, hdrs, _) = call_router(state.clone(), health_req).await;
    assert_eq!(st, StatusCode::OK);
    let health_build = hdrs
        .get("x-strmflow-build")
        .and_then(|v| v.to_str().ok())
        .expect("x-strmflow-build header on /healthz");
    assert!(
        health_build == expected_ver
            || health_build
                .strip_prefix(expected_ver)
                .is_some_and(|rest| rest.starts_with('-')),
        "unexpected x-strmflow-build header on /healthz: {}",
        health_build
    );

    let level_req = Request::builder()
        .method("GET")
        .uri("/api/logs/level")
        .header(header::AUTHORIZATION, &auth_header)
        .body(Body::empty())
        .unwrap();
    let (st, hdrs, _) = call_router(state.clone(), level_req).await;
    assert_eq!(st, StatusCode::OK);
    let level_build = hdrs
        .get("x-strmflow-build")
        .and_then(|v| v.to_str().ok())
        .expect("x-strmflow-build header on /api/logs/level");
    assert_eq!(level_build, health_build);

    // /metrics omits x-strmflow-build for both authenticated and unauthenticated scrapes.
    let mut metrics_ok_req = Request::builder()
        .method("GET")
        .uri("/metrics")
        .header(header::AUTHORIZATION, &auth_header)
        .body(Body::empty())
        .unwrap();
    metrics_ok_req
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 45681))));
    let (st, hdrs, _) = call_router(state.clone(), metrics_ok_req).await;
    assert_eq!(st, StatusCode::OK);
    assert!(
        hdrs.get("x-strmflow-build").is_none(),
        "/metrics 200 response must omit x-strmflow-build"
    );

    let metrics_unauth_req = Request::builder()
        .method("GET")
        .uri("/metrics")
        .body(Body::empty())
        .unwrap();
    let (st, hdrs, _) = call_router(state.clone(), metrics_unauth_req).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert!(
        hdrs.get("x-strmflow-build").is_none(),
        "/metrics 401 response must omit x-strmflow-build"
    );

    state.coord.shutdown_log_writer().await;
}
