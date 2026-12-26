use super::super::{err_resp, ApiResult, ApiState};
use super::cookies::{
    auth_credentials_fingerprint, build_session_cookie, extract_session_cookie,
    generate_session_token, is_https_request, verify_bearer_token, verify_session_cookie,
    AuthSession, MAX_ACTIVE_SESSIONS, SESSION_TTL_SECS,
};
use super::csrf::validate_csrf_same_origin;
use super::rate_limit::{login_rate_limited_response, normalize_peer_ip};
use crate::models::{constant_time_eq, normalize_brand_icon, verify_password};
use axum::{
    extract::{ConnectInfo, State},
    http::{header, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    Json,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::time::Instant;

const MAX_LOGIN_USERNAME_LEN: usize = 256;
const MAX_LOGIN_PASSWORD_LEN: usize = 1024;

#[derive(Deserialize)]
pub(super) struct LoginReq {
    username: String,
    password: String,
}

pub(super) async fn auth_status(
    State(st): State<ApiState>,
    headers: HeaderMap,
) -> ApiResult<serde_json::Value> {
    let cfg = st.coord.db.load_config().map_err(|err| {
        tracing::error!("Failed to load configuration in auth_status: {}", err);
        err_resp(StatusCode::SERVICE_UNAVAILABLE, "认证配置不可用")
    })?;
    let include_username = if !cfg.auth.enabled {
        true
    } else if cfg.auth.api_token.is_empty() {
        false
    } else {
        verify_bearer_token(&headers, &cfg.auth.api_token)
            || verify_session_cookie(&st, &headers, &cfg.auth)
    };
    let brand_icon = normalize_brand_icon(&cfg.server.brand_icon);
    if include_username {
        Ok(Json(json!({
            "auth_enabled": cfg.auth.enabled,
            "username": cfg.auth.username,
            "brand_icon": brand_icon
        })))
    } else {
        Ok(Json(json!({
            "auth_enabled": cfg.auth.enabled,
            "brand_icon": brand_icon
        })))
    }
}

pub(super) async fn auth_login(
    State(st): State<ApiState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    uri: Uri,
    Json(req): Json<LoginReq>,
) -> Response {
    let peer_ip = normalize_peer_ip(connect_info);
    let retry_after = st
        .login_rate_limiter
        .lock()
        .check_throttled(peer_ip, Instant::now());
    if let Some(retry_after) = retry_after {
        return login_rate_limited_response(retry_after);
    }

    let Ok(permit) = Arc::clone(&st.login_verify_semaphore).try_acquire_owned() else {
        return login_rate_limited_response(1);
    };

    if req.username.len() > MAX_LOGIN_USERNAME_LEN || req.password.len() > MAX_LOGIN_PASSWORD_LEN {
        st.login_rate_limiter
            .lock()
            .record_failure(peer_ip, Instant::now());
        return err_resp(StatusCode::UNAUTHORIZED, "用户名或密码错误").into_response();
    }

    let cfg = match st.coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!("Failed to load configuration in auth_login: {}", err);
            return err_resp(StatusCode::SERVICE_UNAVAILABLE, "认证配置不可用").into_response();
        }
    };

    let username_ok = !req.username.is_empty()
        && !cfg.auth.username.is_empty()
        && constant_time_eq(req.username.as_bytes(), cfg.auth.username.as_bytes());
    let candidate_password = req.password;
    let stored_password = cfg.auth.password.clone();
    let password_ok = match tokio::task::spawn_blocking(move || {
        let _permit = permit;
        verify_password(&candidate_password, &stored_password)
    })
    .await
    {
        Ok(ok) => ok,
        Err(err) => {
            tracing::error!("Password verification task failed in auth_login: {}", err);
            return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "身份验证失败").into_response();
        }
    };

    if username_ok && password_ok && !cfg.auth.api_token.is_empty() {
        st.login_rate_limiter.lock().record_success(peer_ip);
        let session_token = generate_session_token();
        let secure = is_https_request(&headers, &uri);
        let set_cookie = build_session_cookie(&session_token, SESSION_TTL_SECS, secure);
        let now = Utc::now();
        let session = AuthSession {
            auth_fingerprint: auth_credentials_fingerprint(&cfg.auth),
            created_at: now,
            expires_at: now + chrono::Duration::seconds(SESSION_TTL_SECS),
        };
        let previous_token = extract_session_cookie(&headers).map(str::to_string);
        {
            let mut sessions = st.auth_sessions.lock();
            if let Some(prev) = previous_token.as_deref() {
                sessions.remove(prev);
            }
            sessions.retain(|_, existing| !existing.is_expired(now));
            while sessions.len() >= MAX_ACTIVE_SESSIONS {
                let Some(oldest_key) = sessions
                    .iter()
                    .min_by(|(k1, v1), (k2, v2)| {
                        v1.created_at.cmp(&v2.created_at).then_with(|| k1.cmp(k2))
                    })
                    .map(|(k, _)| k.clone())
                else {
                    break;
                };
                sessions.remove(&oldest_key);
            }
            sessions.insert(session_token, session);
        }
        let mut resp = Json(json!({
            "ok": true,
            "username": cfg.auth.username
        }))
        .into_response();
        resp.headers_mut().append(header::SET_COOKIE, set_cookie);
        resp
    } else {
        st.login_rate_limiter
            .lock()
            .record_failure(peer_ip, Instant::now());
        err_resp(StatusCode::UNAUTHORIZED, "用户名或密码错误").into_response()
    }
}

