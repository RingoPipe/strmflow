use super::*;
use crate::api::config::redact_config;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

#[tokio::test]
async fn test_fresh_install_requires_auth_and_rejects_blank_login() {
    use tower::ServiceExt;

    let (_tmp, _db, app) = build_test_app();

    let cfg_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/config")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cfg_resp.status(), StatusCode::UNAUTHORIZED);

    let blank_login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"username":"","password":""}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(blank_login_resp.status(), StatusCode::UNAUTHORIZED);

    let default_pwd_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"username":"admin","password":"admin123"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(default_pwd_resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn test_auth_login_never_issues_token_on_mismatch_even_when_auth_disabled() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = false;
    cfg.auth.password = hash_password("CorrectHorseBatteryStaple!");
    db.save_config(&cfg).await.unwrap();

    let blank_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"username":"","password":""}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(blank_resp.status(), StatusCode::UNAUTHORIZED);

    let valid_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"admin","password":"CorrectHorseBatteryStaple!"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(valid_resp.status(), StatusCode::OK);
    let set_cookie = valid_resp
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .expect("Set-Cookie header should be present")
        .to_string();
    assert!(set_cookie.contains("strmflow_session="));
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Lax"));
    assert!(set_cookie.contains("Path=/"));
    let body = read_json_body(valid_resp).await;
    assert_eq!(body["ok"], true);
    assert_eq!(body["username"], "admin");
    assert!(body.get("token").is_none());
}

