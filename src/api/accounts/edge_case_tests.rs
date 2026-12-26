use crate::api::build_router;
use crate::api::test_support::{build_test_api_state, read_json_body};
use crate::models::{AppConfig, GoogleAccount, GoogleAuthType};
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use chrono::Utc;
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn account_routes_reject_blank_path_ids_and_shutdown_cleanup() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "test-admin-token".into();
    let mut state = build_test_api_state(tmp.path(), &cfg);
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    state.shutdown_rx = shutdown_rx;
    let app = build_router(state.clone());

    let blank_id_cases = [
        ("DELETE", "/api/accounts/%20%20", Body::empty()),
        ("POST", "/api/accounts/%20/discover-drives", Body::empty()),
        ("POST", "/api/accounts/%20/reset-health", Body::empty()),
        (
            "POST",
            "/api/accounts/%20/drive-roles",
            Body::from(
                json!({
                    "admin_account_id": "admin-1",
                    "drive_ids": ["td-1"],
                    "role": "reader"
                })
                .to_string(),
            ),
        ),
    ];
    for (method, uri, body) in blank_id_cases {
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
            "{} {} must reject blank account id",
            method,
            uri
        );
    }

    shutdown_tx.send(true).unwrap();
    let cleanup_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/accounts/cleanup-invalid")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer test-admin-token")
                .body(Body::from(
                    json!({
                        "account_ids": ["acc-1"],
                        "mode": "delete_accounts"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cleanup_resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    state.coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn upsert_account_rejects_auth_type_switch_without_required_credentials() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "test-admin-token".into();
    let state = build_test_api_state(tmp.path(), &cfg);
    // Point token endpoint at an unused loopback port so OAuth email lookup fails fast locally.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let unused_addr = listener.local_addr().unwrap();
    drop(listener);
    state
        .coord
        .gdrive
        .set_test_token_uri_override(format!("http://{}/token", unused_addr));
    state.coord.gdrive.set_test_retry_backoff_ms(1);
    state
        .coord
        .db
        .upsert_account(&GoogleAccount {
            id: "acc-oauth-1".into(),
            name: "OAuth One".into(),
            email: "user@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid-1".into(),
            client_secret: "csec-1".into(),
            refresh_token: "rt-1".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(5.0),
            enabled: true,
            read_only_lock: true,
            created_at: Utc::now(),
        })
        .await
        .unwrap();
    let app = build_router(state.clone());

    let switch_to_sa = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/accounts")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer test-admin-token")
                .body(Body::from(
                    json!({
                        "id": "acc-oauth-1",
                        "name": "Switched SA",
                        "auth_type": "service_account",
                        "sa_private_key": "   "
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(switch_to_sa.status(), StatusCode::BAD_REQUEST);

    let non_positive_qps = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/accounts")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer test-admin-token")
                .body(Body::from(
                    json!({
                        "id": "acc-oauth-1",
                        "name": "Updated OAuth",
                        "qps_limit": -5.0
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(non_positive_qps.status(), StatusCode::OK);
    let body = read_json_body(non_positive_qps).await;
    assert!(body["qps_limit"].is_null());
    assert_eq!(body["client_secret"], "");
    assert_eq!(body["refresh_token"], "");

    state.coord.shutdown_log_writer().await;
}