pub(super) async fn auth_logout(
    State(st): State<ApiState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if let Some(token) = extract_session_cookie(&headers) {
        if !validate_csrf_same_origin(&headers, &uri) {
            return err_resp(StatusCode::FORBIDDEN, "CSRF validation failed").into_response();
        }
        st.auth_sessions.lock().remove(token);
    }
    let secure = is_https_request(&headers, &uri);
    let mut resp = Json(json!({ "ok": true })).into_response();
    resp.headers_mut()
        .append(header::SET_COOKIE, build_session_cookie("", 0, secure));
    resp
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::api::build_router;
    use crate::api::test_support::{build_test_api_state, read_json_body};
    use crate::models::{hash_password, AppConfig};
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    #[tokio::test]
    async fn auth_status_handles_empty_api_token_and_cookie_auth() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.username = "admin".into();
        cfg.auth.api_token = String::new();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state.clone());

        // Enabled auth with empty api_token must omit username.
        let resp = app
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
        assert_eq!(resp.status(), StatusCode::OK);
        let body = read_json_body(resp).await;
        assert_eq!(body["auth_enabled"], true);
        assert!(body.get("username").is_none());

        // Configure a valid api_token and verify session cookie reveals username.
        state
            .coord
            .db
            .update_config(|live| {
                live.auth.api_token = "tok-valid".into();
                Ok(())
            })
            .await
            .unwrap();
        let live_cfg = state.coord.db.load_config().unwrap();
        let now = Utc::now();
        state.auth_sessions.lock().insert(
            "valid-status-sess".into(),
            AuthSession {
                auth_fingerprint: auth_credentials_fingerprint(&live_cfg.auth),
                created_at: now,
                expires_at: now + chrono::Duration::seconds(300),
            },
        );
        let cookie_resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/auth/status")
                    .header(header::COOKIE, "strmflow_session=valid-status-sess")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(cookie_resp.status(), StatusCode::OK);
        let cookie_body = read_json_body(cookie_resp).await;
        assert_eq!(cookie_body["username"], "admin");
    }

    #[tokio::test]
    async fn auth_login_rejects_empty_api_token_and_sets_secure_cookie_over_https() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.username = "admin".into();
        cfg.auth.password = hash_password("pass12345");
        cfg.auth.api_token = String::new();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state.clone());

        // Empty api_token must reject login even with matching username and password.
        let denied = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({ "username": "admin", "password": "pass12345" }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
        assert!(state.auth_sessions.lock().is_empty());

        // Enable api_token and verify HTTPS forwarded proto produces Secure cookie.
        state
            .coord
            .db
            .update_config(|live| {
                live.auth.api_token = "tok-live".into();
                Ok(())
            })
            .await
            .unwrap();
        let ok_https = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header("x-forwarded-proto", "https")
                    .body(Body::from(
                        json!({ "username": "admin", "password": "pass12345" }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ok_https.status(), StatusCode::OK);
        let set_cookie = ok_https
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .expect("Set-Cookie header");
        assert!(set_cookie.contains("; Secure"));
    }

    #[tokio::test]
    async fn auth_logout_enforces_csrf_only_when_session_cookie_present() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let cfg = AppConfig::default();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state.clone());

        // Without a session cookie, logout clears the cookie without CSRF headers.
        let no_cookie = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/logout")
                    .header("x-forwarded-proto", "https")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(no_cookie.status(), StatusCode::OK);
        let cleared = no_cookie
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap();
        assert!(cleared.contains("Max-Age=0"));
        assert!(cleared.contains("; Secure"));

        // With a session cookie and missing CSRF headers, logout returns 403 and preserves session.
        let now = Utc::now();
        state.auth_sessions.lock().insert(
            "logout-sess".into(),
            AuthSession {
                auth_fingerprint: [1u8; 32],
                created_at: now,
                expires_at: now + chrono::Duration::seconds(300),
            },
        );
        let blocked = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/logout")
                    .header(header::COOKIE, "strmflow_session=logout-sess")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(blocked.status(), StatusCode::FORBIDDEN);
        assert!(state.auth_sessions.lock().contains_key("logout-sess"));

        // With valid same-origin Sec-Fetch-Site, logout removes the session.
        let allowed = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/logout")
                    .header(header::COOKIE, "strmflow_session=logout-sess")
                    .header("sec-fetch-site", "same-origin")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(allowed.status(), StatusCode::OK);
        assert!(!state.auth_sessions.lock().contains_key("logout-sess"));
    }

    #[tokio::test]
    async fn auth_status_rejects_duplicate_authorization_headers() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.username = "admin".into();
        cfg.auth.api_token = "tok-dup-check".into();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state);

        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/auth/status")
                    .header(header::AUTHORIZATION, "Bearer tok-dup-check")
                    .header(header::AUTHORIZATION, "Bearer other")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = read_json_body(resp).await;
        assert_eq!(body["auth_enabled"], true);
        assert!(body.get("username").is_none());
    }

    #[tokio::test]
    async fn auth_login_trims_over_capacity_sessions_deterministically() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.username = "admin".into();
        cfg.auth.password = hash_password("pass-cap-test");
        cfg.auth.api_token = "tok-cap".into();
        let state = build_test_api_state(tmp.path(), &cfg);

        // Seed MAX_ACTIVE_SESSIONS + 2 active sessions sharing the same created_at timestamp.
        let now = Utc::now();
        let fp = auth_credentials_fingerprint(&cfg.auth);
        {
            let mut sessions = state.auth_sessions.lock();
            for idx in 0..(MAX_ACTIVE_SESSIONS + 2) {
                sessions.insert(
                    format!("tied-sess-{idx:03}"),
                    AuthSession {
                        auth_fingerprint: fp,
                        created_at: now,
                        expires_at: now + chrono::Duration::seconds(300),
                    },
                );
            }
        }

        let app = build_router(state.clone());
        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({ "username": "admin", "password": "pass-cap-test" }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let sessions = state.auth_sessions.lock();
        assert_eq!(sessions.len(), MAX_ACTIVE_SESSIONS);
        assert!(!sessions.contains_key("tied-sess-000"));
        assert!(!sessions.contains_key("tied-sess-001"));
        assert!(!sessions.contains_key("tied-sess-002"));
        assert!(sessions.contains_key("tied-sess-003"));
    }

    #[tokio::test]
    async fn auth_login_rejects_oversized_credentials_rotates_session_and_sets_no_store() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.username = "admin".into();
        cfg.auth.password = hash_password("RotatePass-123");
        cfg.auth.api_token = "tok-rotate".into();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state.clone());

        // Oversized password is rejected before PBKDF2 work and returns Cache-Control: no-store.
        let huge_pwd = "a".repeat(MAX_LOGIN_PASSWORD_LEN + 1);
        let oversized = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({ "username": "admin", "password": huge_pwd }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(oversized.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            oversized
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );

        // Seed an existing session and re-login with it; the old token must be rotated out.
        let now = Utc::now();
        state.auth_sessions.lock().insert(
            "old-sess-token".into(),
            AuthSession {
                auth_fingerprint: auth_credentials_fingerprint(&cfg.auth),
                created_at: now,
                expires_at: now + chrono::Duration::seconds(300),
            },
        );
        let relogin = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::COOKIE, "strmflow_session=old-sess-token")
                    .body(Body::from(
                        json!({ "username": "admin", "password": "RotatePass-123" }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(relogin.status(), StatusCode::OK);
        assert_eq!(
            relogin
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        {
            let sessions = state.auth_sessions.lock();
            assert!(!sessions.contains_key("old-sess-token"));
            assert_eq!(sessions.len(), 1);
        }

        // Auth status endpoint also sets Cache-Control: no-store.
        let status_resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/auth/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(status_resp.status(), StatusCode::OK);
        assert_eq!(
            status_resp
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
    }
}