#[tokio::test]
async fn test_auth_guard_middleware_returns_503_on_config_load_error() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    // Even if auth was previously disabled, corrupting config must fail closed with 503.
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = false;
    let token = cfg.auth.api_token.clone();
    db.save_config(&cfg).await.unwrap();

    db.corrupt_kv_for_test("config", "{corrupt-json").unwrap();

    let resp_unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/config")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_unauth.status(), StatusCode::SERVICE_UNAVAILABLE);

    let resp_with_token = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/config")
                .header(header::AUTHORIZATION, format!("Bearer {}", token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_with_token.status(), StatusCode::SERVICE_UNAVAILABLE);

    let login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"username":"admin","password":"any"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    let status_resp = app
        .oneshot(
            Request::builder()
                .uri("/api/auth/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(status_resp.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn test_token_rotation_on_auth_enable_password_and_username_change() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = false;
    cfg.auth.password = hash_password("InitialSecret1!");
    let old_token = cfg.auth.api_token.clone();
    db.save_config(&cfg).await.unwrap();

    // 1. Transition auth.enabled from false -> true via PUT /api/config
    let mut enable_payload = redact_config(cfg.clone());
    enable_payload.auth.enabled = true;
    let put_enable_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_string(&enable_payload).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_enable_resp.status(), StatusCode::OK);

    // Old token must immediately be rejected
    let old_tok_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/config")
                .header(header::AUTHORIZATION, format!("Bearer {}", old_token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(old_tok_resp.status(), StatusCode::UNAUTHORIZED);

    // Re-login to verify session cookie works and api_token was rotated
    let login1 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"admin","password":"InitialSecret1!"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login1.status(), StatusCode::OK);
    let cookie_v1 = login1
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let body1 = read_json_body(login1).await;
    assert!(body1.get("token").is_none());
    let token_v2 = db.load_config().unwrap().auth.api_token;
    assert_ne!(token_v2, old_token);

    // 2. Change password via PUT /api/config -> must rotate token_v2 and invalidate cookie_v1
    let mut pwd_payload = redact_config(db.load_config().unwrap());
    pwd_payload.auth.password = "UpdatedSecret2!".to_string();
    let put_pwd_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::AUTHORIZATION, format!("Bearer {}", token_v2))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_string(&pwd_payload).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_pwd_resp.status(), StatusCode::OK);

    let stale_v2_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/config")
                .header(header::AUTHORIZATION, format!("Bearer {}", token_v2))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(stale_v2_resp.status(), StatusCode::UNAUTHORIZED);

    let stale_cookie_v1 = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/config")
                .header(header::COOKIE, &cookie_v1)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(stale_cookie_v1.status(), StatusCode::UNAUTHORIZED);

    let login2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"admin","password":"UpdatedSecret2!"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login2.status(), StatusCode::OK);
    let cookie_v2 = login2
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let token_v3 = db.load_config().unwrap().auth.api_token;
    assert_ne!(token_v3, token_v2);

    // 3. Change username via PUT /api/config -> must rotate token_v3 and invalidate cookie_v2
    let mut user_payload = redact_config(db.load_config().unwrap());
    user_payload.auth.username = "superadmin".to_string();
    let put_user_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::AUTHORIZATION, format!("Bearer {}", token_v3))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_string(&user_payload).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_user_resp.status(), StatusCode::OK);

    let stale_v3_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/config")
                .header(header::AUTHORIZATION, format!("Bearer {}", token_v3))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(stale_v3_resp.status(), StatusCode::UNAUTHORIZED);

    let stale_cookie_v2 = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/config")
                .header(header::COOKIE, &cookie_v2)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(stale_cookie_v2.status(), StatusCode::UNAUTHORIZED);

    let login3 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"superadmin","password":"UpdatedSecret2!"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login3.status(), StatusCode::OK);
    let cookie_v3 = login3
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let token_v4 = db.load_config().unwrap().auth.api_token;
    assert_ne!(token_v4, token_v3);

    // 4. Unrelated config update preserves token_v4 and cookie_v3
    let mut unrelated_payload = redact_config(db.load_config().unwrap());
    unrelated_payload.google.qps_limit = 6.0;
    let put_unrelated_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config")
                .header(header::AUTHORIZATION, format!("Bearer {}", token_v4))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_string(&unrelated_payload).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_unrelated_resp.status(), StatusCode::OK);

    let still_valid_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/config")
                .header(header::AUTHORIZATION, format!("Bearer {}", token_v4))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(still_valid_resp.status(), StatusCode::OK);

    let still_valid_cookie = app
        .oneshot(
            Request::builder()
                .uri("/api/config")
                .header(header::COOKIE, &cookie_v3)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(still_valid_cookie.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_session_cookie_login_logout_bearer_compat_and_query_token_rejection() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = true;
    cfg.auth.username = "admin".to_string();
    cfg.auth.password = hash_password("TestPass-001!");
    cfg.auth.api_token = "inert-verify-token-001".to_string();
    db.save_config(&cfg).await.unwrap();

    // 1. Unauthenticated /api/overview -> 401
    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/overview")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // 2. Query-string ?token= must be rejected with 401 on protected routes
    for uri in [
        "/api/overview?token=inert-verify-token-001",
        "/api/config?token=inert-verify-token-001",
        "/api/events?token=inert-verify-token-001",
        "/api/fm/raw?medium=local&item_id=test&token=inert-verify-token-001",
        "/api/emby/poster/srv1/item1?token=inert-verify-token-001",
    ] {
        let resp = app
            .clone()
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "query token should be rejected on {}",
            uri
        );
    }

    // 3. Authorization: Bearer <api_token> continues to succeed
    let bearer_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/overview")
                .header(header::AUTHORIZATION, "Bearer inert-verify-token-001")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bearer_resp.status(), StatusCode::OK);

    // 4. POST /api/auth/login sets HttpOnly, SameSite=Lax cookie and omits api_token
    let login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"admin","password":"TestPass-001!"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_resp.status(), StatusCode::OK);
    let set_cookie = login_resp
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .expect("Set-Cookie header expected")
        .to_string();
    assert!(set_cookie.contains("strmflow_session="));
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Lax"));
    assert!(set_cookie.contains("Path=/"));
    assert!(!set_cookie.contains("Secure"));
    let cookie_pair = set_cookie.split(';').next().unwrap().to_string();
    let login_body = read_json_body(login_resp).await;
    assert_eq!(login_body["ok"], true);
    assert_eq!(login_body["username"], "admin");
    assert!(login_body.get("token").is_none());

    // 5. HTTPS / X-Forwarded-Proto / outermost Forwarded hop sets Secure attribute on Set-Cookie
    let https_login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header("x-forwarded-proto", "https, http")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"admin","password":"TestPass-001!"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(https_login_resp.status(), StatusCode::OK);
    let https_cookie = https_login_resp
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap();
    assert!(https_cookie.contains("Secure"));

    // Outermost Forwarded hop controls Secure (inner hop proto=https must NOT set Secure)
    let forwarded_outer_https = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(
                    header::FORWARDED,
                    "for=192.0.2.1;proto=https, for=10.0.0.1;proto=http",
                )
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"admin","password":"TestPass-001!"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(forwarded_outer_https.status(), StatusCode::OK);
    assert!(forwarded_outer_https
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .contains("Secure"));

    let forwarded_outer_http = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(
                    header::FORWARDED,
                    "for=192.0.2.1;proto=http, for=10.0.0.1;proto=https",
                )
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"admin","password":"TestPass-001!"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(forwarded_outer_http.status(), StatusCode::OK);
    assert!(!forwarded_outer_http
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .contains("Secure"));

    // Toggling unimplemented cfg.server.ssl_enabled must NOT set Secure on plain HTTP
    let mut ssl_cfg = db.load_config().unwrap();
    ssl_cfg.server.ssl_enabled = true;
    db.save_config(&ssl_cfg).await.unwrap();
    let plain_http_with_ssl_flag = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"admin","password":"TestPass-001!"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(plain_http_with_ssl_flag.status(), StatusCode::OK);
    assert!(!plain_http_with_ssl_flag
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .contains("Secure"));
    ssl_cfg.server.ssl_enabled = false;
    db.save_config(&ssl_cfg).await.unwrap();

    // 6. Session cookie authenticates /api/overview, /api/events, /api/fm/raw, /api/emby/poster/*
    let overview_cookie = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/overview")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(overview_cookie.status(), StatusCode::OK);

    let events_cookie = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/events")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(events_cookie.status(), StatusCode::OK);

    // /api/fm/raw and /api/emby/poster/* pass auth middleware (not 401)
    let fm_raw_cookie = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/fm/raw?medium=local&item_id=nonexistent")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_ne!(fm_raw_cookie.status(), StatusCode::UNAUTHORIZED);

    let poster_cookie = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/emby/poster/srv1/item1")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_ne!(poster_cookie.status(), StatusCode::UNAUTHORIZED);

    // 7. POST /api/auth/logout clears cookie (Max-Age=0) and invalidates session
    let logout_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/logout")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::ORIGIN, "http://127.0.0.1:8686")
                .header("sec-fetch-site", "same-origin")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(logout_resp.status(), StatusCode::OK);
    let clear_cookie = logout_resp
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .expect("clearing Set-Cookie header expected");
    assert!(clear_cookie.contains("strmflow_session="));
    assert!(clear_cookie.contains("Max-Age=0"));
    assert!(clear_cookie.contains("HttpOnly"));
    assert!(clear_cookie.contains("SameSite=Lax"));

    // Subsequent request with logged-out cookie must be rejected with 401
    let after_logout = app
        .oneshot(
            Request::builder()
                .uri("/api/overview")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(after_logout.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn test_csrf_protection_for_cookie_authenticated_mutations() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = true;
    cfg.auth.password = hash_password("CsrfTestPass-001!");
    cfg.auth.api_token = "csrf-bearer-token-001".to_string();
    db.save_config(&cfg).await.unwrap();

    let login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"admin","password":"CsrfTestPass-001!"}"#,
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

    // Cross-origin POST with cookie -> 403 Forbidden
    let cross_origin_post = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logs/clear-mem")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::ORIGIN, "https://evil.example")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cross_origin_post.status(), StatusCode::FORBIDDEN);

    // Sec-Fetch-Site: cross-site POST with cookie -> 403 Forbidden
    let cross_site_fetch = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logs/clear-mem")
                .header(header::HOST, "127.0.0.1:8686")
                .header("sec-fetch-site", "cross-site")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cross_site_fetch.status(), StatusCode::FORBIDDEN);

    // Cross-origin POST /api/auth/logout with cookie -> 403 Forbidden (session stays intact)
    let cross_origin_logout = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/logout")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::ORIGIN, "https://evil.example")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cross_origin_logout.status(), StatusCode::FORBIDDEN);

    // Missing Sec-Fetch-Site, Origin, and Referer on cookie POST -> 403 Forbidden (fail-closed)
    let missing_origin_headers_post = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logs/clear-mem")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_origin_headers_post.status(), StatusCode::FORBIDDEN);

    // Missing origin headers on cookie POST /api/auth/logout -> 403 Forbidden
    let missing_origin_logout = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/logout")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_origin_logout.status(), StatusCode::FORBIDDEN);

    // Scheme mismatch on Origin when Sec-Fetch-Site is absent -> 403 Forbidden
    let origin_scheme_mismatch_http_to_https = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logs/clear-mem")
                .header(header::HOST, "app.example")
                .header("x-forwarded-proto", "https")
                .header(header::ORIGIN, "http://app.example")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        origin_scheme_mismatch_http_to_https.status(),
        StatusCode::FORBIDDEN
    );

    let origin_scheme_mismatch_https_to_http = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logs/clear-mem")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::ORIGIN, "https://127.0.0.1:8686")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        origin_scheme_mismatch_https_to_http.status(),
        StatusCode::FORBIDDEN
    );

    // Scheme mismatch on Referer when Sec-Fetch-Site and Origin are absent -> 403 Forbidden
    let referer_scheme_mismatch = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logs/clear-mem")
                .header(header::HOST, "app.example")
                .header("x-forwarded-proto", "https")
                .header(header::REFERER, "http://app.example/settings")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(referer_scheme_mismatch.status(), StatusCode::FORBIDDEN);

    // Matching HTTPS scheme on Referer (without Sec-Fetch-Site/Origin) -> 200 OK
    let referer_scheme_match = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logs/clear-mem")
                .header(header::HOST, "app.example")
                .header("x-forwarded-proto", "https")
                .header(header::REFERER, "https://app.example/settings")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(referer_scheme_match.status(), StatusCode::OK);

    // Same-origin POST with cookie -> 200 OK
    let same_origin_post = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logs/clear-mem")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::ORIGIN, "http://127.0.0.1:8686")
                .header("sec-fetch-site", "same-origin")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(same_origin_post.status(), StatusCode::OK);

    // Bearer-authenticated POST is not blocked by cookie CSRF checks (even with no origin headers)
    let bearer_post = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logs/clear-mem")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::AUTHORIZATION, "Bearer csrf-bearer-token-001")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bearer_post.status(), StatusCode::OK);
}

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

    // 1. Unauthenticated caller receives auth_enabled: true without username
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

    // 2. Invalid Bearer token and invalid session cookie still omit username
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

    // 3. Valid Bearer token receives username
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

    // 4. Valid session cookie receives username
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

    // 5. Empty configured api_token fails closed and omits username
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

    // 6. When auth.enabled is false, username is included without credentials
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

