use super::format_uptime;
use crate::api::build_router;
use crate::api::test_support::build_test_api_state;
use crate::models::AppConfig;
use axum::body::{to_bytes, Body};
use axum::extract::ConnectInfo;
use axum::http::{header, Request, StatusCode};
use serde_json::json;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::time::Duration;
use tower::ServiceExt;

const TEST_TOKEN: &str = "system-edge-token";

fn authed_request(method: &str, uri: &str, body: Option<serde_json::Value>) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {TEST_TOKEN}"));
    match body {
        Some(v) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(v.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

async fn response_json(resp: axum::response::Response) -> serde_json::Value {
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
}

fn test_config() -> AppConfig {
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = TEST_TOKEN.into();
    cfg
}

#[test]
fn test_format_uptime_boundaries() {
    assert_eq!(format_uptime(0), "0秒");
    assert_eq!(format_uptime(59), "59秒");
    assert_eq!(format_uptime(60), "1分 0秒");
    assert_eq!(format_uptime(3_599), "59分 59秒");
    assert_eq!(format_uptime(3_600), "1小时 0分");
    assert_eq!(format_uptime(86_399), "23小时 59分");
    assert_eq!(format_uptime(86_400), "1天 0小时 0分");
    assert_eq!(format_uptime(90_061), "1天 1小时 1分");
}

#[tokio::test]
async fn test_active_jobs_lifecycle_and_missing_job_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let state = build_test_api_state(tmp.path(), &test_config());
    let app = build_router(state.clone());

    // Missing job returns 400 for pause, resume, and cancel.
    for action in ["pause", "resume", "cancel"] {
        let resp = app
            .clone()
            .oneshot(authed_request(
                "POST",
                &format!("/api/jobs/nonexistent/{action}"),
                None,
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "action={action}");
    }

    // Active pausable job transitions through pause -> resume -> cancel.
    let _guard = state
        .coord
        .begin_job("tree_pull", "drv-1", "Movies", "PullTree", "Scanning");
    let resp_list = app
        .clone()
        .oneshot(authed_request("GET", "/api/jobs/active", None))
        .await
        .unwrap();
    assert_eq!(resp_list.status(), StatusCode::OK);
    let jobs = response_json(resp_list).await;
    let job_id = jobs[0]["id"].as_str().unwrap().to_string();

    let resp_pause = app
        .clone()
        .oneshot(authed_request(
            "POST",
            &format!("/api/jobs/{job_id}/pause"),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp_pause.status(), StatusCode::OK);
    assert_eq!(response_json(resp_pause).await["state"], "paused");

    let resp_resume = app
        .clone()
        .oneshot(authed_request(
            "POST",
            &format!("/api/jobs/{job_id}/resume"),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp_resume.status(), StatusCode::OK);
    assert_eq!(response_json(resp_resume).await["state"], "running");

    let resp_cancel = app
        .clone()
        .oneshot(authed_request(
            "POST",
            &format!("/api/jobs/{job_id}/cancel"),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp_cancel.status(), StatusCode::OK);
    assert_eq!(response_json(resp_cancel).await["state"], "cancelling");

    // History endpoint returns an array.
    let resp_hist = app
        .clone()
        .oneshot(authed_request("GET", "/api/history", None))
        .await
        .unwrap();
    assert_eq!(resp_hist.status(), StatusCode::OK);
    assert!(response_json(resp_hist).await.is_array());
}

#[tokio::test]
async fn test_logs_buffer_clear_and_sse_shutdown_stream() {
    let tmp = tempfile::tempdir().unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let mut state = build_test_api_state(tmp.path(), &test_config());
    state.shutdown_rx = shutdown_rx;
    let app = build_router(state.clone());

    state.coord.emit_log("INFO", "EdgeTest", "buffered entry");

    let resp_logs = app
        .clone()
        .oneshot(authed_request("GET", "/api/logs", None))
        .await
        .unwrap();
    assert_eq!(resp_logs.status(), StatusCode::OK);
    let logs = response_json(resp_logs).await;
    assert!(logs
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["message"] == "buffered entry"));

    let resp_clear = app
        .clone()
        .oneshot(authed_request("POST", "/api/logs/clear-mem", None))
        .await
        .unwrap();
    assert_eq!(resp_clear.status(), StatusCode::OK);

    let resp_logs_after = app
        .clone()
        .oneshot(authed_request("GET", "/api/logs", None))
        .await
        .unwrap();
    assert_eq!(
        response_json(resp_logs_after)
            .await
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // Invalid log level returns 400.
    let resp_bad_level = app
        .clone()
        .oneshot(authed_request(
            "PUT",
            "/api/logs/level",
            Some(json!({ "level": "not_a_valid_level===" })),
        ))
        .await
        .unwrap();
    assert_eq!(resp_bad_level.status(), StatusCode::BAD_REQUEST);

    // SSE stream emits live events and terminates cleanly when shutdown_rx flips to true.
    let sse_resp = app
        .clone()
        .oneshot(authed_request("GET", "/api/events", None))
        .await
        .unwrap();
    assert_eq!(sse_resp.status(), StatusCode::OK);

    state.coord.emit_log("INFO", "SseEdge", "hello-sse-stream");

    let mut data_stream = sse_resp.into_body().into_data_stream();
    let first_chunk = tokio::time::timeout(
        Duration::from_secs(5),
        futures::StreamExt::next(&mut data_stream),
    )
    .await
    .expect("SSE stream should yield emitted log event")
    .expect("SSE stream should not end before shutdown")
    .unwrap();
    let chunk_text = String::from_utf8_lossy(&first_chunk);
    assert!(chunk_text.contains("hello-sse-stream"));

    let _ = shutdown_tx.send(true);
    let next_after_shutdown = tokio::time::timeout(
        Duration::from_secs(5),
        futures::StreamExt::next(&mut data_stream),
    )
    .await
    .expect("SSE stream should terminate on shutdown");
    assert!(next_after_shutdown.is_none());
}

#[tokio::test]
async fn test_metrics_ipv4_mapped_v6_loopback_and_unknown_emby_poster() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = test_config();
    cfg.server.metrics_enabled = true;
    cfg.server.metrics_loopback_only = true;
    cfg.server.metrics_token = "scrape-secret".into();
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state.clone());

    // Missing ConnectInfo fails closed when loopback_only is enabled.
    let resp_no_conn = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/metrics")
                .header(header::AUTHORIZATION, "Bearer scrape-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_no_conn.status(), StatusCode::UNAUTHORIZED);

    // IPv4-mapped IPv6 loopback (::ffff:127.0.0.1) is accepted as loopback.
    let mapped_v4_loopback = SocketAddr::new(
        IpAddr::V6(Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0x7f00, 0x0001)),
        41234,
    );
    let mut req_mapped = Request::builder()
        .method("GET")
        .uri("/metrics")
        .header(header::AUTHORIZATION, "Bearer scrape-secret")
        .body(Body::empty())
        .unwrap();
    req_mapped
        .extensions_mut()
        .insert(ConnectInfo(mapped_v4_loopback));
    let resp_mapped = app.clone().oneshot(req_mapped).await.unwrap();
    assert_eq!(resp_mapped.status(), StatusCode::OK);

    // Unknown Emby server_id returns 404 from poster proxy.
    let resp_poster = app
        .clone()
        .oneshot(authed_request(
            "GET",
            "/api/emby/poster/unknown-server/item-1",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp_poster.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn test_updater_rejects_malformed_json_and_invalid_channel() {
    let tmp = tempfile::tempdir().unwrap();
    let state = build_test_api_state(tmp.path(), &test_config());
    let app = build_router(state.clone());

    for (uri, bad_bodies) in [
        (
            "/api/system/update/check",
            vec!["{not-json", r#"{"channel":123}"#, "null"],
        ),
        (
            "/api/system/update/apply",
            vec![
                "{not-json",
                r#"{"channel":123}"#,
                r#"{"force_while_busy":"yes"}"#,
                "null",
            ],
        ),
    ] {
        for raw_body in bad_bodies {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(uri)
                        .header(header::AUTHORIZATION, format!("Bearer {TEST_TOKEN}"))
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(raw_body))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::BAD_REQUEST,
                "uri={uri} body={raw_body}"
            );
            let parsed = response_json(resp).await;
            assert!(parsed["error"].is_string(), "uri={uri} body={raw_body}");
        }
    }

    // Invalid channel names are rejected with 400 across status, check, and apply.
    let bad_status = app
        .clone()
        .oneshot(authed_request(
            "GET",
            "/api/system/update/status?channel=nightly",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(bad_status.status(), StatusCode::BAD_REQUEST);

    for uri in ["/api/system/update/check", "/api/system/update/apply"] {
        let resp = app
            .clone()
            .oneshot(authed_request(
                "POST",
                uri,
                Some(json!({ "channel": "nightly" })),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "uri={uri}");
    }

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_metrics_whitespace_api_token_fails_closed_and_readyz_reflects_coord_shutdown() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "   ".into();
    cfg.server.metrics_enabled = true;
    cfg.server.metrics_loopback_only = false;
    cfg.server.metrics_token.clear();

    let (coord_shutdown_tx, coord_shutdown_rx) = tokio::sync::watch::channel(false);
    let mut state = build_test_api_state(tmp.path(), &cfg);
    state.coord = state.coord.with_shutdown_rx(coord_shutdown_rx);
    let app = build_router(state.clone());

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/metrics")
                .header(header::AUTHORIZATION, "Bearer    ")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // Coordinator-initiated shutdown immediately marks /readyz as 503 draining even if ApiState::shutdown_rx is false.
    let _ = coord_shutdown_tx.send(true);
    let ready_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/readyz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ready_resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response_json(ready_resp).await["status"], "draining");

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_clear_file_logs_returns_503_when_blocking_fs_semaphore_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = test_config();
    cfg.logging.log_save_enabled = false;
    cfg.logging.log_dir = tmp.path().join("logs").to_string_lossy().to_string();

    let mut state = build_test_api_state(tmp.path(), &cfg);
    let closed_sem = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
    closed_sem.close();
    state.blocking_fs_semaphore = closed_sem;
    let app = build_router(state.clone());

    let resp = app
        .oneshot(authed_request("POST", "/api/logs/clear-files", None))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_system_boundary_hardening_metrics_jobs_logs_updater_and_poster() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = test_config();
    cfg.server.metrics_enabled = true;
    cfg.server.metrics_loopback_only = false;
    cfg.server.metrics_token = "scrape-dup-secret".into();
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state.clone());

    // Duplicate Authorization headers on /metrics must fail closed with 401 and no-store.
    let dup_metrics = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/metrics")
                .header(header::AUTHORIZATION, "Bearer scrape-dup-secret")
                .header(header::AUTHORIZATION, "Bearer decoy")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dup_metrics.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        dup_metrics
            .headers()
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );

    // Valid /metrics response also sets Cache-Control: no-store.
    let ok_metrics = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/metrics")
                .header(header::AUTHORIZATION, "Bearer scrape-dup-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_metrics.status(), StatusCode::OK);
    assert_eq!(
        ok_metrics
            .headers()
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );

    // Oversized job ID returns 400.
    let long_id = "j".repeat(129);
    let bad_job = app
        .clone()
        .oneshot(authed_request(
            "POST",
            &format!("/api/jobs/{long_id}/pause"),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(bad_job.status(), StatusCode::BAD_REQUEST);

    // Oversized or control-char log level returns 400.
    let long_level = "info,".repeat(64);
    let bad_level = app
        .clone()
        .oneshot(authed_request(
            "PUT",
            "/api/logs/level",
            Some(json!({ "level": long_level })),
        ))
        .await
        .unwrap();
    assert_eq!(bad_level.status(), StatusCode::BAD_REQUEST);

    // Oversized updater request body returns 413 Payload Too Large.
    let oversized_body = format!(r#"{{"channel":"{}"}}"#, "a".repeat(20 * 1024));
    let too_large = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/system/update/check")
                .header(header::AUTHORIZATION, format!("Bearer {TEST_TOKEN}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(oversized_body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(too_large.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // Oversized or traversal Emby poster path IDs return 400.
    let long_item = "i".repeat(129);
    let bad_poster_len = app
        .clone()
        .oneshot(authed_request(
            "GET",
            &format!("/api/emby/poster/srv-1/{long_item}"),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(bad_poster_len.status(), StatusCode::BAD_REQUEST);

    let bad_poster_traversal = app
        .oneshot(authed_request(
            "GET",
            "/api/emby/poster/srv-1/..%2Fsecret",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(bad_poster_traversal.status(), StatusCode::BAD_REQUEST);

    state.coord.shutdown_log_writer().await;
}
