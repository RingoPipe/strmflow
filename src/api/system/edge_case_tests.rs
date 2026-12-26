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
