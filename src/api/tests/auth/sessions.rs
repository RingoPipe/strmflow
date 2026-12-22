use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};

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

    // Unauthenticated /api/overview -> 401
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

    // Query-string ?token= must be rejected with 401 on protected routes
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

    // Authorization: Bearer <api_token> continues to succeed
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

    // POST /api/auth/login sets HttpOnly, SameSite=Lax cookie and omits api_token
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

    // HTTPS / X-Forwarded-Proto / outermost Forwarded hop sets Secure attribute on Set-Cookie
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

    // Session cookie authenticates /api/overview, /api/events, /api/fm/raw, /api/emby/poster/*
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

    // POST /api/auth/logout clears cookie (Max-Age=0) and invalidates session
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
