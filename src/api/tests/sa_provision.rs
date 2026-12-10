use crate::api::test_support::*;
use crate::models::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use serde_json::json;

#[tokio::test]
async fn test_http_sa_provision_routes_auth_csrf_and_offline_responses() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = true;
    cfg.auth.password = hash_password("SaProvPass-001!");
    cfg.auth.api_token = "sa-prov-token-001".to_string();
    db.save_config(&cfg).await.unwrap();

    let login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"admin","password":"SaProvPass-001!"}"#,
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

    let get_routes = [
        "/api/sa-provision/gcp-projects?account_id=missing-acc",
        "/api/sa-provision/org-groups?account_id=missing-acc",
        "/api/sa-provision/free-groups",
    ];

    for uri in get_routes {
        // Unauthenticated -> 401
        let unauth = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            unauth.status(),
            StatusCode::UNAUTHORIZED,
            "GET {} must reject unauthenticated requests",
            uri
        );

        // Authenticated -> reaches handler offline (200 for free-groups, 400 for missing account)
        let authed = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .header(header::AUTHORIZATION, "Bearer sa-prov-token-001")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        if uri == "/api/sa-provision/free-groups" {
            assert_eq!(authed.status(), StatusCode::OK);
        } else {
            assert_eq!(
                authed.status(),
                StatusCode::BAD_REQUEST,
                "GET {} with nonexistent account should return 400 offline",
                uri
            );
        }
    }

    let post_cases: [(&str, serde_json::Value); 4] = [
        (
            "/api/sa-provision/check-drives",
            json!({
                "drive_admin_account_id": "missing-admin",
                "drive_ids": [],
                "pool_id": "",
                "candidate_emails": []
            }),
        ),
        (
            "/api/sa-provision/run",
            json!({
                "generate_sas": false,
                "gcp_account_id": "missing-gcp",
                "project_id": "",
                "drive_admin_account_id": "missing-admin",
                "drive_ids": []
            }),
        ),
        (
            "/api/sa-provision/revoke",
            json!({
                "drive_admin_account_id": "missing-admin",
                "drive_ids": [],
                "dry_run": true
            }),
        ),
        (
            "/api/sa-provision/cleanup",
            json!({
                "dry_run": true,
                "pool_id": "",
                "account_ids": []
            }),
        ),
    ];

    for (uri, payload) in post_cases {
        let body_str = payload.to_string();

        // 1. Unauthenticated -> 401
        let unauth = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(uri)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body_str.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            unauth.status(),
            StatusCode::UNAUTHORIZED,
            "POST {} must reject unauthenticated requests",
            uri
        );

        // 2. Cookie-authenticated cross-origin -> 403 CSRF
        let csrf_fail = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(uri)
                    .header(header::HOST, "127.0.0.1:8686")
                    .header(header::ORIGIN, "https://evil.example")
                    .header(header::COOKIE, &cookie_pair)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body_str.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            csrf_fail.status(),
            StatusCode::FORBIDDEN,
            "POST {} must enforce CSRF on cookie-authenticated mutations",
            uri
        );

        // 3. Authenticated (same-origin cookie) -> reaches handler offline (200 or 400, not 401/403/404)
        let authed = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(uri)
                    .header(header::HOST, "127.0.0.1:8686")
                    .header(header::ORIGIN, "http://127.0.0.1:8686")
                    .header("sec-fetch-site", "same-origin")
                    .header(header::COOKIE, &cookie_pair)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body_str))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(
            authed.status() == StatusCode::OK || authed.status() == StatusCode::BAD_REQUEST,
            "POST {} authenticated offline call returned unexpected status {}",
            uri,
            authed.status()
        );
    }
}
