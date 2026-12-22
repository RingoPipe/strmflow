use super::super::*;
use crate::api::config::redact_config;
use crate::api::test_support::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};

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

    // Transition auth.enabled from false -> true via PUT /api/config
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

    // Change password via PUT /api/config -> must rotate token_v2 and invalidate cookie_v1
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

    // Change username via PUT /api/config -> must rotate token_v3 and invalidate cookie_v2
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

    // Unrelated config update preserves token_v4 and cookie_v3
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
