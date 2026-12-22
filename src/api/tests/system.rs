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

    // 3. Trigger Sync & Workflow metrics
    crate::metrics::record_sync_run("full_tree", "success", 1.25);
    crate::metrics::record_workflow_run("success", 0.42);
    crate::metrics::record_oversized_meta_skipped("full", "cloud");
    crate::metrics::record_oversized_meta_action("enqueued");

    // 4. Trigger SQLite reader, writer, and pending approval batch gauge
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
        sync_subtitles_via_strm_assistant: false,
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
                release_summary: None,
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
                release_summary: None,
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
        Some("/api/emby/poster/emby-test/item-1?tag=tag1")
    );
    assert!(resp_default.recent_added[0].emby_web_url.is_some());
}

#[tokio::test]
async fn test_get_overview_uses_aggregates_and_supports_summary_mode() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "overview-test-token".into();
    let state = build_test_api_state(tmp.path(), &cfg);

    {
        let bdb = state.coord.db.blocking();
        bdb.upsert_account(&GoogleAccount {
            id: "acc-ov-1".into(),
            name: "Overview Account".into(),
            email: "ov@example.com".into(),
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
        .unwrap();

        bdb.upsert_drive(&DriveRecord {
            drive_id: "drv-ov-1".into(),
            account_id: "acc-ov-1".into(),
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
            watch_channel_id: "watch-chan-1".into(),
            watch_resource_id: "res-1".into(),
            watch_expiration: None,
            total_nodes: 350,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        })
        .unwrap();

        bdb.upsert_drive(&DriveRecord {
            drive_id: "drv-ov-2".into(),
            account_id: "acc-ov-1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Shows".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 150,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        })
        .unwrap();

        let make_task = |id: &str, enabled: bool| SyncTask {
            id: id.into(),
            name: format!("Task {}", id),
            enabled,
            drive_id: "drv-ov-1".into(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: "drv-ov-1".into(),
            local_mount_root: String::new(),
            strm_output_dir: "/tmp/strm".into(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 0,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Cloud,
            cloud_link_type: CloudLinkType::Custom,
            cloud_base_url: "https://example.com".into(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: false,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            max_meta_size_mb: 100,
            oversized_meta_approval_enabled: true,
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: String::new(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: String::new(),
        };
        bdb.upsert_task(&make_task("task-ov-1", true)).unwrap();
        bdb.upsert_task(&make_task("task-ov-2", false)).unwrap();

        bdb.save_pending_approval(&PendingApprovalBatch {
            id: "appr-ov-1".into(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: "task-ov-1".into(),
            task_name: "Task task-ov-1".into(),
            created_at: Utc::now(),
            reason: "delete threshold".into(),
            breaker_meta: None,
            delete_strm_paths: vec!["/tmp/a.strm".into()],
            delete_folder_paths: vec![],
            delete_meta_paths: vec![],
            oversized_meta_items: Vec::new(),
        })
        .unwrap();

        bdb.append_history(&SyncExecutionStats {
            task_id: "task-ov-1".into(),
            task_name: "Task task-ov-1".into(),
            mode: "incremental".into(),
            ..Default::default()
        })
        .unwrap();
    }

    let _job_guard = state.coord.begin_job(
        "sync",
        "task-ov-1",
        "Task task-ov-1",
        "Syncing overview test",
        "running",
    );

    // Default GET /api/overview preserves recent_history and active_jobs without scanning drives
    state.coord.db.reset_query_stats();
    let req_default = Request::builder()
        .method("GET")
        .uri("/api/overview")
        .header(header::AUTHORIZATION, "Bearer overview-test-token")
        .body(Body::empty())
        .unwrap();
    let (st_default, _, body_default) = call_router(state.clone(), req_default).await;
    assert_eq!(st_default, StatusCode::OK);
    assert_eq!(
        state.coord.db.query_stats().list_drives_calls,
        0,
        "GET /api/overview must not call list_drives"
    );
    let val_default: serde_json::Value = serde_json::from_str(&body_default).unwrap();
    assert_eq!(val_default["total_accounts"], 1);
    assert_eq!(val_default["total_drives"], 2);
    assert_eq!(val_default["total_indexed_nodes"], 500);
    assert_eq!(val_default["total_tasks"], 2);
    assert_eq!(val_default["enabled_tasks"], 1);
    assert_eq!(val_default["active_watches"], 1);
    assert_eq!(val_default["pending_approvals"], 1);
    assert_eq!(val_default["today_completed_tasks"], 1);
    assert_eq!(val_default["history_completed_tasks"], 1);
    assert_eq!(val_default["recent_history"].as_array().unwrap().len(), 1);
    assert_eq!(val_default["active_jobs"].as_array().unwrap().len(), 1);

    // Summary mode returns identical scalar counts with empty recent_history and active_jobs
    state.coord.db.reset_query_stats();
    let req_summary = Request::builder()
        .method("GET")
        .uri("/api/overview?summary=true")
        .header(header::AUTHORIZATION, "Bearer overview-test-token")
        .body(Body::empty())
        .unwrap();
    let (st_summary, _, body_summary) = call_router(state.clone(), req_summary).await;
    assert_eq!(st_summary, StatusCode::OK);
    assert_eq!(
        state.coord.db.query_stats().list_drives_calls,
        0,
        "GET /api/overview?summary=true must not call list_drives"
    );
    let val_summary: serde_json::Value = serde_json::from_str(&body_summary).unwrap();
    assert_eq!(val_summary["total_accounts"], 1);
    assert_eq!(val_summary["total_drives"], 2);
    assert_eq!(val_summary["total_indexed_nodes"], 500);
    assert_eq!(val_summary["total_tasks"], 2);
    assert_eq!(val_summary["enabled_tasks"], 1);
    assert_eq!(val_summary["active_watches"], 1);
    assert_eq!(val_summary["pending_approvals"], 1);
    assert_eq!(val_summary["today_completed_tasks"], 1);
    assert_eq!(val_summary["history_completed_tasks"], 1);
    assert!(val_summary["recent_history"].as_array().unwrap().is_empty());
    assert!(val_summary["active_jobs"].as_array().unwrap().is_empty());
}

#[tokio::test]
#[ignore = "Performance benchmark comparing legacy full-scan overview vs SQLite aggregates and summary=true on a seeded DB"]
async fn bench_get_overview_seeded_latency_and_bytes() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "bench-overview-token".into();
    let state = build_test_api_state(tmp.path(), &cfg);

    {
        let bdb = state.coord.db.blocking();
        for i in 0..50usize {
            bdb.upsert_account(&GoogleAccount {
                id: format!("acc-{}", i),
                name: format!("Account {}", i),
                email: format!("acc{}@example.com", i),
                auth_type: GoogleAuthType::OAuth,
                client_id: "client-id-placeholder".into(),
                client_secret: "client-secret-placeholder".into(),
                refresh_token: "refresh-token-placeholder".into(),
                sa_private_key: String::new(),
                sa_project_id: String::new(),
                sa_token_uri: String::new(),
                oauth_scopes: "https://www.googleapis.com/auth/drive.readonly".into(),
                qps_limit: Some(5.0),
                enabled: true,
                read_only_lock: false,
                created_at: Utc::now(),
            })
            .unwrap();
        }
        for i in 0..50usize {
            bdb.upsert_drive(&DriveRecord {
                drive_id: format!("drv-{}", i),
                account_id: format!("acc-{}", i),
                watch_account_id: String::new(),
                pool_id: String::new(),
                pull_concurrency_mode: "auto".into(),
                pull_concurrency: 4,
                pull_stream_cap: 8,
                pull_calibrated_at: None,
                drive_name: format!("Drive {}", i),
                remark: String::new(),
                is_team_drive: true,
                start_page_token: format!("tok-{}", i),
                watch_channel_id: if i % 2 == 0 {
                    format!("chan-{}", i)
                } else {
                    String::new()
                },
                watch_resource_id: format!("res-{}", i),
                watch_expiration: None,
                total_nodes: 1000 + i as i64,
                last_full_sync_at: None,
                last_inc_sync_at: None,
            })
            .unwrap();
        }
        for i in 0..100usize {
            bdb.upsert_task(&SyncTask {
                id: format!("task-{}", i),
                name: format!("Task {}", i),
                enabled: i % 3 != 0,
                drive_id: format!("drv-{}", i % 50),
                cloud_monitor_path: "/Movies".into(),
                cloud_monitor_folder_id: format!("drv-{}", i % 50),
                local_mount_root: String::new(),
                strm_output_dir: format!("/tmp/strm/{}", i),
                folder_mappings: vec![],
                mount_check_group_id: String::new(),
                realtime_webhook_enabled: true,
                poll_interval_seconds: 300,
                full_sync_interval_hours: 24,
                num_threads: 4,
                meta_download_cap: 0,
                meta_upload_streams: 0,
                meta_upload_cap: 0,
                strm_mode: StrmMode::Cloud,
                cloud_link_type: CloudLinkType::Custom,
                cloud_base_url: "https://example.com/media".into(),
                cloud_url_suffix: String::new(),
                strm_strip_prefix: String::new(),
                strm_exts: ".mkv,.mp4".into(),
                min_video_size_mb: 0,
                exclude_keywords: String::new(),
                skip_bdmv_fragments: true,
                force_overwrite_strm: false,
                download_missing_meta: false,
                meta_download_source: MetaDownloadSource::DriveApi,
                meta_exts: ".nfo,.jpg".into(),
                max_meta_size_mb: 100,
                oversized_meta_approval_enabled: true,
                conflict_policy: MetaConflictPolicy::KeepLocal,
                local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
                upload_meta_whitelist: String::new(),
                enable_paired_orphan_gc: true,
                protect_subtitles_on_delete: false,
                clean_empty_folders: true,
                direct_folder_delete_fastpath: true,
                circuit_breaker_enabled: true,
                max_delete_count: 200,
                max_delete_ratio: 0.15,
                last_run_at: None,
                last_status: "ok".into(),
            })
            .unwrap();
        }
        for i in 0..50usize {
            bdb.save_pending_approval(&PendingApprovalBatch {
                id: format!("appr-{}", i),
                kind: ApprovalBatchKind::DeleteCircuitBreaker,
                task_id: format!("task-{}", i),
                task_name: format!("Task {}", i),
                created_at: Utc::now(),
                reason: "delete threshold exceeded".into(),
                breaker_meta: None,
                delete_strm_paths: (0..20)
                    .map(|j| format!("/tmp/strm/{}/Movie_{}.strm", i, j))
                    .collect(),
                delete_folder_paths: vec![format!("/tmp/strm/{}/OldFolder", i)],
                delete_meta_paths: vec![],
                oversized_meta_items: Vec::new(),
            })
            .unwrap();
        }
        for i in 0..15usize {
            bdb.append_history(&SyncExecutionStats {
                task_id: format!("task-{}", i),
                task_name: format!("Task {}", i),
                mode: "incremental".into(),
                sample_actions: (0..20)
                    .map(|j| format!("+ Movies/Show_{}/S01E{:02}.strm", i, j))
                    .collect(),
                ..Default::default()
            })
            .unwrap();
        }
    }

    let iterations = 50usize;
    let legacy_start = std::time::Instant::now();
    for _ in 0..iterations {
        let _ = state
            .coord
            .db
            .run_blocking(|db| {
                let accounts = db.list_accounts()?;
                let drives = db.list_drives()?;
                let tasks = db.list_tasks()?;
                let approvals = db.list_pending_approvals()?;
                let history = db.list_history(15)?;
                let completed = db.count_completed_runs().unwrap_or((0, 0));
                Ok((
                    accounts.len(),
                    drives.len(),
                    tasks.len(),
                    approvals.len(),
                    history.len(),
                    completed,
                ))
            })
            .await
            .unwrap();
    }
    let legacy_us = legacy_start.elapsed().as_micros() / iterations as u128;

    let agg_start = std::time::Instant::now();
    for _ in 0..iterations {
        let _ = state
            .coord
            .db
            .run_blocking(|db| db.get_overview_counts())
            .await
            .unwrap();
    }
    let agg_us = agg_start.elapsed().as_micros() / iterations as u128;

    use tower::ServiceExt;
    let app = build_router(state.clone());

    let default_start = std::time::Instant::now();
    let mut default_bytes = 0usize;
    for _ in 0..iterations {
        let req = Request::builder()
            .method("GET")
            .uri("/api/overview")
            .header(header::AUTHORIZATION, "Bearer bench-overview-token")
            .body(Body::empty())
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        default_bytes = body.len();
    }
    let default_us = default_start.elapsed().as_micros() / iterations as u128;

    let summary_start = std::time::Instant::now();
    let mut summary_bytes = 0usize;
    for _ in 0..iterations {
        let req = Request::builder()
            .method("GET")
            .uri("/api/overview?summary=true")
            .header(header::AUTHORIZATION, "Bearer bench-overview-token")
            .body(Body::empty())
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        summary_bytes = body.len();
    }
    let summary_us = summary_start.elapsed().as_micros() / iterations as u128;

    eprintln!(
        "overview bench ({} iters): legacy_db={}us | agg_db={}us | default_api={}us ({} bytes) | summary_api={}us ({} bytes)",
        iterations, legacy_us, agg_us, default_us, default_bytes, summary_us, summary_bytes
    );
    assert!(summary_bytes < default_bytes);
}

#[derive(Clone, Default)]
struct TestTracingBuf(Arc<parking_lot::Mutex<Vec<u8>>>);

struct TestTracingWriter(Arc<parking_lot::Mutex<Vec<u8>>>);

impl std::io::Write for TestTracingWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for TestTracingBuf {
    type Writer = TestTracingWriter;

    fn make_writer(&'a self) -> Self::Writer {
        TestTracingWriter(Arc::clone(&self.0))
    }
}

#[tokio::test]
async fn test_internal_err_returns_500_logs_error_with_request_id_and_records_5xx_metrics() {
    use tempfile::TempDir;
    use tower::ServiceExt;
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::EnvFilter;

    let tmp = TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "internal-err-500-token".to_string();
    let state = build_test_api_state(tmp.path(), &cfg);

    // Drop sync_history so GET /api/history hits a SQLite query error routed through internal_err.
    {
        let conn = state.coord.db.lock_writer_raw();
        conn.execute("DROP TABLE sync_history", []).unwrap();
    }

    let _metrics_guard = PROMETHEUS_METRICS_TEST_LOCK.lock().await;
    let before_body = state.metrics_handle.render();
    let req_prefix =
        "strmflow_http_requests_total{method=\"GET\",route=\"/api/history\",status_class=\"5xx\"}";
    let dur_prefix =
        "strmflow_http_request_duration_seconds_count{method=\"GET\",route=\"/api/history\",status_class=\"5xx\"}";
    let before_req = parse_prom_metric_value(&before_body, req_prefix).unwrap_or(0.0);
    let before_dur = parse_prom_metric_value(&before_body, dur_prefix).unwrap_or(0.0);

    let buf = TestTracingBuf::default();
    let subscriber = tracing_subscriber::registry()
        .with(EnvFilter::new("info"))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(buf.clone()),
        );
    let _guard = tracing::subscriber::set_default(subscriber);

    let req_id = "req-internal-err-500-check";
    let app = build_router(state.clone()).layer(crate::logging::build_http_trace_layer());
    let resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/history")
                .header(header::AUTHORIZATION, "Bearer internal-err-500-token")
                .header("x-request-id", req_id)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body = read_json_body(resp).await;
    let err_msg = body["error"]
        .as_str()
        .expect("500 response must include JSON error string");
    assert!(
        err_msg.contains("sync_history"),
        "expected SQLite table error in JSON body, got: {}",
        err_msg
    );

    let after_body = state.metrics_handle.render();
    let after_req = parse_prom_metric_value(&after_body, req_prefix).unwrap_or(0.0);
    let after_dur = parse_prom_metric_value(&after_body, dur_prefix).unwrap_or(0.0);
    assert!(
        after_req >= before_req + 1.0,
        "500 response must increment strmflow_http_requests_total with status_class=5xx (before={}, after={})",
        before_req,
        after_req
    );
    assert!(
        after_dur >= before_dur + 1.0,
        "500 response must record strmflow_http_request_duration_seconds with status_class=5xx (before={}, after={})",
        before_dur,
        after_dur
    );

    let raw_logs = String::from_utf8(buf.0.lock().clone()).unwrap();
    let parsed_lines: Vec<serde_json::Value> = raw_logs
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("valid JSON log line"))
        .collect();
    let found_internal_err_log = parsed_lines.iter().any(|entry| {
        entry["level"] == "ERROR"
            && entry["fields"]["message"] == "API internal error"
            && entry["fields"]["error"]
                .as_str()
                .is_some_and(|e| e.contains("sync_history"))
            && entry["span"]["name"] == "http_request"
            && entry["span"]["request_id"] == req_id
    });
    assert!(
        found_internal_err_log,
        "expected ERROR log from internal_err with request_id={} inside http_request span, got: {}",
        req_id, raw_logs
    );
}

#[tokio::test]
async fn test_silent_error_drops_emit_structured_logs() {
    use tempfile::TempDir;
    use tower::ServiceExt;
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::EnvFilter;

    let tmp = TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "silent-drop-log-token".to_string();
    cfg.emby_servers.push(EmbyServerConfig {
        id: "emby-test-1".to_string(),
        name: "TestEmby".to_string(),
        enabled: true,
        host: "http://127.0.0.1:8096".to_string(),
        public_host: String::new(),
        api_key: "secret-key-do-not-log".to_string(),
        time_delay: 1,
        refresh_on_strm: true,
        refresh_on_metadata: true,
        refresh_on_wash: true,
        sync_subtitles_via_strm_assistant: false,
        path_mappings: Vec::new(),
    });
    let state = build_test_api_state(tmp.path(), &cfg);

    {
        let conn = state.coord.db.lock_writer_raw();
        conn.execute("DROP TABLE sync_history", []).unwrap();
    }

    let buf = TestTracingBuf::default();
    let subscriber = tracing_subscriber::registry()
        .with(EnvFilter::new("warn"))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(buf.clone()),
        );
    let _guard = tracing::subscriber::set_default(subscriber);

    // Capture the warning emitted inside BlockingDb::get_overview_counts on its blocking thread.
    let sub_for_db = tracing_subscriber::registry()
        .with(EnvFilter::new("warn"))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(buf.clone()),
        );
    let counts = state
        .coord
        .db
        .run_blocking(move |db| {
            let _db_guard = tracing::subscriber::set_default(sub_for_db);
            db.get_overview_counts()
        })
        .await
        .unwrap();
    assert_eq!(counts.today_completed_tasks, 0);
    assert_eq!(counts.history_completed_tasks, 0);

    let app = build_router(state.clone());
    let overview_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/overview?summary=true")
                .header(header::AUTHORIZATION, "Bearer silent-drop-log-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(overview_resp.status(), StatusCode::OK);
    let overview_body = read_json_body(overview_resp).await;
    assert_eq!(overview_body["today_completed_tasks"], 0);
    assert_eq!(overview_body["history_completed_tasks"], 0);

    // Trigger proxy_emby_poster error offline with an invalid item_id.
    let poster_resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/emby/poster/emby-test-1/bad.item")
                .header(header::AUTHORIZATION, "Bearer silent-drop-log-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(poster_resp.status(), StatusCode::NOT_FOUND);

    let raw_logs = String::from_utf8(buf.0.lock().clone()).unwrap();
    assert!(
        !raw_logs.contains("secret-key-do-not-log"),
        "logs must never leak Emby API key: {}",
        raw_logs
    );
    let parsed_lines: Vec<serde_json::Value> = raw_logs
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("valid JSON log line"))
        .collect();
    let found_overview_warn = parsed_lines.iter().any(|entry| {
        entry["level"] == "WARN"
            && entry["fields"]["message"]
                .as_str()
                .is_some_and(|m| m.contains("get_overview_counts failed to count completed runs"))
    });
    assert!(
        found_overview_warn,
        "expected WARN log when get_overview_counts fails to count completed runs, got: {}",
        raw_logs
    );
    let found_poster_warn = parsed_lines.iter().any(|entry| {
        entry["level"] == "WARN"
            && entry["fields"]["server_id"] == "emby-test-1"
            && entry["fields"]["item_id"] == "bad.item"
            && entry["fields"]["message"]
                .as_str()
                .is_some_and(|m| m.contains("proxy_emby_poster failed to fetch poster"))
    });
    assert!(
        found_poster_warn,
        "expected WARN log with server_id and item_id from proxy_emby_poster, got: {}",
        raw_logs
    );
}

#[tokio::test]
async fn test_reclassified_precondition_not_found_and_probe_handlers_avoid_5xx() {
    use tower::ServiceExt;

    let proxy_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_addr = proxy_listener.local_addr().unwrap();
    let proxy_task = tokio::spawn(async move {
        while let Ok((stream, _)) = proxy_listener.accept().await {
            drop(stream);
        }
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "reclassify-check-token".into();
    cfg.google.proxy_url = format!("http://{}", proxy_addr);
    cfg.emby_servers.clear();
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state.clone());
    let auth = "Bearer reclassify-check-token";

    let call = |method: &'static str, uri: &'static str, body: &'static str| {
        let app = app.clone();
        async move {
            let mut builder = Request::builder()
                .method(method)
                .uri(uri)
                .header(header::AUTHORIZATION, auth);
            if !body.is_empty() {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
            }
            app.oneshot(builder.body(Body::from(body)).unwrap())
                .await
                .unwrap()
                .status()
        }
    };

    // Active job precondition on system update apply returns 400.
    let job = state
        .coord
        .begin_job("task_sync", "t1", "Task 1", "sync", "running");
    assert_eq!(
        call(
            "POST",
            "/api/system/update/apply",
            r#"{"force_while_busy":false}"#
        )
        .await,
        StatusCode::BAD_REQUEST
    );
    drop(job);

    // Missing drive on pull-tree, sync-incremental, dedupe, and dedupe/start returns 404.
    for (uri, body) in [
        ("/api/drives/missing-drive/pull-tree", ""),
        ("/api/drives/missing-drive/sync-incremental", ""),
        ("/api/drives/missing-drive/dedupe", r#"{"dry_run":false}"#),
        (
            "/api/drives/missing-drive/dedupe/start",
            r#"{"dry_run":false}"#,
        ),
    ] {
        assert_eq!(
            call("POST", uri, body).await,
            StatusCode::NOT_FOUND,
            "uri={}",
            uri
        );
    }

    // Read-only locked drive on dedupe/start and unreachable account probe return 400.
    let ro_acc = GoogleAccount {
        id: "acc-ro-check".into(),
        name: "RO Acc".into(),
        email: "ro@example.com".into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rtok".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: true,
        created_at: Utc::now(),
    };
    state.coord.db.upsert_account(&ro_acc).await.unwrap();
    let ro_drive = DriveRecord {
        drive_id: "drv-ro-check".into(),
        account_id: ro_acc.id.clone(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: "RO Drive".into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "1".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    };
    state.coord.db.upsert_drive(&ro_drive).await.unwrap();
    assert_eq!(
        call(
            "POST",
            "/api/drives/drv-ro-check/dedupe/start",
            r#"{"dry_run":false}"#
        )
        .await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call("POST", "/api/accounts/acc-ro-check/discover-drives", "").await,
        StatusCode::BAD_REQUEST
    );

    // FullTree task run with missing drive returns 400.
    let task: SyncTask = serde_json::from_value(serde_json::json!({
        "id": "task-missing-drv",
        "name": "Missing Drive Task",
        "drive_id": "drv-does-not-exist",
        "cloud_monitor_path": "/",
        "cloud_monitor_folder_id": "",
        "strm_output_dir": tmp.path().join("strm_out").to_string_lossy(),
        "strm_mode": "local",
        "cloud_link_type": "cd2",
        "meta_download_source": "drive_api",
        "conflict_policy": "cloud_overwrite",
        "local_only_policy": "keep_local",
        "last_run_at": null,
        "last_status": ""
    }))
    .unwrap();
    state.coord.db.upsert_task(&task).await.unwrap();
    assert_eq!(
        call(
            "POST",
            "/api/tasks/task-missing-drv/run",
            r#"{"mode":"full_tree"}"#
        )
        .await,
        StatusCode::BAD_REQUEST
    );

    // Missing pool delete returns 404 and unconfigured Emby force-refresh returns 400.
    assert_eq!(
        call("DELETE", "/api/pools/missing-pool", "").await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(
            "POST",
            "/api/emby/force-refresh",
            r#"{"target_path":"/media/movie.strm"}"#
        )
        .await,
        StatusCode::BAD_REQUEST
    );

    proxy_task.abort();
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

#[tokio::test]
async fn test_get_dashboard_media_limit_clamping_and_bad_request() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "dashboard-limit-token".into();
    let state = build_test_api_state(tmp.path(), &cfg);

    let now = Utc::now();
    let mut records = Vec::new();
    for idx in 0..3 {
        records.push(MediaActivityRecord {
            id: 0,
            created_at: (now - chrono::Duration::seconds(idx)).to_rfc3339(),
            task_id: "t-limit".into(),
            task_name: "Movies".into(),
            action: "added".into(),
            media_title: format!("AddedMovie{idx}"),
            episode_label: String::new(),
            file_name: format!("AddedMovie{idx}.mkv"),
            rel_path: format!("Movies/AddedMovie{idx}.strm"),
            file_size: 1024,
            meta_gc_count: 0,
            poster_url: None,
            emby_web_url: None,
            release_summary: None,
        });
        records.push(MediaActivityRecord {
            id: 0,
            created_at: (now - chrono::Duration::seconds(idx)).to_rfc3339(),
            task_id: "t-limit".into(),
            task_name: "Movies".into(),
            action: "deleted".into(),
            media_title: format!("DeletedMovie{idx}"),
            episode_label: String::new(),
            file_name: format!("DeletedMovie{idx}.mkv"),
            rel_path: format!("Movies/DeletedMovie{idx}.strm"),
            file_size: 1024,
            meta_gc_count: 0,
            poster_url: None,
            emby_web_url: None,
            release_summary: None,
        });
    }
    state
        .coord
        .db
        .blocking()
        .append_media_activities(&records)
        .unwrap();

    let call = |uri: &str| {
        let state = state.clone();
        let uri = uri.to_string();
        async move {
            let req = Request::builder()
                .method("GET")
                .uri(&uri)
                .header(header::AUTHORIZATION, "Bearer dashboard-limit-token")
                .body(Body::empty())
                .unwrap();
            call_router(state, req).await
        }
    };

    let (st_two, _, body_two) = call("/api/dashboard/media?include_emby=false&limit=2").await;
    assert_eq!(st_two, StatusCode::OK);
    let resp_two: DashboardMediaResp = serde_json::from_str(&body_two).unwrap();
    assert_eq!(resp_two.recent_added.len(), 2);
    assert_eq!(resp_two.recent_deleted.len(), 2);

    let (st_zero, _, body_zero) = call("/api/dashboard/media?include_emby=false&limit=0").await;
    assert_eq!(st_zero, StatusCode::OK);
    let resp_zero: DashboardMediaResp = serde_json::from_str(&body_zero).unwrap();
    assert_eq!(resp_zero.recent_added.len(), 1);
    assert_eq!(resp_zero.recent_deleted.len(), 1);

    let (st_high, _, body_high) = call("/api/dashboard/media?include_emby=false&limit=999").await;
    assert_eq!(st_high, StatusCode::OK);
    let resp_high: DashboardMediaResp = serde_json::from_str(&body_high).unwrap();
    assert_eq!(resp_high.recent_added.len(), 3);
    assert_eq!(resp_high.recent_deleted.len(), 3);

    for bad_uri in [
        "/api/dashboard/media?include_emby=false&limit=abc",
        "/api/dashboard/media?include_emby=false&limit=-1",
    ] {
        let (st_bad, _, _) = call(bad_uri).await;
        assert_eq!(
            st_bad,
            StatusCode::BAD_REQUEST,
            "invalid limit query {bad_uri} must return 400"
        );
    }

    state.coord.shutdown_log_writer().await;
}

async fn spawn_mock_update_github_server(fail_stable: bool) -> String {
    use axum::routing::get;

    let app = Router::new()
        .route(
            "/repos/RingoPipe/strmflow/releases/latest",
            get(move || async move {
                if fail_stable {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(json!({ "message": "upstream failure" })),
                    )
                } else {
                    (
                        StatusCode::OK,
                        Json(json!({
                            "tag_name": "v99.0.0",
                            "html_url": "https://github.com/RingoPipe/strmflow/releases/tag/v99.0.0",
                            "body": "release notes",
                            "assets": []
                        })),
                    )
                }
            }),
        )
        .route(
            "/repos/RingoPipe/strmflow/commits/dev",
            get(|| async {
                Json(json!({
                    "sha": "9999999abcdef1234567890abcdef1234567890",
                    "html_url": "https://github.com/RingoPipe/strmflow/commit/9999999",
                    "commit": {
                        "message": "feat: dev commit",
                        "committer": { "date": "2026-04-01T00:00:00Z" }
                    }
                }))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{}", addr)
}

fn build_update_req(
    method: &str,
    uri: &str,
    auth: Option<&str>,
    json_body: Option<&str>,
) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(auth_val) = auth {
        builder = builder.header(header::AUTHORIZATION, auth_val);
    }
    if let Some(body) = json_body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

#[tokio::test]
async fn test_system_update_status_and_check_routes() {
    let tmp = tempfile::TempDir::new().unwrap();
    let gh_ok = spawn_mock_update_github_server(false).await;
    let gh_err = spawn_mock_update_github_server(true).await;

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "update-status-token".into();
    cfg.server.block_private_outbound = false;
    cfg.update.channel = "stable".into();

    let mut state = build_test_api_state(tmp.path(), &cfg);
    state.coord.updater = Arc::new(
        crate::updater::UpdateManager::new()
            .with_github_api_base(gh_ok)
            .with_docker_runtime_override(None)
            .with_in_docker_override(false),
    );
    let auth = Some("Bearer update-status-token");

    // Unauthenticated status and check requests must return 401.
    let (st, _, _) = call_router(
        state.clone(),
        build_update_req("GET", "/api/system/update/status", None, None),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    let (st, _, _) = call_router(
        state.clone(),
        build_update_req("POST", "/api/system/update/check", None, None),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Default status snapshot and ?channel= query trimming.
    let (st, _, body) = call_router(
        state.clone(),
        build_update_req("GET", "/api/system/update/status", auth, None),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let snap_default: crate::updater::UpdateStatusSnapshot = serde_json::from_str(&body).unwrap();
    assert_eq!(snap_default.effective_channel, "stable");
    assert_eq!(
        snap_default.capability,
        crate::updater::UpdateCapability::NativeBinary
    );
    assert!(snap_default.latest.is_none());

    let (st, _, body) = call_router(
        state.clone(),
        build_update_req(
            "GET",
            "/api/system/update/status?channel=%20dev%20",
            auth,
            None,
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let snap_trimmed: crate::updater::UpdateStatusSnapshot = serde_json::from_str(&body).unwrap();
    assert_eq!(snap_trimmed.effective_channel, "dev");

    // POST /check with empty body populates cache and emits SystemUpdate INFO log.
    let (st, _, body) = call_router(
        state.clone(),
        build_update_req("POST", "/api/system/update/check", auth, None),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let snap_checked: crate::updater::UpdateStatusSnapshot = serde_json::from_str(&body).unwrap();
    assert_eq!(snap_checked.effective_channel, "stable");
    assert_eq!(
        snap_checked
            .latest
            .as_ref()
            .map(|l| l.latest_version.as_str()),
        Some("v99.0.0")
    );
    assert!(state.coord.log_ring.lock().iter().any(|ev| {
        ev.level == "INFO" && ev.scope == "SystemUpdate" && ev.message.contains("v99.0.0")
    }));

    let (st, _, body) = call_router(
        state.clone(),
        build_update_req("GET", "/api/system/update/status", auth, None),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let snap_cached: crate::updater::UpdateStatusSnapshot = serde_json::from_str(&body).unwrap();
    assert_eq!(
        snap_cached
            .latest
            .as_ref()
            .map(|l| l.latest_version.as_str()),
        Some("v99.0.0")
    );

    // POST /check with JSON channel override trims whitespace.
    let (st, _, body) = call_router(
        state.clone(),
        build_update_req(
            "POST",
            "/api/system/update/check",
            auth,
            Some(r#"{"channel":"  dev  "}"#),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let snap_dev: crate::updater::UpdateStatusSnapshot = serde_json::from_str(&body).unwrap();
    assert_eq!(snap_dev.effective_channel, "dev");
    assert_eq!(
        snap_dev.latest.as_ref().map(|l| l.latest_version.as_str()),
        Some("dev-9999999")
    );

    // Upstream 500 returns HTTP 500 and records last_error in status snapshot.
    state.coord.updater = Arc::new(
        crate::updater::UpdateManager::new()
            .with_github_api_base(gh_err)
            .with_docker_runtime_override(None)
            .with_in_docker_override(false),
    );
    let (st, _, _) = call_router(
        state.clone(),
        build_update_req("POST", "/api/system/update/check", auth, None),
    )
    .await;
    assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR);

    let (st, _, body) = call_router(
        state.clone(),
        build_update_req("GET", "/api/system/update/status", auth, None),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let snap_err: crate::updater::UpdateStatusSnapshot = serde_json::from_str(&body).unwrap();
    assert!(snap_err
        .last_error
        .as_deref()
        .is_some_and(|e| e.contains("HTTP 500")));

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_system_update_apply_route_guards_forwarding_and_errors() {
    use axum::routing::post;

    let tmp = tempfile::TempDir::new().unwrap();
    let gh_base = spawn_mock_update_github_server(false).await;

    let wt_status = Arc::new(Mutex::new(StatusCode::OK));
    let wt_status_srv = wt_status.clone();
    let wt_app = Router::new().route(
        "/v1/update",
        post(move || {
            let st = *wt_status_srv.lock();
            async move { st }
        }),
    );
    let wt_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let wt_addr = wt_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(wt_listener, wt_app).await;
    });

    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "update-apply-token".into();
    cfg.server.block_private_outbound = false;
    cfg.update.channel = "stable".into();
    cfg.update.watchtower_url = format!("http://{}/v1/update", wt_addr);
    cfg.update.watchtower_token = "wt-api-token".into();

    let mut state = build_test_api_state(tmp.path(), &cfg);
    state.coord.updater = Arc::new(
        crate::updater::UpdateManager::new()
            .with_github_api_base(gh_base.clone())
            .with_docker_runtime_override(None)
            .with_in_docker_override(true),
    );
    let auth = Some("Bearer update-apply-token");

    // Unauthenticated apply request must return 401.
    let (st, _, _) = call_router(
        state.clone(),
        build_update_req("POST", "/api/system/update/apply", None, None),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Active job blocks apply when force_while_busy is false, but succeeds when true.
    let job = state
        .coord
        .begin_job("task_sync", "t-upd", "Update Busy", "sync", "running");
    let (st_busy, _, _) = call_router(
        state.clone(),
        build_update_req(
            "POST",
            "/api/system/update/apply",
            auth,
            Some(r#"{"force_while_busy":false}"#),
        ),
    )
    .await;
    assert_eq!(st_busy, StatusCode::BAD_REQUEST);

    let (st_forced, _, body_forced) = call_router(
        state.clone(),
        build_update_req(
            "POST",
            "/api/system/update/apply",
            auth,
            Some(r#"{"force_while_busy":true,"channel":" stable "}"#),
        ),
    )
    .await;
    drop(job);
    assert_eq!(st_forced, StatusCode::OK);
    let apply_res: crate::updater::UpdateApplyResult = serde_json::from_str(&body_forced).unwrap();
    assert!(apply_res.started);
    assert!(apply_res.will_restart);
    assert_eq!(
        apply_res.capability,
        crate::updater::UpdateCapability::WatchtowerApi
    );
    assert_eq!(apply_res.target_version, "v99.0.0");
    assert!(state.coord.log_ring.lock().iter().any(|ev| {
        ev.level == "SUCCESS" && ev.scope == "SystemUpdate" && ev.message.contains("v99.0.0")
    }));

    // Upstream Watchtower error maps to HTTP 400.
    *wt_status.lock() = StatusCode::BAD_GATEWAY;
    state.coord.updater = Arc::new(
        crate::updater::UpdateManager::new()
            .with_github_api_base(gh_base.clone())
            .with_docker_runtime_override(None)
            .with_in_docker_override(true),
    );
    let (st_wt_err, _, body_wt_err) = call_router(
        state.clone(),
        build_update_req("POST", "/api/system/update/apply", auth, None),
    )
    .await;
    assert_eq!(st_wt_err, StatusCode::BAD_REQUEST);
    assert!(body_wt_err.contains("HTTP 502"));

    // Channel drift returns HTTP 400 when allow_channel_switch is false and forwards when true.
    let runtime = crate::updater::docker::DockerRuntimeInfo {
        container_id: "cid-route-001".into(),
        container_name: "strmflow".into(),
        current_image: "ghcr.io/ringopipe/strmflow:latest".into(),
        current_image_id: "sha256:route0001".into(),
        host_socket_path: "/var/run/docker.sock".into(),
        compose_project: Some("strmflow".into()),
    };
    state.coord.updater = Arc::new(
        crate::updater::UpdateManager::new()
            .with_github_api_base(gh_base)
            .with_docker_runtime_override(Some(runtime))
            .with_docker_socket_path(tmp.path().join("nonexistent-docker.sock").to_string_lossy()),
    );
    let (st_drift, _, body_drift) = call_router(
        state.clone(),
        build_update_req(
            "POST",
            "/api/system/update/apply",
            auth,
            Some(r#"{"channel":"dev","allow_channel_switch":false}"#),
        ),
    )
    .await;
    assert_eq!(st_drift, StatusCode::BAD_REQUEST);
    assert!(body_drift.contains("跨通道更新"));

    let (st_switch, _, body_switch) = call_router(
        state.clone(),
        build_update_req(
            "POST",
            "/api/system/update/apply",
            auth,
            Some(r#"{"channel":"dev","allow_channel_switch":true}"#),
        ),
    )
    .await;
    assert_eq!(
        st_switch,
        StatusCode::BAD_REQUEST,
        "nonexistent docker socket must fail locally without hitting host socket, body={}",
        body_switch
    );
    assert!(
        !body_switch.contains("跨通道更新"),
        "allow_channel_switch=true must bypass drift guard, status={}, body={}",
        st_switch,
        body_switch
    );

    state.coord.shutdown_log_writer().await;
}
