use super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use chrono::Utc;
use serde_json::json;

#[test]
fn test_redact_workflow_node_headers_and_non_object_edge_cases() {
    let now = Utc::now();
    let wf = WorkflowDefinition {
        id: "wf-unit-redact".into(),
        name: "Unit Redact".into(),
        description: String::new(),
        enabled: true,
        webhook_token: "INERT_UNIT_WEBHOOK_TOKEN".into(),
        nodes: vec![
            WorkflowNode {
                id: "n-http".into(),
                kind: "http_request".into(),
                label: "HTTP".into(),
                x: 0.0,
                y: 0.0,
                config: json!({
                    "url": "https://api.example.com/hook",
                    "method": "POST",
                    "headers": {
                        "Authorization": "Bearer inert-secret-marker",
                        "X-Api-Key": "inert-apikey-marker",
                        "Content-Type": "application/json",
                        "X-Custom-Token": 12345
                    }
                }),
                on_error: WorkflowErrorPolicy::Stop,
            },
            WorkflowNode {
                id: "n-non-obj-headers".into(),
                kind: "http_request".into(),
                label: "Malformed Headers".into(),
                x: 100.0,
                y: 0.0,
                config: json!({
                    "url": "https://api.example.com/other",
                    "headers": "not-an-object"
                }),
                on_error: WorkflowErrorPolicy::Stop,
            },
            WorkflowNode {
                id: "n-non-obj-config".into(),
                kind: "trigger_manual".into(),
                label: "Manual".into(),
                x: 200.0,
                y: 0.0,
                config: serde_json::Value::Null,
                on_error: WorkflowErrorPolicy::Stop,
            },
        ],
        edges: vec![],
        created_at: now,
        updated_at: now,
        last_run_at: None,
        last_status: String::new(),
    };

    let redacted = redact_workflow(wf);
    assert!(redacted.webhook_token.is_empty());
    let hdrs = redacted.nodes[0].config["headers"].as_object().unwrap();
    assert_eq!(hdrs.get("Authorization").and_then(|v| v.as_str()), Some(""));
    assert_eq!(hdrs.get("X-Api-Key").and_then(|v| v.as_str()), Some(""));
    assert_eq!(
        hdrs.get("X-Custom-Token").and_then(|v| v.as_str()),
        Some("")
    );
    assert_eq!(
        hdrs.get("Content-Type").and_then(|v| v.as_str()),
        Some("application/json")
    );
    assert_eq!(
        redacted.nodes[1].config["headers"].as_str(),
        Some("not-an-object")
    );
    assert!(redacted.nodes[2].config.is_null());
}

