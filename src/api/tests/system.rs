use super::*;
use crate::api::config::{merge_preserved_config_secrets, redact_config};
use crate::api::test_support::*;
use crate::api::*;
use crate::gdrive::GoogleDriveHub;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use chrono::Utc;
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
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

    // 1. Missing bearer token -> 401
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

    // 2. UI token (wrong for /metrics) -> 401
    let req_ui_tok = Request::builder()
        .method("GET")
        .uri("/metrics")
        .header(header::AUTHORIZATION, "Bearer ui-only-token")
        .body(Body::empty())
        .unwrap();
    let (st, _, _) = call_router(state.clone(), req_ui_tok).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // 3. Matching metrics bearer token -> 200 with Prometheus content-type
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

    // 4. Loopback-only restriction: non-loopback rejected with 401, loopback accepted with 200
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

    // 5. Disabled via CLI override -> 404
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

    // 6. Secret redaction & preservation on blank update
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

    // 1. Unauthenticated scrape with no ConnectInfo -> 401
    let req_no_ci = Request::builder()
        .method("GET")
        .uri("/metrics")
        .body(Body::empty())
        .unwrap();
    let (st, _, _) = call_router(state.clone(), req_no_ci).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // 2. Unauthenticated scrape from remote IP -> 401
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

    // 3. Default config (metrics_loopback_only = true, metrics_token = "", auth.enabled = true):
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

    // 4. Authenticated with auth.api_token from remote IP -> still 401 due to default loopback_only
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

    // 5. Explicit metrics_loopback_only = false + empty metrics_token + auth.enabled = true:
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

    // 6. Auth enabled with empty api_token and empty metrics_token ->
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

    // 7. Explicit opt-out: auth disabled + loopback_only disabled + no metrics_token -> 200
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

    // 1. Trigger HTTP middleware on both outer and nested routes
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

    // 2. Trigger Google Drive metrics (AccountCallGuard, rate slot wait, retries, pool error)
    let call_ok = state.coord.gdrive.begin_account_call("acc_metrics_1");
    call_ok.mark_success();
    let call_err = state.coord.gdrive.begin_account_call("acc_metrics_1");
    call_err.mark_error();
    state.coord.gdrive.record_pool_error(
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

    // 3. Trigger Sync & Workflow metrics
    crate::metrics::record_sync_run("full_tree", "success", 1.25);
    crate::metrics::record_workflow_run("success", 0.42);

    // 4. Trigger SQLite reader, writer, and pending approval batch gauge
    let _ = state.coord.db.list_drives().await.unwrap();
    let batch = PendingApprovalBatch {
        id: "batch-metrics-test".into(),
        task_id: "task-1".into(),
        task_name: "Task 1".into(),
        created_at: Utc::now(),
        reason: "test".into(),
        delete_strm_paths: vec!["/tmp/a.strm".into()],
        delete_folder_paths: vec![],
    };
    state.coord.db.save_pending_approval(&batch).await.unwrap();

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

    // Clean up pending approval batch
    let _ = state
        .coord
        .db
        .take_pending_approval("batch-metrics-test")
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
        "strmflow_sync_runs_total",
        "strmflow_sync_duration_seconds_bucket",
        "strmflow_workflow_runs_total",
        "strmflow_workflow_duration_seconds_bucket",
        "strmflow_pending_approval_batches",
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
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "stub-key".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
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
    assert_eq!(
        after,
        before + 1.0,
        "strmflow_sync_incremental_overflow_total must increment monotonically beyond 500-row history cap"
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn test_metrics_scrape_does_not_block_on_sqlite_writer_mutex() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = AppConfig::default();
    let state = build_test_api_state(tmp.path(), &cfg);

    // Hold an active SQLite write transaction on Database.writer
    let writer_guard = state.coord.db.lock_writer_raw();
    writer_guard.execute_batch("BEGIN IMMEDIATE").unwrap();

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

    assert_eq!(st, StatusCode::OK);
    assert!(body.contains("strmflow_sqlite_wal_size_bytes"));
    assert!(body.contains("strmflow_process_uptime_seconds"));

    writer_guard.execute_batch("ROLLBACK").unwrap();
    drop(writer_guard);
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
        shutdown_rx,
    };
    let mut app = build_router(state);

    // 1. Unauthenticated /healthz and /readyz return 200 even when auth is enabled.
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

    // 2. Flipping shutdown immediately causes /readyz -> 503 while /healthz remains 200.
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

    // 3. When SQLite check fails, /readyz returns 503 without leaking paths or secrets.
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
async fn test_dashboard_media_include_emby_false_skips_emby_fanout() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let emby_hits = Arc::new(AtomicUsize::new(0));
    let hits_info = emby_hits.clone();
    let hits_counts = emby_hits.clone();
    let hits_vfolders = emby_hits.clone();
    let hits_items = emby_hits.clone();

    let mock_emby = Router::new()
        .route(
            "/emby/System/Info",
            get(move || {
                let hits = hits_info.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "Id": "emby-uid-1",
                        "ServerName": "Mock Emby"
                    }))
                }
            }),
        )
        .route(
            "/emby/Items/Counts",
            get(move || {
                let hits = hits_counts.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "MovieCount": 12,
                        "SeriesCount": 4,
                        "EpisodeCount": 48
                    }))
                }
            }),
        )
        .route(
            "/emby/Library/VirtualFolders",
            get(move || {
                let hits = hits_vfolders.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!([{
                        "Name": "Movies",
                        "ItemId": "lib-1",
                        "Locations": ["/media/movies"]
                    }]))
                }
            }),
        )
        .route(
            "/emby/Items",
            get(move || {
                let hits = hits_items.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "Items": [{
                            "Id": "item-1",
                            "Name": "Dune",
                            "Type": "Movie",
                            "ProductionYear": 2021,
                            "DateCreated": "2026-01-02T12:00:00Z",
                            "ImageTags": { "Primary": "tag1" },
                            "Path": "/media/movies/Dune/Dune.strm"
                        }]
                    }))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, mock_emby).await;
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "dashboard-media-token".into();
    cfg.emby_servers = vec![EmbyServerConfig {
        id: "emby-test".into(),
        name: "Mock Emby".into(),
        enabled: true,
        host: format!("http://{}", addr),
        public_host: String::new(),
        api_key: "stub-key".into(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        path_mappings: vec![],
    }];
    let state = build_test_api_state(tmp.path(), &cfg);

    let now = Utc::now().to_rfc3339();
    state
        .coord
        .db
        .blocking()
        .append_media_activities(&[
            MediaActivityRecord {
                id: 0,
                created_at: now.clone(),
                task_id: "task-1".into(),
                task_name: "Movies Sync".into(),
                action: "added".into(),
                media_title: "Dune".into(),
                episode_label: String::new(),
                file_name: "Dune.mkv".into(),
                rel_path: "Movies/Dune.strm".into(),
                file_size: 2048,
                meta_gc_count: 0,
                poster_url: None,
                emby_web_url: None,
            },
            MediaActivityRecord {
                id: 0,
                created_at: now,
                task_id: "task-2".into(),
                task_name: "Shows Sync".into(),
                action: "deleted".into(),
                media_title: "Severance".into(),
                episode_label: "S01E01".into(),
                file_name: "Severance.S01E01.mkv".into(),
                rel_path: "Shows/Severance/S01E01.strm".into(),
                file_size: 1024,
                meta_gc_count: 1,
                poster_url: None,
                emby_web_url: None,
            },
        ])
        .unwrap();

    // Verify include_emby=false makes zero Emby HTTP requests and returns SQLite activities only
    let req_skip = Request::builder()
        .method("GET")
        .uri("/api/dashboard/media?include_emby=false")
        .header(header::AUTHORIZATION, "Bearer dashboard-media-token")
        .body(Body::empty())
        .unwrap();
    let (st_skip, _, body_skip) = call_router(state.clone(), req_skip).await;
    assert_eq!(st_skip, StatusCode::OK);
    assert_eq!(
        emby_hits.load(Ordering::SeqCst),
        0,
        "include_emby=false must not send any HTTP requests to Emby"
    );
    let resp_skip: DashboardMediaResp = serde_json::from_str(&body_skip).unwrap();
    assert!(!resp_skip.emby_connected);
    assert!(resp_skip.emby_summaries.is_empty());
    assert!(resp_skip.latest_items.is_empty());
    assert_eq!(resp_skip.today_added_count, 0);
    assert_eq!(resp_skip.today_deleted_count, 0);
    assert_eq!(resp_skip.recent_added.len(), 1);
    assert_eq!(resp_skip.recent_added[0].media_title, "Dune");
    assert!(resp_skip.recent_added[0].poster_url.is_none());
    assert!(resp_skip.recent_added[0].emby_web_url.is_none());
    assert_eq!(resp_skip.recent_deleted.len(), 1);
    assert_eq!(resp_skip.recent_deleted[0].media_title, "Severance");

    // Verify default GET /api/dashboard/media preserves full Emby snapshot and poster enrichment
    let req_default = Request::builder()
        .method("GET")
        .uri("/api/dashboard/media")
        .header(header::AUTHORIZATION, "Bearer dashboard-media-token")
        .body(Body::empty())
        .unwrap();
    let (st_default, _, body_default) = call_router(state, req_default).await;
    assert_eq!(st_default, StatusCode::OK);
    assert_eq!(
        emby_hits.load(Ordering::SeqCst),
        4,
        "default /api/dashboard/media must query all 4 Emby dashboard endpoints"
    );
    let resp_default: DashboardMediaResp = serde_json::from_str(&body_default).unwrap();
    assert!(resp_default.emby_connected);
    assert_eq!(resp_default.emby_summaries.len(), 1);
    assert_eq!(resp_default.latest_items.len(), 1);
    assert_eq!(resp_default.today_added_count, 1);
    assert_eq!(resp_default.today_deleted_count, 1);
    assert_eq!(resp_default.recent_added.len(), 1);
    assert_eq!(
        resp_default.recent_added[0].poster_url.as_deref(),
        Some("/api/emby/poster/emby-test/item-1")
    );
    assert!(resp_default.recent_added[0].emby_web_url.is_some());
}

