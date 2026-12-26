use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use serde_json::json;

#[tokio::test]
async fn test_webhook_routes_remain_reachable_without_api_token() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let cfg = db.load_config().unwrap();
    assert!(cfg.auth.enabled);

    // /gd-webhook uses its own X-Goog-Channel-Token secret check, not API Bearer auth.
    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/gd-webhook")
                .header("X-Goog-Channel-Token", &cfg.server.gd_webhook_secret)
                .header("X-Goog-Resource-State", "sync")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_ne!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn test_http_protected_vs_public_routes_and_auth_failure_modes() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let cfg = db.load_config().unwrap();
    let token = cfg.auth.api_token.clone();
    assert!(cfg.auth.enabled);

    // Protected routes reject missing auth, wrong Bearer token, and non-Bearer schemes with 401
    for uri in [
        "/api/config",
        "/api/overview",
        "/api/tasks",
        "/api/drives",
        "/api/workflows",
        "/api/logs",
        "/api/system/status",
    ] {
        let unauth = app
            .clone()
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(
            unauth.status(),
            StatusCode::UNAUTHORIZED,
            "unauthenticated GET {} must return 401",
            uri
        );

        let wrong_bearer = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(uri)
                    .header(header::AUTHORIZATION, "Bearer wrong-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            wrong_bearer.status(),
            StatusCode::UNAUTHORIZED,
            "wrong Bearer token on GET {} must return 401",
            uri
        );

        let malformed_scheme = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(uri)
                    .header(header::AUTHORIZATION, format!("Basic {}", token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            malformed_scheme.status(),
            StatusCode::UNAUTHORIZED,
            "non-Bearer auth scheme on GET {} must return 401",
            uri
        );

        let valid = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(uri)
                    .header(header::AUTHORIZATION, format!("Bearer {}", token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            valid.status(),
            StatusCode::OK,
            "valid Bearer token on GET {} must return 200",
            uri
        );
    }

    // Public routes remain reachable without API Bearer auth
    let status_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/auth/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(status_resp.status(), StatusCode::OK);

    let oauth_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/oauth/callback?code=abc&state=unknown")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(oauth_resp.status(), StatusCode::BAD_REQUEST);

    let emby_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhook/emby")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(emby_resp.status(), StatusCode::FORBIDDEN);

    let gd_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/gd-webhook")
                .header("X-Goog-Channel-Token", "wrong")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(gd_resp.status(), StatusCode::FORBIDDEN);

    // Empty configured api_token with auth enabled must fail closed with 401
    let mut empty_tok_cfg = cfg;
    empty_tok_cfg.auth.api_token.clear();
    db.save_config(&empty_tok_cfg).await.unwrap();
    let empty_tok_resp = app
        .oneshot(
            Request::builder()
                .uri("/api/config")
                .header(header::AUTHORIZATION, "Bearer ")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(empty_tok_resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn test_auth_status_omits_username_for_unauthenticated_callers() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = true;
    cfg.auth.username = "ops-admin-canary".to_string();
    cfg.auth.password = hash_password("StatusCheckPass1!");
    db.save_config(&cfg).await.unwrap();
    let token = cfg.auth.api_token.clone();

    // Unauthenticated caller receives auth_enabled: true without username
    let unauth_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/auth/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth_resp.status(), StatusCode::OK);
    let unauth_body = read_json_body(unauth_resp).await;
    assert_eq!(unauth_body["auth_enabled"], true);
    assert!(
        unauth_body.get("username").is_none(),
        "unauthenticated /api/auth/status must omit username, got: {}",
        unauth_body
    );

    // Invalid Bearer token and invalid session cookie still omit username
    let bad_bearer_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/auth/status")
                .header(header::AUTHORIZATION, "Bearer wrong-token")
                .header(header::COOKIE, "strmflow_session=invalid-session")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_bearer_resp.status(), StatusCode::OK);
    let bad_bearer_body = read_json_body(bad_bearer_resp).await;
    assert_eq!(bad_bearer_body["auth_enabled"], true);
    assert!(bad_bearer_body.get("username").is_none());

    // Valid Bearer token receives username
    let bearer_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/auth/status")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bearer_resp.status(), StatusCode::OK);
    let bearer_body = read_json_body(bearer_resp).await;
    assert_eq!(bearer_body["auth_enabled"], true);
    assert_eq!(bearer_body["username"], "ops-admin-canary");

    // Valid session cookie receives username
    let login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"ops-admin-canary","password":"StatusCheckPass1!"}"#,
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
        .expect("Set-Cookie header expected")
        .split(';')
        .next()
        .unwrap()
        .to_string();

    let cookie_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/auth/status")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cookie_resp.status(), StatusCode::OK);
    let cookie_body = read_json_body(cookie_resp).await;
    assert_eq!(cookie_body["auth_enabled"], true);
    assert_eq!(cookie_body["username"], "ops-admin-canary");

    // Empty configured api_token fails closed and omits username
    let mut empty_tok_cfg = cfg.clone();
    empty_tok_cfg.auth.api_token.clear();
    db.save_config(&empty_tok_cfg).await.unwrap();
    let empty_tok_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/auth/status")
                .header(header::AUTHORIZATION, "Bearer ")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(empty_tok_resp.status(), StatusCode::OK);
    let empty_tok_body = read_json_body(empty_tok_resp).await;
    assert_eq!(empty_tok_body["auth_enabled"], true);
    assert!(empty_tok_body.get("username").is_none());

    // When auth.enabled is false, username is included without credentials
    let mut disabled_cfg = cfg;
    disabled_cfg.auth.enabled = false;
    db.save_config(&disabled_cfg).await.unwrap();
    let disabled_resp = app
        .oneshot(
            Request::builder()
                .uri("/api/auth/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(disabled_resp.status(), StatusCode::OK);
    let disabled_body = read_json_body(disabled_resp).await;
    assert_eq!(disabled_body["auth_enabled"], false);
    assert_eq!(disabled_body["username"], "ops-admin-canary");
}

#[tokio::test]
async fn test_http_query_token_rejected_and_session_cookie_for_browser_routes() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = true;
    cfg.auth.username = "admin".to_string();
    cfg.auth.password = hash_password("QueryCookieTest1!");
    db.save_config(&cfg).await.unwrap();
    let token = cfg.auth.api_token.clone();

    // Query-string ?token=<valid> must be rejected across all protected routes and methods
    for (method, uri) in [
        ("GET", format!("/api/config?token={}", token)),
        ("GET", format!("/api/overview?token={}", token)),
        ("PUT", format!("/api/config?token={}", token)),
        ("POST", format!("/api/tasks?token={}", token)),
        ("GET", format!("/api/events?token={}", token)),
        (
            "GET",
            format!("/api/emby/poster/missing-srv/item1?token={}", token),
        ),
        ("GET", format!("/api/fm/raw?token={}", token)),
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(&uri)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "{} {} must reject query token auth",
            method,
            uri
        );
    }

    // Log in to obtain an HttpOnly session cookie for browser routes
    let login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "username": "admin", "password": "QueryCookieTest1!" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_resp.status(), StatusCode::OK);
    let session_cookie = login_resp
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .expect("login should set HttpOnly session cookie")
        .split(';')
        .next()
        .unwrap()
        .to_string();

    // Browser GET routes authenticate via HttpOnly session cookie and reject invalid cookies
    let events_ok = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/events")
                .header(header::COOKIE, &session_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(events_ok.status(), StatusCode::OK);
    let ctype = events_ok
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    assert!(
        ctype.contains("text/event-stream"),
        "SSE endpoint should return text/event-stream, got {}",
        ctype
    );

    let events_bad = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/events")
                .header(header::COOKIE, "strmflow_session=invalid-session")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(events_bad.status(), StatusCode::UNAUTHORIZED);

    // Poster proxy passes auth middleware with valid session cookie (returns 404 for unknown server)
    let poster_ok = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/emby/poster/missing-srv/item1")
                .header(header::COOKIE, &session_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(poster_ok.status(), StatusCode::NOT_FOUND);

    let poster_bad = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/emby/poster/missing-srv/item1")
                .header(header::COOKIE, "strmflow_session=invalid-session")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(poster_bad.status(), StatusCode::UNAUTHORIZED);

    // /api/fm/raw passes auth middleware with valid session cookie (returns 400 for missing params)
    let fm_raw_ok = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/fm/raw")
                .header(header::COOKIE, &session_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(fm_raw_ok.status(), StatusCode::BAD_REQUEST);

    let fm_raw_bad = app
        .oneshot(
            Request::builder()
                .uri("/api/fm/raw")
                .header(header::COOKIE, "strmflow_session=invalid-session")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(fm_raw_bad.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn test_fallback_router_returns_503_on_post_when_config_load_fails() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    db.corrupt_kv_for_test("config", "{corrupt-json").unwrap();

    // POST routed to fallback_router must fail closed with 503 when load_config() errors.
    let post_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/custom-gd-webhook")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(post_resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // Non-exempt GET request also fails closed with 503 when domain restriction middleware cannot load config.
    let get_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/some-spa-route")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(get_resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    // Exempt probe endpoint /healthz continues to pass even when config load fails.
    let health_resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/healthz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health_resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_fallback_router_static_asset_404_and_cache_control() {
    use tower::ServiceExt;

    let (_tmp, _db, app) = build_test_app();

    // Missing hashed JS chunks and static asset files must return 404 with no-store
    // instead of falling back to 200 OK index.html.
    for uri in ["/assets/FileManagerPanel-stale.js", "/missing.css"] {
        let resp = app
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
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "uri={}", uri);
        assert_eq!(
            resp.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store"),
            "uri={}",
            uri
        );
    }

    // SPA routes and root index.html must never be cached across deployments.
    if EmbeddedUiAssets::get("index.html").is_some() {
        for uri in ["/", "/files"] {
            let resp = app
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
            assert_eq!(resp.status(), StatusCode::OK, "uri={}", uri);
            assert_eq!(
                resp.headers()
                    .get(header::CACHE_CONTROL)
                    .and_then(|v| v.to_str().ok()),
                Some("no-cache, no-store, must-revalidate"),
                "uri={}",
                uri
            );
        }
    }
}

#[tokio::test]
async fn test_domain_restriction_middleware_enforces_host_and_exempts_probes() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.server.public_url = "https://panel.example.com".to_string();
    cfg.server.restrict_to_domain = true;
    cfg.server.metrics_loopback_only = false;
    db.save_config(&cfg).await.unwrap();

    // Direct IP Host is rejected with 403 on both API and UI fallback routes.
    for uri in ["/api/auth/status", "/"] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .header(header::HOST, "192.168.1.50:8686")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN, "uri={}", uri);
    }

    // Missing Host header fails closed with 403.
    let missing_host = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/auth/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_host.status(), StatusCode::FORBIDDEN);

    // Matching Host (case-insensitive, default HTTPS port normalized) succeeds.
    for host in ["panel.example.com", "PANEL.EXAMPLE.COM:443"] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/auth/status")
                    .header(header::HOST, host)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "host={}", host);
    }

    // Matching X-Forwarded-Host takes precedence over internal Host.
    let xfh_ok = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/auth/status")
                .header(header::HOST, "127.0.0.1:8686")
                .header("x-forwarded-host", "panel.example.com, internal-lb")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(xfh_ok.status(), StatusCode::OK);

    // Mismatched X-Forwarded-Host is rejected even when Host matches.
    let xfh_bad = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/auth/status")
                .header(header::HOST, "panel.example.com")
                .header("x-forwarded-host", "evil.example.com")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(xfh_bad.status(), StatusCode::FORBIDDEN);

    // Probe and metrics endpoints remain exempt from domain restriction.
    for uri in ["/healthz", "/readyz"] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .header(header::HOST, "127.0.0.1:8686")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "exempt uri={}", uri);
    }
    let metrics_resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/metrics")
                .header(header::HOST, "127.0.0.1:8686")
                .header(
                    header::AUTHORIZATION,
                    format!("Bearer {}", cfg.auth.api_token),
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(metrics_resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_auth_middleware_rejection_and_api_fallback_boundaries() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "strict-auth-token-123".to_string();
    db.save_config(&cfg).await.unwrap();

    // Wrong Bearer token, malformed Authorization headers, and unknown session cookies return 401.
    for (label, req) in [
        (
            "wrong bearer token",
            Request::builder()
                .method("GET")
                .uri("/api/overview")
                .header(header::AUTHORIZATION, "Bearer wrong-token")
                .body(Body::empty())
                .unwrap(),
        ),
        (
            "non-bearer scheme",
            Request::builder()
                .method("GET")
                .uri("/api/overview")
                .header(header::AUTHORIZATION, "Basic dXNlcjpwYXNz")
                .body(Body::empty())
                .unwrap(),
        ),
        (
            "empty bearer token",
            Request::builder()
                .method("GET")
                .uri("/api/overview")
                .header(header::AUTHORIZATION, "Bearer ")
                .body(Body::empty())
                .unwrap(),
        ),
        (
            "unknown session cookie",
            Request::builder()
                .method("GET")
                .uri("/api/overview")
                .header(header::COOKIE, "strmflow_session=does-not-exist-session")
                .body(Body::empty())
                .unwrap(),
        ),
    ] {
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "case={label}");
    }

    // Unknown /api routes fall through to api_fallback_router with 404 (both unauth and authed).
    for (label, req) in [
        (
            "unauthenticated unknown /api fallback",
            Request::builder()
                .method("GET")
                .uri("/api/does-not-exist-route")
                .body(Body::empty())
                .unwrap(),
        ),
        (
            "authenticated unknown /api fallback",
            Request::builder()
                .method("GET")
                .uri("/api/does-not-exist-route")
                .header(header::AUTHORIZATION, "Bearer strict-auth-token-123")
                .body(Body::empty())
                .unwrap(),
        ),
    ] {
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "case={label}");
    }

    // Malformed JSON body on POST /api/auth/login returns 400 Bad Request.
    let bad_login = app
        .oneshot(build_json_request(
            "POST",
            "/api/auth/login",
            None,
            "{not-valid-json",
        ))
        .await
        .unwrap();
    assert_eq!(bad_login.status(), StatusCode::BAD_REQUEST);
}