#[test]
fn test_login_rate_limiter_per_ip_backoff_and_reset() {
    let mut limiter = LoginRateLimiter::with_limits(LoginRateLimits {
        per_ip_window: Duration::from_secs(300),
        per_ip_max_failures: 3,
        base_lockout_secs: 15,
        max_lockout_secs: 120,
        global_window: Duration::from_secs(60),
        global_max_failures: 50,
        global_lockout_secs: 30,
        max_entries: 16,
        prune_interval: Duration::from_secs(60),
    });
    let base = Instant::now();
    let ip_a = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 10));
    let ip_b = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 11));

    // First two failures do not trigger lockout.
    assert_eq!(limiter.check_throttled(ip_a, base), None);
    limiter.record_failure(ip_a, base);
    assert_eq!(limiter.check_throttled(ip_a, base), None);
    limiter.record_failure(ip_a, base + Duration::from_secs(1));
    assert_eq!(
        limiter.check_throttled(ip_a, base + Duration::from_secs(1)),
        None
    );

    // 3rd failure triggers 15s lockout.
    let t_lock = base + Duration::from_secs(2);
    limiter.record_failure(ip_a, t_lock);
    assert_eq!(limiter.check_throttled(ip_a, t_lock), Some(15));
    assert_eq!(
        limiter.check_throttled(ip_a, t_lock + Duration::from_millis(9_500)),
        Some(6)
    );
    // Other IP is unaffected.
    assert_eq!(limiter.check_throttled(ip_b, t_lock), None);

    // After 15s lockout expires, a 4th failure within the sliding window doubles lockout to 30s.
    let t_after_first = t_lock + Duration::from_secs(15);
    assert_eq!(limiter.check_throttled(ip_a, t_after_first), None);
    limiter.record_failure(ip_a, t_after_first);
    assert_eq!(limiter.check_throttled(ip_a, t_after_first), Some(30));

    // Recording a failure for ip_b, then success for ip_a only clears ip_a.
    limiter.record_failure(ip_b, t_after_first);
    limiter.record_success(ip_a);
    assert_eq!(limiter.check_throttled(ip_a, t_after_first), None);
    assert!(limiter.per_ip.contains_key(&ip_b));
}

