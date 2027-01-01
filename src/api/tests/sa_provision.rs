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

        // Unauthenticated -> 401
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

        // Cookie-authenticated cross-origin -> 403 CSRF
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

        // Authenticated (same-origin cookie) -> reaches handler offline (200 or 400, not 401/403/404)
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

#[tokio::test]
async fn test_http_sa_provision_pool_resolution_and_query_params() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = false;
    db.save_config(&cfg).await.unwrap();
    let sa_with_email = GoogleAccount {
        id: "sa-pool-1".to_string(),
        name: "SA 1".to_string(),
        auth_type: GoogleAuthType::ServiceAccount,
        client_id: String::new(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: "dummy-key".to_string(),
        sa_token_uri: String::new(),
        sa_project_id: String::new(),
        email: "sa1@example.iam.gserviceaccount.com".to_string(),
        oauth_scopes: String::new(),
        qps_limit: Some(5.0),
        enabled: true,
        read_only_lock: true,
        created_at: chrono::Utc::now(),
    };
    let sa_blank_email = GoogleAccount {
        id: "sa-pool-2".to_string(),
        name: "SA 2".to_string(),
        email: "   ".to_string(),
        ..sa_with_email.clone()
    };
    let oauth_acc = GoogleAccount {
        id: "oauth-pool-3".to_string(),
        name: "OAuth 3".to_string(),
        auth_type: GoogleAuthType::OAuth,
        email: "user@example.com".to_string(),
        ..sa_with_email.clone()
    };
    db.upsert_account(&sa_with_email).await.unwrap();
    db.upsert_account(&sa_blank_email).await.unwrap();
    db.upsert_account(&oauth_acc).await.unwrap();
    db.upsert_pool(&AccountPool {
        id: "sa-check-pool".to_string(),
        name: "SA Check Pool".to_string(),
        description: String::new(),
        account_ids: vec![
            "sa-pool-1".to_string(),
            "sa-pool-2".to_string(),
            "oauth-pool-3".to_string(),
            "missing-acc-id".to_string(),
        ],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 4,
        cooldown_base_secs: 60,
        created_at: chrono::Utc::now(),
    })
    .await
    .unwrap();

    let check_with_pool = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/sa-provision/check-drives")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "drive_admin_account_id": "missing-admin",
                        "drive_ids": [],
                        "pool_id": " sa-check-pool ",
                        "candidate_emails": ["manual@example.iam.gserviceaccount.com"]
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(check_with_pool.status(), StatusCode::BAD_REQUEST);

    let gcp_with_project = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(
                    "/api/sa-provision/gcp-projects?account_id=missing-acc&project_id=%20proj-1%20",
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(gcp_with_project.status(), StatusCode::BAD_REQUEST);

    let free_groups_blank_admin = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/sa-provision/free-groups?drive_admin_account_id=%20%20")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(free_groups_blank_admin.status(), StatusCode::OK);

    let free_groups_missing_admin = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/sa-provision/free-groups?drive_admin_account_id=missing-admin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(free_groups_missing_admin.status(), StatusCode::OK);
    assert_eq!(
        read_json_body(free_groups_missing_admin)
            .await
            .as_array()
            .unwrap()
            .len(),
        0
    );
}

#[tokio::test]
async fn test_sa_provision_check_drives_enforces_input_bounds() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let token = db.load_config().unwrap().auth.api_token;

    let too_many_drives: Vec<String> = (0..501).map(|i| format!("td-{}", i)).collect();
    let drives_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/sa-provision/check-drives")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::from(
                    json!({
                        "drive_admin_account_id": "admin-1",
                        "drive_ids": too_many_drives,
                        "pool_id": "",
                        "candidate_emails": []
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(drives_resp.status(), StatusCode::BAD_REQUEST);

    let too_many_emails: Vec<String> = (0..2001)
        .map(|i| format!("sa-{}@demo.iam.gserviceaccount.com", i))
        .collect();
    let emails_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/sa-provision/check-drives")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::from(
                    json!({
                        "drive_admin_account_id": "admin-1",
                        "drive_ids": [],
                        "pool_id": "",
                        "candidate_emails": too_many_emails
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(emails_resp.status(), StatusCode::BAD_REQUEST);
}