#[test]
fn test_merge_preserved_workflow_node_headers_origin_boundaries() {
    let now = Utc::now();
    let make_wf = |url: &str, headers: serde_json::Value| WorkflowDefinition {
        id: "wf-origin-test".into(),
        name: "Origin Test".into(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![WorkflowNode {
            id: "n-http".into(),
            kind: "http_request".into(),
            label: "HTTP".into(),
            x: 0.0,
            y: 0.0,
            config: json!({ "url": url, "headers": headers }),
            on_error: WorkflowErrorPolicy::Stop,
        }],
        edges: vec![],
        created_at: now,
        updated_at: now,
        last_run_at: None,
        last_status: String::new(),
    };

    let existing = make_wf(
        "https://api.example.com/v1/hook",
        json!({
            "Authorization": "Bearer inert-secret",
            "X-Api-Key": "inert-key",
            "Content-Type": "application/json"
        }),
    );

    // Scheme change (https -> http) must NOT preserve
    let mut scheme_changed = make_wf(
        "http://api.example.com/v1/hook",
        json!({ "Authorization": "", "X-Api-Key": "" }),
    );
    merge_preserved_workflow_node_headers(&mut scheme_changed, &existing);
    assert_eq!(
        scheme_changed.nodes[0].config["headers"]["Authorization"],
        ""
    );
    assert_eq!(scheme_changed.nodes[0].config["headers"]["X-Api-Key"], "");

    // Port change (:443 -> :8443) must NOT preserve
    let mut port_changed = make_wf(
        "https://api.example.com:8443/v1/hook",
        json!({ "Authorization": "", "X-Api-Key": "" }),
    );
    merge_preserved_workflow_node_headers(&mut port_changed, &existing);
    assert_eq!(port_changed.nodes[0].config["headers"]["Authorization"], "");
    assert_eq!(port_changed.nodes[0].config["headers"]["X-Api-Key"], "");

    // Same origin with explicit overwrite keeps the new value and ignores non-string values
    let mut overwritten = make_wf(
        "https://api.example.com:443/v2/hook",
        json!({
            "Authorization": "Bearer new-secret",
            "x-api-key": "",
            "X-Secret-Num": 42
        }),
    );
    merge_preserved_workflow_node_headers(&mut overwritten, &existing);
    assert_eq!(
        overwritten.nodes[0].config["headers"]["Authorization"],
        "Bearer new-secret"
    );
    assert_eq!(
        overwritten.nodes[0].config["headers"]["x-api-key"],
        "inert-key"
    );
    assert_eq!(overwritten.nodes[0].config["headers"]["X-Secret-Num"], 42);
}

#[tokio::test]
async fn test_workflow_http_headers_redaction_and_same_origin_preservation() {
    use axum::body::to_bytes;
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut init_cfg = AppConfig::default();
    init_cfg.auth.enabled = true;
    init_cfg.auth.api_token = "test-admin-token".into();
    let state = build_test_api_state(tmp.path(), &init_cfg);
    let app = build_router(state.clone());

    let auth_marker = "Bearer inert-secret-marker";
    let apikey_marker = "inert-apikey-marker";
    let webhook_token_marker = "INERT_WF_HTTP_TOKEN_MARKER";

    let wf_payload = json!({
        "id": "wf-hdr-sec",
        "name": "HTTP Header Redaction Workflow",
        "description": "",
        "enabled": true,
        "webhook_token": webhook_token_marker,
        "nodes": [
            {
                "id": "n-trigger",
                "kind": "trigger_webhook",
                "label": "Webhook",
                "x": 0.0,
                "y": 0.0,
                "config": {},
                "on_error": "stop"
            },
            {
                "id": "n-http",
                "kind": "http_request",
                "label": "Call API",
                "x": 200.0,
                "y": 0.0,
                "config": {
                    "url": "https://api.example.com/v1/notify",
                    "method": "POST",
                    "headers": {
                        "Authorization": auth_marker,
                        "X-Api-Key": apikey_marker,
                        "Content-Type": "application/json"
                    }
                },
                "on_error": "stop"
            }
        ],
        "edges": [{
            "id": "e1",
            "source": "n-trigger",
            "source_port": "out",
            "target": "n-http"
        }]
    });

    // 1. POST /api/workflows returns one-time webhook_token but redacts sensitive HTTP headers
    let create_req = Request::builder()
        .method("POST")
        .uri("/api/workflows")
        .header("content-type", "application/json")
        .header("authorization", "Bearer test-admin-token")
        .body(Body::from(serde_json::to_vec(&wf_payload).unwrap()))
        .unwrap();
    let create_resp = app.clone().oneshot(create_req).await.unwrap();
    assert_eq!(create_resp.status(), StatusCode::OK);
    let create_body = String::from_utf8(
        to_bytes(create_resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(!create_body.contains(auth_marker));
    assert!(!create_body.contains(apikey_marker));
    let created: WorkflowDefinition = serde_json::from_str(&create_body).unwrap();
    assert_eq!(created.webhook_token, webhook_token_marker);
    assert_eq!(created.nodes[1].config["headers"]["Authorization"], "");
    assert_eq!(created.nodes[1].config["headers"]["X-Api-Key"], "");
    assert_eq!(
        created.nodes[1].config["headers"]["Content-Type"],
        "application/json"
    );

    // Verify persisted workflow in DB still stores full secrets
    let stored_after_create = state
        .coord
        .db
        .get_workflow("wf-hdr-sec")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        stored_after_create.nodes[1].config["headers"]["Authorization"],
        auth_marker
    );
    assert_eq!(
        stored_after_create.nodes[1].config["headers"]["X-Api-Key"],
        apikey_marker
    );

    // 2. GET /api/workflows redacts webhook_token and sensitive HTTP headers while keeping Content-Type
    let list_req = Request::builder()
        .method("GET")
        .uri("/api/workflows")
        .header("authorization", "Bearer test-admin-token")
        .body(Body::empty())
        .unwrap();
    let list_resp = app.clone().oneshot(list_req).await.unwrap();
    assert_eq!(list_resp.status(), StatusCode::OK);
    let list_body = String::from_utf8(
        to_bytes(list_resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(!list_body.contains(auth_marker));
    assert!(!list_body.contains(apikey_marker));
    assert!(!list_body.contains(webhook_token_marker));
    let listed: Vec<WorkflowDefinition> = serde_json::from_str(&list_body).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].nodes[1].config["headers"]["Authorization"], "");
    assert_eq!(listed[0].nodes[1].config["headers"]["X-Api-Key"], "");
    assert_eq!(
        listed[0].nodes[1].config["headers"]["Content-Type"],
        "application/json"
    );

    // 3. PUT /api/workflows/:id on the SAME normalized origin (explicit :443, different path,
    //    mixed-case header keys) preserves blank sensitive headers in DB and redacts response
    let mut same_origin_edit = listed[0].clone();
    same_origin_edit.nodes[1].config = json!({
        "url": "HTTPS://API.EXAMPLE.COM:443/v2/notify?ok=1",
        "method": "POST",
        "headers": {
            "authorization": "",
            "x-api-key": "   ",
            "Content-Type": "application/json"
        }
    });
    let same_upd_req = Request::builder()
        .method("PUT")
        .uri("/api/workflows/wf-hdr-sec")
        .header("content-type", "application/json")
        .header("authorization", "Bearer test-admin-token")
        .body(Body::from(serde_json::to_vec(&same_origin_edit).unwrap()))
        .unwrap();
    let same_upd_resp = app.clone().oneshot(same_upd_req).await.unwrap();
    assert_eq!(same_upd_resp.status(), StatusCode::OK);
    let same_upd_body = String::from_utf8(
        to_bytes(same_upd_resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(!same_upd_body.contains(auth_marker));
    assert!(!same_upd_body.contains(apikey_marker));
    let same_upd_wf: WorkflowDefinition = serde_json::from_str(&same_upd_body).unwrap();
    assert!(same_upd_wf.webhook_token.is_empty());
    assert_eq!(same_upd_wf.nodes[1].config["headers"]["authorization"], "");
    assert_eq!(same_upd_wf.nodes[1].config["headers"]["x-api-key"], "");
    assert_eq!(
        same_upd_wf.nodes[1].config["headers"]["Content-Type"],
        "application/json"
    );

    let stored_same_origin = state
        .coord
        .db
        .get_workflow("wf-hdr-sec")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        stored_same_origin.nodes[1].config["headers"]["authorization"],
        auth_marker
    );
    assert_eq!(
        stored_same_origin.nodes[1].config["headers"]["x-api-key"],
        apikey_marker
    );

    // 4. POST /api/workflows/:id/rotate-token returns new webhook_token while redacting sensitive headers
    let rot_req = Request::builder()
        .method("POST")
        .uri("/api/workflows/wf-hdr-sec/rotate-token")
        .header("authorization", "Bearer test-admin-token")
        .body(Body::empty())
        .unwrap();
    let rot_resp = app.clone().oneshot(rot_req).await.unwrap();
    assert_eq!(rot_resp.status(), StatusCode::OK);
    let rot_body = String::from_utf8(
        to_bytes(rot_resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(!rot_body.contains(auth_marker));
    assert!(!rot_body.contains(apikey_marker));
    let rotated: WorkflowDefinition = serde_json::from_str(&rot_body).unwrap();
    assert!(!rotated.webhook_token.is_empty());
    assert_ne!(rotated.webhook_token, webhook_token_marker);
    assert_eq!(rotated.nodes[1].config["headers"]["authorization"], "");
    assert_eq!(rotated.nodes[1].config["headers"]["x-api-key"], "");
    assert_eq!(
        rotated.nodes[1].config["headers"]["Content-Type"],
        "application/json"
    );

    // 5. PUT /api/workflows/:id with a CHANGED origin (different host) must NOT preserve stored secrets
    let mut cross_origin_edit = rotated.clone();
    cross_origin_edit.webhook_token.clear();
    cross_origin_edit.nodes[1].config = json!({
        "url": "https://attacker.example.net/v2/notify",
        "method": "POST",
        "headers": {
            "Authorization": "",
            "X-Api-Key": "",
            "Content-Type": "application/json"
        }
    });
    let cross_upd_req = Request::builder()
        .method("PUT")
        .uri("/api/workflows/wf-hdr-sec")
        .header("content-type", "application/json")
        .header("authorization", "Bearer test-admin-token")
        .body(Body::from(serde_json::to_vec(&cross_origin_edit).unwrap()))
        .unwrap();
    let cross_upd_resp = app.clone().oneshot(cross_upd_req).await.unwrap();
    assert_eq!(cross_upd_resp.status(), StatusCode::OK);

    let stored_cross_origin = state
        .coord
        .db
        .get_workflow("wf-hdr-sec")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        stored_cross_origin.nodes[1].config["headers"]["Authorization"],
        ""
    );
    assert_eq!(
        stored_cross_origin.nodes[1].config["headers"]["X-Api-Key"],
        ""
    );
    assert_eq!(
        stored_cross_origin.nodes[1].config["headers"]["Content-Type"],
        "application/json"
    );
}

#[tokio::test]
async fn test_workflow_webhook_async_returns_429_when_permits_exhausted() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let cfg = AppConfig::default();
    let state = build_test_api_state(tmp.path(), &cfg);

    let wf = WorkflowDefinition {
        id: "wf-rate-limit-test".into(),
        name: "Rate Limit Test".into(),
        description: String::new(),
        enabled: true,
        webhook_token: "wf-secret-token".into(),
        nodes: vec![],
        edges: vec![],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    state
        .coord
        .db
        .upsert_workflow(&wf)
        .await
        .expect("insert workflow");

    // Exhaust all async workflow webhook permits
    let held_permits = state
        .workflow_webhook_semaphore
        .clone()
        .acquire_many_owned(WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY as u32)
        .await
        .expect("acquire all workflow permits");

    let mut app = build_router(state.clone());
    let req = Request::builder()
        .method("POST")
        .uri("/api/workflows/wf-rate-limit-test/trigger?token=wf-secret-token&async=true")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .expect("build workflow webhook request");
    let resp = tower::Service::call(&mut app, req)
        .await
        .expect("workflow webhook call");
    assert_eq!(
        resp.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "async workflow webhook must return 429 when all permits are busy"
    );

    // Release permits and verify the next async webhook request is accepted
    drop(held_permits);
    let req2 = Request::builder()
        .method("POST")
        .uri("/api/workflows/wf-rate-limit-test/trigger?token=wf-secret-token&async=true")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .expect("build second workflow webhook request");
    let resp2 = tower::Service::call(&mut app, req2)
        .await
        .expect("second workflow webhook call");
    assert_eq!(resp2.status(), StatusCode::OK);
    let body2 = read_json_body(resp2).await;
    assert_eq!(body2["accepted"], true);
    assert_eq!(body2["mode"], "async");
}

#[tokio::test]
async fn test_workflow_webhook_sync_returns_429_when_permits_exhausted_and_restores_permit() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let cfg = AppConfig::default();
    let state = build_test_api_state(tmp.path(), &cfg);
    assert!(
        Arc::ptr_eq(
            &state.workflow_webhook_semaphore,
            &state.coord.workflow_semaphore()
        ),
        "API state must share SyncCoordinator's workflow semaphore"
    );

    let wf = WorkflowDefinition {
        id: "wf-sync-rate-limit-test".into(),
        name: "Sync Rate Limit Test".into(),
        description: String::new(),
        enabled: true,
        webhook_token: "wf-sync-secret".into(),
        nodes: vec![],
        edges: vec![],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    state
        .coord
        .db
        .upsert_workflow(&wf)
        .await
        .expect("insert workflow");

    let held_permits = state
        .coord
        .workflow_semaphore()
        .acquire_many_owned(WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY as u32)
        .await
        .expect("acquire all workflow permits");

    let mut app = build_router(state.clone());
    let req = Request::builder()
        .method("POST")
        .uri("/api/workflows/wf-sync-rate-limit-test/trigger?token=wf-sync-secret")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .expect("build sync workflow webhook request");
    let resp = tower::Service::call(&mut app, req)
        .await
        .expect("sync workflow webhook call");
    assert_eq!(
        resp.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "default sync workflow webhook must return 429 when all permits are busy"
    );

    drop(held_permits);
    let req2 = Request::builder()
        .method("POST")
        .uri("/api/workflows/wf-sync-rate-limit-test/trigger?token=wf-sync-secret")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .expect("build second sync workflow webhook request");
    let resp2 = tower::Service::call(&mut app, req2)
        .await
        .expect("second sync workflow webhook call");
    assert_eq!(resp2.status(), StatusCode::OK);
    let body2 = read_json_body(resp2).await;
    assert_eq!(body2["workflow_id"], "wf-sync-rate-limit-test");
    assert_eq!(
        state.workflow_webhook_semaphore.available_permits(),
        WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
        "sync workflow webhook must release its permit after completion"
    );
}

#[tokio::test]
async fn test_manual_workflow_run_sync_and_async_enforce_semaphore_and_restore_permits() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    let state = build_test_api_state(tmp.path(), &cfg);

    let wf = WorkflowDefinition {
        id: "wf-manual-rate-limit-test".into(),
        name: "Manual Rate Limit Test".into(),
        description: String::new(),
        enabled: true,
        webhook_token: "wf-manual-secret".into(),
        nodes: vec![WorkflowNode {
            id: "n-manual".into(),
            kind: "trigger_manual".into(),
            label: "Manual".into(),
            x: 0.0,
            y: 0.0,
            config: json!({}),
            on_error: WorkflowErrorPolicy::Stop,
        }],
        edges: vec![],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };
    state
        .coord
        .db
        .upsert_workflow(&wf)
        .await
        .expect("insert workflow");

    let mut app = build_router(state.clone());

    let held_permits = state
        .coord
        .workflow_semaphore()
        .acquire_many_owned(WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY as u32)
        .await
        .expect("acquire all workflow permits");

    let sync_busy_req = Request::builder()
        .method("POST")
        .uri("/api/workflows/wf-manual-rate-limit-test/run")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .expect("build sync manual run request");
    let sync_busy_resp = tower::Service::call(&mut app, sync_busy_req)
        .await
        .expect("sync manual run call");
    assert_eq!(
        sync_busy_resp.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "sync manual workflow run must return 429 when all permits are busy"
    );

    let async_busy_req = Request::builder()
        .method("POST")
        .uri("/api/workflows/wf-manual-rate-limit-test/run")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"async":true}"#))
        .expect("build async manual run request");
    let async_busy_resp = tower::Service::call(&mut app, async_busy_req)
        .await
        .expect("async manual run call");
    assert_eq!(
        async_busy_resp.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "async manual workflow run must return 429 when all permits are busy"
    );

    drop(held_permits);

    let sync_ok_req = Request::builder()
        .method("POST")
        .uri("/api/workflows/wf-manual-rate-limit-test/run")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .expect("build sync manual run request after release");
    let sync_ok_resp = tower::Service::call(&mut app, sync_ok_req)
        .await
        .expect("sync manual run call after release");
    assert_eq!(sync_ok_resp.status(), StatusCode::OK);
    let sync_body = read_json_body(sync_ok_resp).await;
    assert_eq!(sync_body["workflow_id"], "wf-manual-rate-limit-test");
    assert_eq!(
        state.workflow_webhook_semaphore.available_permits(),
        WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
        "sync manual workflow run must release its permit after completion"
    );

    let async_ok_req = Request::builder()
        .method("POST")
        .uri("/api/workflows/wf-manual-rate-limit-test/run")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"async":true}"#))
        .expect("build async manual run request after release");
    let async_ok_resp = tower::Service::call(&mut app, async_ok_req)
        .await
        .expect("async manual run call after release");
    assert_eq!(async_ok_resp.status(), StatusCode::OK);
    let async_body = read_json_body(async_ok_resp).await;
    assert_eq!(async_body["status"], "running");

    assert!(
        state
            .coord
            .drain_background_tasks(std::time::Duration::from_secs(5))
            .await,
        "async manual workflow task should finish cleanly"
    );
    assert_eq!(
        state.workflow_webhook_semaphore.available_permits(),
        WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY,
        "async manual workflow run must release its permit after background completion"
    );
}

#[tokio::test]
async fn test_workflow_webhook_token_validation() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let cfg = AppConfig::default();
    let state = build_test_api_state(tmp.path(), &cfg);

    let make_wf = |id: &str, token: &str| WorkflowDefinition {
        id: id.into(),
        name: format!("Webhook Token Test ({id})"),
        description: String::new(),
        enabled: true,
        webhook_token: token.into(),
        nodes: vec![],
        edges: vec![],
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_run_at: None,
        last_status: String::new(),
    };

    for wf in [
        make_wf("wf-tok-normal", "wf-secret-token"),
        make_wf("wf-tok-padded", "  wf-padded-secret \t "),
        make_wf("wf-tok-empty", ""),
        make_wf("wf-tok-ws", "   \t\n  "),
    ] {
        state
            .coord
            .db
            .upsert_workflow(&wf)
            .await
            .expect("insert workflow");
    }

    let mut app = build_router(state.clone());

    async fn send(app: &mut Router, uri: &str, header_tok: Option<&str>) -> StatusCode {
        let mut builder = Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(tok) = header_tok {
            builder = builder.header("x-workflow-token", tok);
        }
        let req = builder
            .body(Body::from("{}"))
            .expect("build workflow webhook request");
        tower::Service::call(app, req)
            .await
            .expect("workflow webhook call")
            .status()
    }

    // 1. Valid token via ?token= query parameter
    assert_eq!(
        send(
            &mut app,
            "/api/workflows/wf-tok-normal/trigger?token=wf-secret-token&async=true",
            None,
        )
        .await,
        StatusCode::OK
    );

    // 2. Valid token via x-workflow-token header
    assert_eq!(
        send(
            &mut app,
            "/api/workflows/wf-tok-normal/trigger?async=true",
            Some("wf-secret-token"),
        )
        .await,
        StatusCode::OK
    );

    // 3. Empty/whitespace ?token= falls back to x-workflow-token header
    assert_eq!(
        send(
            &mut app,
            "/api/workflows/wf-tok-normal/trigger?token=%20%20&async=true",
            Some("wf-secret-token"),
        )
        .await,
        StatusCode::OK
    );

    // 4. Non-empty wrong ?token= takes precedence over valid x-workflow-token header
    assert_eq!(
        send(
            &mut app,
            "/api/workflows/wf-tok-normal/trigger?token=wrong-token-val&async=true",
            Some("wf-secret-token"),
        )
        .await,
        StatusCode::FORBIDDEN
    );

    // 5. Wrong token (same length and different length) via query and header
    assert_eq!(
        send(
            &mut app,
            "/api/workflows/wf-tok-normal/trigger?token=wf-secret-tokeN&async=true",
            None,
        )
        .await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(
            &mut app,
            "/api/workflows/wf-tok-normal/trigger?token=wf-secret&async=true",
            None,
        )
        .await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(
            &mut app,
            "/api/workflows/wf-tok-normal/trigger?async=true",
            Some("wf-secret-tokeN"),
        )
        .await,
        StatusCode::FORBIDDEN
    );

    // 6. Missing / empty token
    assert_eq!(
        send(
            &mut app,
            "/api/workflows/wf-tok-normal/trigger?async=true",
            None,
        )
        .await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(
            &mut app,
            "/api/workflows/wf-tok-normal/trigger?token=&async=true",
            Some(""),
        )
        .await,
        StatusCode::FORBIDDEN
    );

    // 7. Whitespace-padded provided token (query & header) and whitespace-padded stored token
    assert_eq!(
        send(
            &mut app,
            "/api/workflows/wf-tok-normal/trigger?token=%20%20wf-secret-token%20%20&async=true",
            None,
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(
        send(
            &mut app,
            "/api/workflows/wf-tok-normal/trigger?async=true",
            Some("  wf-secret-token  "),
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(
        send(
            &mut app,
            "/api/workflows/wf-tok-padded/trigger?token=%20wf-padded-secret%20&async=true",
            None,
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(
        send(
            &mut app,
            "/api/workflows/wf-tok-padded/trigger?async=true",
            Some("  wf-padded-secret  "),
        )
        .await,
        StatusCode::OK
    );

    // 8. Empty and whitespace-only stored webhook_token must fail closed (403 Forbidden)
    for wf_id in ["wf-tok-empty", "wf-tok-ws"] {
        assert_eq!(
            send(
                &mut app,
                &format!("/api/workflows/{wf_id}/trigger?async=true"),
                None,
            )
            .await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send(
                &mut app,
                &format!("/api/workflows/{wf_id}/trigger?token=&async=true"),
                Some("   "),
            )
            .await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send(
                &mut app,
                &format!("/api/workflows/{wf_id}/trigger?token=any-token&async=true"),
                None,
            )
            .await,
            StatusCode::FORBIDDEN
        );
    }
}

#[tokio::test]
async fn test_async_workflow_webhook_rejects_during_shutdown_and_drains_in_flight() {
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    let mut state = build_test_api_state(tmp.path(), &cfg);
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    state.shutdown_rx = shutdown_rx.clone();
    state.coord = state.coord.with_shutdown_rx(shutdown_rx);

    let now = Utc::now();
    let wf = WorkflowDefinition {
        id: "wf-shutdown-async".into(),
        name: "Shutdown Async Webhook".into(),
        description: String::new(),
        enabled: true,
        webhook_token: "wf-shutdown-secret".into(),
        nodes: vec![
            WorkflowNode {
                id: "n-trig".into(),
                kind: "trigger_webhook".into(),
                label: "Webhook".into(),
                x: 0.0,
                y: 0.0,
                config: json!({}),
                on_error: WorkflowErrorPolicy::Stop,
            },
            WorkflowNode {
                id: "n-delay".into(),
                kind: "delay".into(),
                label: "Delay".into(),
                x: 100.0,
                y: 0.0,
                config: json!({ "seconds": 0.15 }),
                on_error: WorkflowErrorPolicy::Stop,
            },
        ],
        edges: vec![WorkflowEdge {
            id: "e1".into(),
            source: "n-trig".into(),
            source_port: "out".into(),
            target: "n-delay".into(),
        }],
        created_at: now,
        updated_at: now,
        last_run_at: None,
        last_status: String::new(),
    };
    state.coord.db.upsert_workflow(&wf).await.unwrap();

    let app = build_router(state.clone());

    // Before shutdown, async webhook is accepted and tracked.
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/workflows/wf-shutdown-async/trigger?token=wf-shutdown-secret&async=true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    // Broadcast shutdown so subsequent async webhooks return HTTP 503.
    shutdown_tx.send(true).unwrap();
    let resp_503 = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/workflows/wf-shutdown-async/trigger?token=wf-shutdown-secret&async=true")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_503.status(), StatusCode::SERVICE_UNAVAILABLE);

    // In-flight tracked async webhook task drains cleanly on shutdown.
    assert!(
        state
            .coord
            .drain_background_tasks(std::time::Duration::from_secs(2))
            .await,
        "in-flight async workflow webhook task should drain cleanly"
    );
    let runs = state
        .coord
        .db
        .list_workflow_runs("wf-shutdown-async", 10)
        .await
        .unwrap();
    assert!(
        runs.len() <= 1,
        "second request during shutdown must not have executed a workflow run"
    );
}

#[tokio::test]
async fn test_manual_workflow_run_async_executes_in_background() {
    use axum::body::to_bytes;
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    let state = build_test_api_state(tmp.path(), &cfg);
    let now = Utc::now();
    let wf = WorkflowDefinition {
        id: "wf-manual-async".into(),
        name: "Manual Async WF".into(),
        description: String::new(),
        enabled: true,
        webhook_token: "wf-manual-async-secret".into(),
        nodes: vec![WorkflowNode {
            id: "n-manual".into(),
            kind: "trigger_manual".into(),
            label: "Manual".into(),
            x: 0.0,
            y: 0.0,
            config: serde_json::json!({}),
            on_error: WorkflowErrorPolicy::Stop,
        }],
        edges: Vec::new(),
        created_at: now,
        updated_at: now,
        last_run_at: None,
        last_status: String::new(),
    };
    state.coord.db.upsert_workflow(&wf).await.unwrap();
    let app = build_router(state.clone());

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/workflows/wf-manual-async/run")
                .header("content-type", "application/json")
                .body(Body::from(
                    serde_json::to_vec(&serde_json::json!({ "async": true })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let rec: WorkflowRunRecord = serde_json::from_slice(&body).unwrap();
    assert_eq!(rec.status, "running");
    assert!(
        uuid::Uuid::parse_str(&rec.id).is_ok(),
        "returned async run id should be a valid UUID, got {}",
        rec.id
    );

    assert!(
        state
            .coord
            .drain_background_tasks(std::time::Duration::from_secs(3))
            .await,
        "background manual workflow task should finish cleanly"
    );
    let runs_resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/workflows/wf-manual-async/runs")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(runs_resp.status(), StatusCode::OK);
    let runs_body = to_bytes(runs_resp.into_body(), usize::MAX).await.unwrap();
    let runs: Vec<WorkflowRunRecord> = serde_json::from_slice(&runs_body).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].status, "success");
    assert_eq!(
        runs[0].id, rec.id,
        "persisted run ID must match the run ID returned by the async manual trigger"
    );
}

#[tokio::test]
async fn test_manual_workflow_run_async_prevalidation_and_conflict_guards() {
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    let state = build_test_api_state(tmp.path(), &cfg);
    let now = Utc::now();

    // Cyclic DAG persisted directly in DB must be rejected with HTTP 400 before spawning.
    let cyclic_wf = WorkflowDefinition {
        id: "wf-manual-cyclic".into(),
        name: "Cyclic WF".into(),
        description: String::new(),
        enabled: true,
        webhook_token: "wf-cyclic-secret".into(),
        nodes: vec![
            WorkflowNode {
                id: "n-a".into(),
                kind: "trigger_manual".into(),
                label: "Node A".into(),
                x: 0.0,
                y: 0.0,
                config: serde_json::json!({}),
                on_error: WorkflowErrorPolicy::Stop,
            },
            WorkflowNode {
                id: "n-b".into(),
                kind: "delay".into(),
                label: "Node B".into(),
                x: 100.0,
                y: 0.0,
                config: serde_json::json!({ "seconds": 0.05 }),
                on_error: WorkflowErrorPolicy::Stop,
            },
        ],
        edges: vec![
            WorkflowEdge {
                id: "e-ab".into(),
                source: "n-a".into(),
                source_port: "out".into(),
                target: "n-b".into(),
            },
            WorkflowEdge {
                id: "e-ba".into(),
                source: "n-b".into(),
                source_port: "out".into(),
                target: "n-a".into(),
            },
        ],
        created_at: now,
        updated_at: now,
        last_run_at: None,
        last_status: String::new(),
    };
    state.coord.db.upsert_workflow(&cyclic_wf).await.unwrap();

    // Valid slow workflow for duplicate-run 409 and semaphore 429 checks.
    let slow_wf = WorkflowDefinition {
        id: "wf-manual-slow".into(),
        name: "Slow Manual WF".into(),
        description: String::new(),
        enabled: true,
        webhook_token: "wf-slow-secret".into(),
        nodes: vec![
            WorkflowNode {
                id: "n-manual".into(),
                kind: "trigger_manual".into(),
                label: "Manual".into(),
                x: 0.0,
                y: 0.0,
                config: serde_json::json!({}),
                on_error: WorkflowErrorPolicy::Stop,
            },
            WorkflowNode {
                id: "n-delay".into(),
                kind: "delay".into(),
                label: "Delay".into(),
                x: 100.0,
                y: 0.0,
                config: serde_json::json!({ "seconds": 0.2 }),
                on_error: WorkflowErrorPolicy::Stop,
            },
        ],
        edges: vec![WorkflowEdge {
            id: "e1".into(),
            source: "n-manual".into(),
            source_port: "out".into(),
            target: "n-delay".into(),
        }],
        created_at: now,
        updated_at: now,
        last_run_at: None,
        last_status: String::new(),
    };
    state.coord.db.upsert_workflow(&slow_wf).await.unwrap();

    let app = build_router(state.clone());

    // Invalid cyclic DAG returns HTTP 400 and spawns no background task.
    let cyclic_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/workflows/wf-manual-cyclic/run")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"async":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cyclic_resp.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        state.workflow_webhook_semaphore.available_permits(),
        WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY
    );
    assert!(
        state
            .coord
            .try_reserve_workflow_run("wf-manual-cyclic")
            .is_some(),
        "invalid DAG rejection must not retain running lock"
    );

    // Exhausted semaphore returns HTTP 429 and leaves the per-workflow running lock free.
    let held_permits = state
        .workflow_webhook_semaphore
        .clone()
        .acquire_many_owned(WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY as u32)
        .await
        .unwrap();
    let busy_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/workflows/wf-manual-slow/run")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"async":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(busy_resp.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(
        state
            .coord
            .try_reserve_workflow_run("wf-manual-slow")
            .is_some(),
        "429 rejection must leave per-workflow running lock released"
    );
    drop(held_permits);

    // Starting the slow workflow succeeds with 200; immediate duplicate returns 409 without interrupting active run.
    let first_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/workflows/wf-manual-slow/run")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"async":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(first_resp.status(), StatusCode::OK);
    let first_body = read_json_body(first_resp).await;
    let first_run_id = first_body["id"].as_str().unwrap().to_string();

    let dup_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/workflows/wf-manual-slow/run")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"async":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dup_resp.status(), StatusCode::CONFLICT);
    assert_eq!(
        state.workflow_webhook_semaphore.available_permits(),
        WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY - 1,
        "409 conflict must release its own permit while keeping the active run's permit"
    );

    assert!(
        state
            .coord
            .drain_background_tasks(std::time::Duration::from_secs(3))
            .await,
        "active slow manual workflow should finish cleanly"
    );
    assert_eq!(
        state.workflow_webhook_semaphore.available_permits(),
        WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY
    );
    let runs = state
        .coord
        .db
        .list_workflow_runs("wf-manual-slow", 10)
        .await
        .unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].id, first_run_id);
    assert_eq!(runs[0].status, "success");
    assert!(
        state
            .coord
            .try_reserve_workflow_run("wf-manual-slow")
            .is_some(),
        "running lock must be released after background workflow completes"
    );
}

#[tokio::test]
async fn test_manual_workflow_run_async_persists_running_record_before_response() {
    use axum::body::to_bytes;
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    let state = build_test_api_state(tmp.path(), &cfg);
    let now = Utc::now();
    let wf = WorkflowDefinition {
        id: "wf-async-immediate".into(),
        name: "Async Immediate Persist".into(),
        description: String::new(),
        enabled: true,
        webhook_token: "wf-async-immediate-secret".into(),
        nodes: vec![
            WorkflowNode {
                id: "n-manual".into(),
                kind: "trigger_manual".into(),
                label: "Manual".into(),
                x: 0.0,
                y: 0.0,
                config: json!({}),
                on_error: WorkflowErrorPolicy::Stop,
            },
            WorkflowNode {
                id: "n-delay".into(),
                kind: "delay".into(),
                label: "Slow Delay".into(),
                x: 100.0,
                y: 0.0,
                config: json!({ "seconds": 30 }),
                on_error: WorkflowErrorPolicy::Stop,
            },
        ],
        edges: vec![WorkflowEdge {
            id: "e1".into(),
            source: "n-manual".into(),
            source_port: "out".into(),
            target: "n-delay".into(),
        }],
        created_at: now,
        updated_at: now,
        last_run_at: None,
        last_status: String::new(),
    };
    state.coord.db.upsert_workflow(&wf).await.unwrap();
    let app = build_router(state.clone());

    let run_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/workflows/wf-async-immediate/run")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"async":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(run_resp.status(), StatusCode::OK);
    let run_body = to_bytes(run_resp.into_body(), usize::MAX).await.unwrap();
    let started: WorkflowRunRecord = serde_json::from_slice(&run_body).unwrap();
    assert_eq!(started.status, "running");

    // Immediately query GET /api/workflows/:id/runs before the background task completes.
    let list_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/workflows/wf-async-immediate/runs")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_resp.status(), StatusCode::OK);
    let list_body = to_bytes(list_resp.into_body(), usize::MAX).await.unwrap();
    let runs: Vec<WorkflowRunRecord> = serde_json::from_slice(&list_body).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].id, started.id);
    assert_eq!(runs[0].status, "running");

    // Wait until the spawned workflow registers its active job before cancelling,
    // so single-threaded test scheduling cannot miss cancellation and block on the 30s delay.
    let cancel_deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
    while state.coord.cancel_all_active_jobs() == 0 && tokio::time::Instant::now() < cancel_deadline
    {
        let still_running = state
            .coord
            .db
            .list_workflow_runs("wf-async-immediate", 5)
            .await
            .unwrap()
            .iter()
            .any(|r| r.status == "running");
        if !still_running && !state.coord.has_active_work() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(
        state
            .coord
            .drain_background_tasks(std::time::Duration::from_secs(3))
            .await
    );
    state.coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_workflow_update_and_rotate_token_preserve_status_and_reject_deleted() {
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    let state = build_test_api_state(tmp.path(), &cfg);
    let now = Utc::now();
    let initial_last_run = now - chrono::Duration::seconds(5);
    let wf = WorkflowDefinition {
        id: "wf-atomic-meta".into(),
        name: "Atomic Metadata WF".into(),
        description: "v0".into(),
        enabled: true,
        webhook_token: "initial-secret-token".into(),
        nodes: vec![WorkflowNode {
            id: "n-manual".into(),
            kind: "trigger_manual".into(),
            label: "Manual".into(),
            x: 0.0,
            y: 0.0,
            config: json!({}),
            on_error: WorkflowErrorPolicy::Stop,
        }],
        edges: vec![],
        created_at: now,
        updated_at: now,
        last_run_at: Some(initial_last_run),
        last_status: "success: initial".into(),
    };
    state.coord.db.upsert_workflow(&wf).await.unwrap();
    let app = build_router(state.clone());

    // PUT with stale empty last_run_at/last_status must preserve DB status fields.
    let mut stale_payload = wf.clone();
    stale_payload.description = "v1".into();
    stale_payload.webhook_token.clear();
    stale_payload.last_run_at = None;
    stale_payload.last_status.clear();
    let put_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/workflows/wf-atomic-meta")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(&stale_payload).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_resp.status(), StatusCode::OK);
    let saved = state
        .coord
        .db
        .get_workflow("wf-atomic-meta")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(saved.description, "v1");
    assert_eq!(saved.webhook_token, "initial-secret-token");
    assert_eq!(saved.last_run_at, Some(initial_last_run));
    assert_eq!(saved.last_status, "success: initial");

    // Run concurrent finalize_workflow_run, PUT updates, and rotate-token calls.
    let barrier = Arc::new(tokio::sync::Barrier::new(3));
    let app_put = app.clone();
    let b_put = Arc::clone(&barrier);
    let put_wf = stale_payload.clone();
    let h_put = tokio::spawn(async move {
        b_put.wait().await;
        for i in 0..8 {
            let mut body_wf = put_wf.clone();
            body_wf.description = format!("concurrent-{i}");
            let resp = app_put
                .clone()
                .oneshot(
                    Request::builder()
                        .method("PUT")
                        .uri("/api/workflows/wf-atomic-meta")
                        .header("content-type", "application/json")
                        .body(Body::from(serde_json::to_vec(&body_wf).unwrap()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
        }
    });

    let app_rot = app.clone();
    let b_rot = Arc::clone(&barrier);
    let h_rot = tokio::spawn(async move {
        b_rot.wait().await;
        for _ in 0..8 {
            let resp = app_rot
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/workflows/wf-atomic-meta/rotate-token")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
        }
    });

    let db_fin = state.coord.db.clone();
    let b_fin = Arc::clone(&barrier);
    let h_fin = tokio::spawn(async move {
        b_fin.wait().await;
        for i in 0..8 {
            let rec = WorkflowRunRecord {
                id: format!("run-conc-{i}"),
                workflow_id: "wf-atomic-meta".into(),
                workflow_name: "Atomic Metadata WF".into(),
                trigger_source: "ManualRun".into(),
                status: "success".into(),
                started_at: Utc::now(),
                duration_ms: 5,
                node_runs: Vec::new(),
                summary: format!("run-{i}"),
            };
            assert!(db_fin
                .finalize_workflow_run(&rec, Utc::now(), &format!("success: run-{i}"))
                .await
                .unwrap());
        }
    });

    h_put.await.unwrap();
    h_rot.await.unwrap();
    h_fin.await.unwrap();

    let after = state
        .coord
        .db
        .get_workflow("wf-atomic-meta")
        .await
        .unwrap()
        .unwrap();
    assert!(after.last_run_at.is_some());
    assert!(after.last_status.starts_with("success: run-"));
    assert!(!after.webhook_token.trim().is_empty());
    assert_ne!(after.webhook_token, "initial-secret-token");

    // Deleting the workflow must prevent PUT and rotate-token from resurrecting it.
    let del_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/workflows/wf-atomic-meta")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);

    let put_deleted = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/workflows/wf-atomic-meta")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(&stale_payload).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_deleted.status(), StatusCode::NOT_FOUND);

    let rot_deleted = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/workflows/wf-atomic-meta/rotate-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rot_deleted.status(), StatusCode::NOT_FOUND);
    assert!(state
        .coord
        .db
        .get_workflow("wf-atomic-meta")
        .await
        .unwrap()
        .is_none());

    state.coord.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_delete_workflow_cancels_active_run_and_leaves_zero_orphaned_runs() {
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    let state = build_test_api_state(tmp.path(), &cfg);
    let now = Utc::now();
    let wf = WorkflowDefinition {
        id: "wf-delete-active".into(),
        name: "Delete Active WF".into(),
        description: String::new(),
        enabled: true,
        webhook_token: "wf-delete-active-secret".into(),
        nodes: vec![
            WorkflowNode {
                id: "n-manual".into(),
                kind: "trigger_manual".into(),
                label: "Manual".into(),
                x: 0.0,
                y: 0.0,
                config: json!({}),
                on_error: WorkflowErrorPolicy::Stop,
            },
            WorkflowNode {
                id: "n-delay".into(),
                kind: "delay".into(),
                label: "Long Delay".into(),
                x: 100.0,
                y: 0.0,
                config: json!({ "seconds": 60 }),
                on_error: WorkflowErrorPolicy::Stop,
            },
        ],
        edges: vec![WorkflowEdge {
            id: "e1".into(),
            source: "n-manual".into(),
            source_port: "out".into(),
            target: "n-delay".into(),
        }],
        created_at: now,
        updated_at: now,
        last_run_at: None,
        last_status: String::new(),
    };
    state.coord.db.upsert_workflow(&wf).await.unwrap();
    let app = build_router(state.clone());

    let run_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/workflows/wf-delete-active/run")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"async":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(run_resp.status(), StatusCode::OK);

    // Wait until the workflow registers its active job before deleting it.
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        while state
            .coord
            .find_active_job_id("workflow", "wf-delete-active")
            .is_none()
        {
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        }
    })
    .await
    .expect("active workflow job should be registered");

    let del_resp = app
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/workflows/wf-delete-active")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);

    assert!(
        state
            .coord
            .drain_background_tasks(std::time::Duration::from_secs(3))
            .await,
        "deleting an active workflow must cancel its in-flight job promptly"
    );
    assert!(state
        .coord
        .db
        .get_workflow("wf-delete-active")
        .await
        .unwrap()
        .is_none());
    assert!(
        state
            .coord
            .db
            .list_workflow_runs("wf-delete-active", 10)
            .await
            .unwrap()
            .is_empty(),
        "deleting an active workflow must leave zero orphaned workflow_runs rows"
    );

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_async_manual_run_finalizes_prepersisted_row_on_startup_error() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    let state = build_test_api_state(tmp.path(), &cfg);

    let now = Utc::now();
    let wf = WorkflowDefinition {
        id: "wf-async-startup-err".into(),
        name: "Async Startup Err".into(),
        description: String::new(),
        enabled: true,
        webhook_token: "tok-startup-err".into(),
        nodes: vec![WorkflowNode {
            id: "n-manual".into(),
            kind: "trigger_manual".into(),
            label: "Manual".into(),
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
    };
    state.coord.db.upsert_workflow(&wf).await.unwrap();

    // Register a conflicting active job so try_begin_unique_job fails inside the spawned task.
    let _blocking_job = state.coord.begin_job(
        "workflow",
        "wf-async-startup-err",
        "Async Startup Err",
        "工作流执行",
        "simulated collision",
    );

    let app = build_router(state.clone());
    let run_resp = tower::ServiceExt::oneshot(
        app,
        Request::builder()
            .method("POST")
            .uri("/api/workflows/wf-async-startup-err/run")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"async":true}"#))
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(run_resp.status(), StatusCode::OK);
    let body = read_json_body(run_resp).await;
    let run_id = body["id"].as_str().expect("run id").to_string();

    assert!(
        state
            .coord
            .drain_background_tasks(std::time::Duration::from_secs(3))
            .await,
        "background workflow task should finish promptly"
    );

    let runs = state
        .coord
        .db
        .list_workflow_runs("wf-async-startup-err", 10)
        .await
        .unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].id, run_id);
    assert_eq!(
        runs[0].status, "failed",
        "pre-persisted running row must be finalized as failed instead of lingering as running"
    );
    assert!(runs[0].summary.contains("后台启动失败"));

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_workflow_create_defaults_disabled_webhook_raw_payload_and_runs_list() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = false;
    db.save_config(&cfg).await.unwrap();

    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/workflows")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "id": "   ",
                        "name": "   ",
                        "description": "",
                        "enabled": false,
                        "webhook_token": "   ",
                        "nodes": [
                            {
                                "id": "n-trigger",
                                "kind": "trigger_webhook",
                                "label": "Webhook",
                                "x": 0.0,
                                "y": 0.0,
                                "config": {},
                                "on_error": "stop"
                            }
                        ],
                        "edges": []
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::OK);
    let created = read_json_body(create_resp).await;
    let wf_id = created["id"].as_str().unwrap().to_string();
    assert!(
        wf_id.starts_with("wf-"),
        "expected generated wf- id, got {}",
        wf_id
    );
    assert_eq!(created["name"], "未命名工作流");
    let token = created["webhook_token"].as_str().unwrap().to_string();
    assert!(!token.is_empty());

    let invalid_dag_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/workflows")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "id": "",
                        "name": "Cycle DAG",
                        "description": "",
                        "enabled": true,
                        "webhook_token": "",
                        "nodes": [
                            { "id": "a", "kind": "trigger_webhook", "label": "A", "x": 0.0, "y": 0.0, "config": {}, "on_error": "stop" },
                            { "id": "b", "kind": "trigger_webhook", "label": "B", "x": 100.0, "y": 0.0, "config": {}, "on_error": "stop" }
                        ],
                        "edges": [
                            { "id": "e1", "source": "a", "source_port": "out", "target": "b" },
                            { "id": "e2", "source": "b", "source_port": "out", "target": "a" }
                        ]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(invalid_dag_resp.status(), StatusCode::BAD_REQUEST);

    let missing_trigger = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/workflows/no-such-wf/trigger?token=any")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_trigger.status(), StatusCode::NOT_FOUND);

    let disabled_trigger = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/workflows/{}/trigger?token={}", wf_id, token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(disabled_trigger.status(), StatusCode::FORBIDDEN);

    let mut wf = db.get_workflow(&wf_id).await.unwrap().unwrap();
    wf.enabled = true;
    db.upsert_workflow(&wf).await.unwrap();

    for body in [
        Body::empty(),
        Body::from("plain-text-not-json"),
        Body::from(r#"{"k":"v"}"#),
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/workflows/{}/trigger?token={}", wf_id, token))
                    .body(body)
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    let runs_resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/workflows/{}/runs", wf_id))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(runs_resp.status(), StatusCode::OK);
    let runs = read_json_body(runs_resp).await;
    assert_eq!(runs.as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn test_manual_workflow_run_rejects_excessive_entry_node_ids() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let now = Utc::now();
    db.upsert_workflow(&WorkflowDefinition {
        id: "wf-bounds".into(),
        name: "Bounds WF".into(),
        description: String::new(),
        enabled: true,
        webhook_token: "tok-bounds".into(),
        nodes: vec![WorkflowNode {
            id: "n-manual".into(),
            kind: "trigger_manual".into(),
            label: "Manual".into(),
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
    })
    .await
    .unwrap();

    let token = db.load_config().unwrap().auth.api_token;
    let too_many_entries: Vec<String> = (0..257).map(|i| format!("n-{}", i)).collect();
    let resp = app
        .oneshot(build_json_request(
            "POST",
            "/api/workflows/wf-bounds/run",
            Some(&token),
            json!({ "entry_node_ids": too_many_entries }).to_string(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}