#[test]
fn test_login_rate_limiter_global_limit_and_memory_bounds() {
    let mut limiter = LoginRateLimiter::with_limits(LoginRateLimits {
        per_ip_window: Duration::from_secs(30),
        per_ip_max_failures: 5,
        base_lockout_secs: 15,
        max_lockout_secs: 120,
        global_window: Duration::from_secs(60),
        global_max_failures: 4,
        global_lockout_secs: 25,
        max_entries: 3,
        prune_interval: Duration::from_secs(10),
    });
    let base = Instant::now();

    // Distributed failures across 6 distinct IPs must respect max_entries = 3 and trigger global lockout at 4.
    for idx in 1..=6u8 {
        let ip = IpAddr::V4(Ipv4Addr::new(198, 51, 100, idx));
        limiter.record_failure(ip, base + Duration::from_millis(u64::from(idx) * 10));
        assert!(
            limiter.per_ip.len() <= 3,
            "per_ip map exceeded max_entries cap: {}",
            limiter.per_ip.len()
        );
    }

    let unseen_ip = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 99));
    let wait = limiter.check_throttled(unseen_ip, base + Duration::from_secs(1));
    assert!(
        wait.is_some_and(|secs| (24..=25).contains(&secs)),
        "expected global lockout Retry-After near 25s, got {:?}",
        wait
    );

    // Advancing past both per-IP window, global window, and prune interval clears all expired entries.
    let t_expired = base + Duration::from_secs(65);
    assert_eq!(limiter.check_throttled(unseen_ip, t_expired), None);
    assert!(limiter.per_ip.is_empty());
    assert!(limiter.global_failures.is_empty());
}