#[tokio::test]
async fn test_sse_events_active_clients_gauge_and_lagged_dropped_events_counter() {
    use tower::ServiceExt as _;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "sse-metrics-token".to_string();
    cfg.server.metrics_enabled = true;
    cfg.server.metrics_token = "sse-prom-token".to_string();
    cfg.server.metrics_loopback_only = false;

    let mut state = build_test_api_state(tmp.path(), &cfg);
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    state.shutdown_rx = shutdown_rx;
    let app = build_router(state.clone());

    let scrape_metric = |metric_name: &'static str| {
        let state = state.clone();
        async move {
            let req = Request::builder()
                .method("GET")
                .uri("/metrics")
                .header(header::AUTHORIZATION, "Bearer sse-prom-token")
                .body(Body::empty())
                .unwrap();
            let (st, _, body) = call_router(state, req).await;
            assert_eq!(st, StatusCode::OK);
            let value = body
                .lines()
                .find_map(|line| {
                    let (head, val) = line.rsplit_once(' ')?;
                    if head == metric_name {
                        val.parse::<f64>().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0.0);
            (body, value)
        }
    };

    let (_, clients_before) = scrape_metric("strmflow_sse_active_clients").await;
    let (_, dropped_before) = scrape_metric("strmflow_sse_dropped_events_total").await;

    // Open SSE stream to /api/events
    let sse_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/events")
                .header(header::AUTHORIZATION, "Bearer sse-metrics-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sse_resp.status(), StatusCode::OK);

    let (body_open, clients_open) = scrape_metric("strmflow_sse_active_clients").await;
    assert!(body_open.contains("# TYPE strmflow_sse_active_clients gauge"));
    assert_eq!(
        clients_open,
        clients_before + 1.0,
        "strmflow_sse_active_clients must increment while /api/events is open"
    );

    // Overflow the 512-slot broadcast channel by sending 525 events without polling the SSE body.
    // The receiver lags by 525 - 512 = 13 events.
    let overflow_total: u64 = 525;
    let expected_skipped: u64 = overflow_total - 512;
    for i in 0..overflow_total {
        let _ = state.coord.log_tx.send(RealtimeLogEvent {
            id: i + 1,
            timestamp: Utc::now(),
            level: "INFO".into(),
            scope: "SseTest".into(),
            message: format!("msg-{}", i),
        });
    }

    // Poll one chunk from the SSE body so BroadcastStream observes RecvError::Lagged(13)
    // and then yields the next live event.
    let mut sse_stream = sse_resp.into_body().into_data_stream();
    let chunk = tokio::time::timeout(Duration::from_secs(2), sse_stream.next())
        .await
        .expect("timed out waiting for SSE chunk after broadcast lag")
        .expect("SSE stream ended unexpectedly")
        .expect("SSE chunk error");
    assert!(!chunk.is_empty());

    let (body_lagged, dropped_after) = scrape_metric("strmflow_sse_dropped_events_total").await;
    assert!(body_lagged.contains("# TYPE strmflow_sse_dropped_events_total counter"));
    assert!(
        dropped_after - dropped_before >= expected_skipped as f64,
        "expected strmflow_sse_dropped_events_total to increase by at least {} (before={}, after={})",
        expected_skipped,
        dropped_before,
        dropped_after
    );

    // Drop the SSE response stream to simulate client disconnect -> RAII guard must decrement gauge.
    drop(sse_stream);

    let (_, clients_after) = scrape_metric("strmflow_sse_active_clients").await;
    assert_eq!(
        clients_after, clients_before,
        "strmflow_sse_active_clients must return to baseline after disconnect"
    );

    // Also verify server shutdown (take_until) ends the SSE stream and decrements the gauge.
    let sse_resp2 = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/events")
                .header(header::AUTHORIZATION, "Bearer sse-metrics-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sse_resp2.status(), StatusCode::OK);
    let (_, clients_open2) = scrape_metric("strmflow_sse_active_clients").await;
    assert_eq!(clients_open2, clients_before + 1.0);

    let _ = shutdown_tx.send(true);
    let mut sse_stream2 = sse_resp2.into_body().into_data_stream();
    let ended = tokio::time::timeout(Duration::from_secs(2), sse_stream2.next())
        .await
        .expect("SSE stream should terminate promptly on shutdown");
    assert!(ended.is_none());
    drop(sse_stream2);

    let (_, clients_after_shutdown) = scrape_metric("strmflow_sse_active_clients").await;
    assert_eq!(
        clients_after_shutdown, clients_before,
        "strmflow_sse_active_clients must return to baseline after shutdown"
    );
}
