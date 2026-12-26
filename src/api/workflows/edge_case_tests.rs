use super::dto::parse_webhook_payload;
use super::orchestration::prepare_new_workflow;
use crate::api::build_router;
use crate::api::test_support::{build_test_api_state, read_json_body};
use crate::models::{AppConfig, WorkflowDefinition, WorkflowErrorPolicy, WorkflowNode};
use axum::body::{Body, Bytes};
use axum::http::{header, Request, StatusCode};
use chrono::Utc;
use serde_json::json;
use tower::ServiceExt;

fn minimal_workflow(id: &str, token: &str, enabled: bool) -> WorkflowDefinition {
    let now = Utc::now();
    WorkflowDefinition {
        id: id.into(),
        name: "Edge Workflow".into(),
        description: String::new(),
        enabled,
        webhook_token: token.into(),
        nodes: vec![WorkflowNode {
            id: "n-trigger".into(),
            kind: "trigger_webhook".into(),
            label: "Webhook".into(),
            x: 0.0,
            y: 0.0,
            config: json!({}),
            on_error: WorkflowErrorPolicy::Stop,
        }],
        edges: vec![],
        created_at: now,
        updated_at: now,
        last_run_at: None,
        last_status: String::new(),
    }
}

#[test]
fn prepare_new_workflow_trims_id_and_token_and_rejects_unsafe_ids() {
    let mut wf = minimal_workflow("  wf-custom-1  ", "  tok-custom-1  ", true);
    prepare_new_workflow(&mut wf).expect("valid custom workflow");
    assert_eq!(wf.id, "wf-custom-1");
    assert_eq!(wf.webhook_token, "tok-custom-1");

    for bad_id in ["wf/slash", r"wf\back", "wf\x00nul", "wf\nnewline"] {
        let mut bad = minimal_workflow(bad_id, "tok", true);
        let err = prepare_new_workflow(&mut bad).expect_err("unsafe id must fail");
        assert_eq!(err.0, StatusCode::BAD_REQUEST);
    }
}

#[test]
fn parse_webhook_payload_handles_empty_json_plain_and_non_utf8_bytes() {
    assert_eq!(parse_webhook_payload(&Bytes::new()), json!({}));
    assert_eq!(
        parse_webhook_payload(&Bytes::from_static(br#"{"event":"sync"}"#)),
        json!({"event": "sync"})
    );
    assert_eq!(
        parse_webhook_payload(&Bytes::from_static(b"plain text")),
        json!({"raw": "plain text"})
    );
    let invalid_utf8 = parse_webhook_payload(&Bytes::from_static(&[0xff, 0xfe]));
    assert!(invalid_utf8["raw"].is_string());
}

#[tokio::test]
async fn trigger_workflow_webhook_verifies_token_before_enabled_state() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let cfg = AppConfig::default();
    let state = build_test_api_state(tmp.path(), &cfg);
    let wf = minimal_workflow("wf-disabled-auth", "secret-wf-tok", false);
    state.coord.db.upsert_workflow(&wf).await.unwrap();
    let app = build_router(state.clone());

    let wrong_tok = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/workflows/wf-disabled-auth/trigger?token=wrong")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(wrong_tok.status(), StatusCode::FORBIDDEN);
    let wrong_body = read_json_body(wrong_tok).await;
    assert_eq!(wrong_body["error"], "无效的工作流 Webhook Token");

    let valid_tok = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/workflows/wf-disabled-auth/trigger?token=secret-wf-tok")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(valid_tok.status(), StatusCode::FORBIDDEN);
    let valid_body = read_json_body(valid_tok).await;
    assert_eq!(valid_body["error"], "工作流已禁用");

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn workflow_routes_reject_blank_path_ids_with_400() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "test-admin-token".into();
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state.clone());

    let cases = [
        (
            "PUT",
            "/api/workflows/%20",
            Body::from(serde_json::to_string(&minimal_workflow("wf-1", "tok", true)).unwrap()),
        ),
        ("DELETE", "/api/workflows/%20%20", Body::empty()),
        ("POST", "/api/workflows/%20/rotate-token", Body::empty()),
        ("POST", "/api/workflows/%20/run", Body::empty()),
        ("GET", "/api/workflows/%20/runs", Body::empty()),
        (
            "POST",
            "/api/workflows/%20/trigger?token=abc",
            Body::empty(),
        ),
    ];
    for (method, uri, body) in cases {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, "Bearer test-admin-token")
                    .body(body)
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "{} {} must reject blank workflow id",
            method,
            uri
        );
    }

    state.coord.shutdown_log_writer().await;
}