#[tokio::test]
async fn test_auth_login_rate_limit_429_retry_after_and_ignores_xff() {
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.username = "admin".to_string();
    cfg.auth.password = hash_password("RateLimitSecret-001!");
    cfg.auth.api_token = "rate-limit-token-001".to_string();
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state);

    let peer_a = SocketAddr::from(([203, 0, 113, 10], 40000));
    for attempt in 0..LOGIN_PER_IP_MAX_FAILURES {
        let mut req = Request::builder()
            .method("POST")
            .uri("/api/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            // Spoof a different X-Forwarded-For on every attempt; must be ignored.
            .header("x-forwarded-for", format!("10.0.0.{}", attempt + 1))
            .body(Body::from(r#"{"username":"admin","password":"wrong"}"#))
            .unwrap();
        req.extensions_mut().insert(ConnectInfo(peer_a));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "attempt {} should return 401 before lockout",
            attempt + 1
        );
    }

    // Next attempt from the same peer IP (even with a new X-Forwarded-For) must be rejected with 429 + Retry-After.
    let mut throttled_req = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-forwarded-for", "10.0.0.250")
        .body(Body::from(
            r#"{"username":"admin","password":"RateLimitSecret-001!"}"#,
        ))
        .unwrap();
    throttled_req.extensions_mut().insert(ConnectInfo(peer_a));
    let throttled_resp = app.clone().oneshot(throttled_req).await.unwrap();
    assert_eq!(throttled_resp.status(), StatusCode::TOO_MANY_REQUESTS);
    let retry_after: u64 = throttled_resp
        .headers()
        .get(header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse().ok())
        .expect("429 response must include numeric Retry-After header");
    assert!(retry_after >= 1);

    // A different peer IP is not blocked by peer_a's per-IP lockout.
    let peer_b = SocketAddr::from(([198, 51, 100, 20], 40001));
    let mut other_ip_req = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            r#"{"username":"admin","password":"RateLimitSecret-001!"}"#,
        ))
        .unwrap();
    other_ip_req.extensions_mut().insert(ConnectInfo(peer_b));
    let other_resp = app.clone().oneshot(other_ip_req).await.unwrap();
    assert_eq!(other_resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_auth_login_valid_login_resets_failure_counter() {
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.username = "admin".to_string();
    cfg.auth.password = hash_password("ResetCounterSecret-002!");
    cfg.auth.api_token = "reset-counter-token-002".to_string();
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state);

    let peer = SocketAddr::from(([203, 0, 113, 11], 41000));
    // Fail (max - 1) times -> still allowed to authenticate.
    for _ in 0..(LOGIN_PER_IP_MAX_FAILURES - 1) {
        let mut req = Request::builder()
            .method("POST")
            .uri("/api/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"username":"admin","password":"wrong"}"#))
            .unwrap();
        req.extensions_mut().insert(ConnectInfo(peer));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    // Valid login succeeds and resets the peer's failure counter.
    let mut ok_req = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            r#"{"username":"admin","password":"ResetCounterSecret-002!"}"#,
        ))
        .unwrap();
    ok_req.extensions_mut().insert(ConnectInfo(peer));
    let ok_resp = app.clone().oneshot(ok_req).await.unwrap();
    assert_eq!(ok_resp.status(), StatusCode::OK);
    assert!(ok_resp.headers().contains_key(header::SET_COOKIE));

    // Peer gets a fresh window of failures before hitting 429.
    for attempt in 0..LOGIN_PER_IP_MAX_FAILURES {
        let mut req = Request::builder()
            .method("POST")
            .uri("/api/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"username":"admin","password":"wrong"}"#))
            .unwrap();
        req.extensions_mut().insert(ConnectInfo(peer));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "post-reset failure {} should return 401",
            attempt + 1
        );
    }

    let mut locked_req = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"username":"admin","password":"wrong"}"#))
        .unwrap();
    locked_req.extensions_mut().insert(ConnectInfo(peer));
    let locked_resp = app.clone().oneshot(locked_req).await.unwrap();
    assert_eq!(locked_resp.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(locked_resp.headers().contains_key(header::RETRY_AFTER));
}

#[tokio::test]
async fn test_auth_login_saturated_concurrency_returns_429_without_blocking() {
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.username = "admin".to_string();
    cfg.auth.password = hash_password("SemaphoreSecret-003!");
    cfg.auth.api_token = "semaphore-token-003".to_string();
    let state = build_test_api_state(tmp.path(), &cfg);
    let sem = Arc::clone(&state.login_verify_semaphore);
    let app = build_router(state);

    // Saturate all login verification permits.
    let held_permits = sem
        .acquire_many_owned(LOGIN_VERIFY_CONCURRENCY as u32)
        .await
        .expect("acquire all login_verify_semaphore permits");

    let peer = SocketAddr::from(([203, 0, 113, 12], 42000));
    let mut req = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            r#"{"username":"admin","password":"SemaphoreSecret-003!"}"#,
        ))
        .unwrap();
    req.extensions_mut().insert(ConnectInfo(peer));

    let resp = tokio::time::timeout(Duration::from_secs(2), app.clone().oneshot(req))
        .await
        .expect("saturated login must return 429 immediately without blocking")
        .unwrap();
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        resp.headers()
            .get(header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok()),
        Some("1")
    );

    // Releasing permits allows login to proceed normally.
    drop(held_permits);
    let mut retry_req = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            r#"{"username":"admin","password":"SemaphoreSecret-003!"}"#,
        ))
        .unwrap();
    retry_req.extensions_mut().insert(ConnectInfo(peer));
    let retry_resp = app.oneshot(retry_req).await.unwrap();
    assert_eq!(retry_resp.status(), StatusCode::OK);
}

#[test]
fn test_auth_session_is_expired_unit() {
    let now = Utc::now();
    let session = AuthSession {
        auth_fingerprint: [7u8; 32],
        created_at: now - chrono::Duration::seconds(60),
        expires_at: now + chrono::Duration::seconds(60),
    };
    assert!(!session.is_expired(now));
    assert!(!session.is_expired(now + chrono::Duration::seconds(59)));
    assert!(session.is_expired(now + chrono::Duration::seconds(60)));
    assert!(session.is_expired(now + chrono::Duration::seconds(61)));
}

#[tokio::test]
async fn test_expired_session_cookie_is_rejected_and_removed_on_verification() {
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.username = "admin".to_string();
    cfg.auth.password = hash_password("ExpiredSessPass-001!");
    cfg.auth.api_token = "expired-sess-token-001".to_string();
    let state = build_test_api_state(tmp.path(), &cfg);

    let now = Utc::now();
    let expired_token = "expired-session-token-abc".to_string();
    state.auth_sessions.lock().insert(
        expired_token.clone(),
        AuthSession {
            auth_fingerprint: auth_credentials_fingerprint(&cfg.auth),
            created_at: now - chrono::Duration::seconds(3600),
            expires_at: now - chrono::Duration::seconds(1),
        },
    );
    assert!(state.auth_sessions.lock().contains_key(&expired_token));

    let app = build_router(state.clone());
    let resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/overview")
                .header(
                    header::COOKIE,
                    format!("{}={}", SESSION_COOKIE_NAME, expired_token),
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert!(
        !state.auth_sessions.lock().contains_key(&expired_token),
        "expired session must be evicted from auth_sessions on verification"
    );
}

#[tokio::test]
async fn test_auth_login_evicts_oldest_session_when_exceeding_max_active_sessions() {
    use tower::ServiceExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.username = "admin".to_string();
    cfg.auth.password = hash_password("EvictSessPass-128!");
    cfg.auth.api_token = "evict-sess-token-128".to_string();
    let state = build_test_api_state(tmp.path(), &cfg);

    let fp = auth_credentials_fingerprint(&cfg.auth);
    let now = Utc::now();
    {
        let mut sessions = state.auth_sessions.lock();
        for i in 0..MAX_ACTIVE_SESSIONS {
            let created_at = now - chrono::Duration::seconds((MAX_ACTIVE_SESSIONS - i) as i64 * 10);
            sessions.insert(
                format!("seed-session-{:03}", i),
                AuthSession {
                    auth_fingerprint: fp,
                    created_at,
                    expires_at: now + chrono::Duration::seconds(SESSION_TTL_SECS),
                },
            );
        }
        assert_eq!(sessions.len(), MAX_ACTIVE_SESSIONS);
    }

    let app = build_router(state.clone());
    // Login #129 must evict seed-session-000 (earliest created_at) and keep total == 128.
    let login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"admin","password":"EvictSessPass-128!"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_resp.status(), StatusCode::OK);
    let new_cookie = login_resp
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();

    {
        let sessions = state.auth_sessions.lock();
        assert_eq!(sessions.len(), MAX_ACTIVE_SESSIONS);
        assert!(
            !sessions.contains_key("seed-session-000"),
            "earliest created_at session must be evicted on login #129"
        );
        assert!(
            sessions.contains_key("seed-session-001"),
            "second-oldest session must remain active"
        );
    }

    // Evicted oldest session returns 401
    let oldest_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/overview")
                .header(
                    header::COOKIE,
                    format!("{}=seed-session-000", SESSION_COOKIE_NAME),
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(oldest_resp.status(), StatusCode::UNAUTHORIZED);

    // Remaining older session and newly minted session return 200
    let second_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/overview")
                .header(
                    header::COOKIE,
                    format!("{}=seed-session-001", SESSION_COOKIE_NAME),
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(second_resp.status(), StatusCode::OK);

    let new_resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/overview")
                .header(header::COOKIE, &new_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(new_resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_csrf_put_delete_same_site_null_origin_and_x_forwarded_host() {
    use tower::ServiceExt;

    // Unit checks on validate_csrf_same_origin
    let uri: Uri = "/api/tasks/t1".parse().unwrap();

    let mut same_site_hdrs = HeaderMap::new();
    same_site_hdrs.insert(header::HOST, "app.example".parse().unwrap());
    same_site_hdrs.insert("sec-fetch-site", "same-site".parse().unwrap());
    assert!(!validate_csrf_same_origin(&same_site_hdrs, &uri));

    let mut null_origin_hdrs = HeaderMap::new();
    null_origin_hdrs.insert(header::HOST, "app.example".parse().unwrap());
    null_origin_hdrs.insert(header::ORIGIN, "null".parse().unwrap());
    assert!(!validate_csrf_same_origin(&null_origin_hdrs, &uri));

    let mut xfh_match_hdrs = HeaderMap::new();
    xfh_match_hdrs.insert(header::HOST, "127.0.0.1:8686".parse().unwrap());
    xfh_match_hdrs.insert(
        "x-forwarded-host",
        "proxy.example, internal.local".parse().unwrap(),
    );
    xfh_match_hdrs.insert(header::ORIGIN, "http://proxy.example".parse().unwrap());
    assert!(validate_csrf_same_origin(&xfh_match_hdrs, &uri));

    let mut xfh_mismatch_hdrs = HeaderMap::new();
    xfh_mismatch_hdrs.insert(header::HOST, "127.0.0.1:8686".parse().unwrap());
    xfh_mismatch_hdrs.insert("x-forwarded-host", "proxy.example".parse().unwrap());
    xfh_mismatch_hdrs.insert(header::ORIGIN, "http://127.0.0.1:8686".parse().unwrap());
    assert!(!validate_csrf_same_origin(&xfh_mismatch_hdrs, &uri));

    // HTTP-layer checks across PUT, DELETE, Sec-Fetch-Site: same-site, Origin: null, X-Forwarded-Host
    let (_tmp, db, app) = build_test_app();
    let mut cfg = db.load_config().unwrap();
    cfg.auth.enabled = true;
    cfg.auth.password = hash_password("CsrfExpandedPass-002!");
    cfg.auth.api_token = "csrf-expanded-token-002".to_string();
    db.save_config(&cfg).await.unwrap();

    let login_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"username":"admin","password":"CsrfExpandedPass-002!"}"#,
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

    // Cookie-authenticated PUT: cross-origin rejected with 403
    let cross_origin_put = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/tasks/nonexistent")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::ORIGIN, "https://evil.example")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cross_origin_put.status(), StatusCode::FORBIDDEN);

    // Cookie-authenticated PUT: same-origin passes CSRF guard (reaches extractor/handler, not 403)
    let same_origin_put = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/tasks/nonexistent")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::ORIGIN, "http://127.0.0.1:8686")
                .header("sec-fetch-site", "same-origin")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_ne!(same_origin_put.status(), StatusCode::FORBIDDEN);
    assert_ne!(same_origin_put.status(), StatusCode::UNAUTHORIZED);

    // Cookie-authenticated DELETE: cross-origin rejected with 403
    let cross_origin_delete = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/tasks/nonexistent")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::ORIGIN, "https://evil.example")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cross_origin_delete.status(), StatusCode::FORBIDDEN);

    // Cookie-authenticated DELETE: same-origin succeeds with 200 OK
    let same_origin_delete = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/tasks/nonexistent")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::ORIGIN, "http://127.0.0.1:8686")
                .header("sec-fetch-site", "same-origin")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(same_origin_delete.status(), StatusCode::OK);

    // Sec-Fetch-Site: same-site -> 403 Forbidden
    let same_site_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logs/clear-mem")
                .header(header::HOST, "app.example")
                .header("sec-fetch-site", "same-site")
                .header(header::ORIGIN, "http://sub.app.example")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(same_site_resp.status(), StatusCode::FORBIDDEN);

    // Origin: null -> 403 Forbidden (even with Sec-Fetch-Site: same-origin)
    let null_origin_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logs/clear-mem")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::ORIGIN, "null")
                .header("sec-fetch-site", "same-origin")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(null_origin_resp.status(), StatusCode::FORBIDDEN);

    // Mismatched X-Forwarded-Host -> 403 Forbidden
    let mismatched_xfh_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logs/clear-mem")
                .header(header::HOST, "127.0.0.1:8686")
                .header("x-forwarded-host", "proxy.example")
                .header(header::ORIGIN, "http://127.0.0.1:8686")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(mismatched_xfh_resp.status(), StatusCode::FORBIDDEN);

    // Matching X-Forwarded-Host -> 200 OK
    let matching_xfh_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logs/clear-mem")
                .header(header::HOST, "127.0.0.1:8686")
                .header("x-forwarded-host", "proxy.example")
                .header(header::ORIGIN, "http://proxy.example")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(matching_xfh_resp.status(), StatusCode::OK);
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
