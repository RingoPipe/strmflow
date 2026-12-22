use super::super::{err_resp, ApiResult, ApiState};
use super::cookies::{
    auth_credentials_fingerprint, build_session_cookie, extract_session_cookie,
    generate_session_token, is_https_request, verify_session_cookie, AuthSession,
    MAX_ACTIVE_SESSIONS, SESSION_TTL_SECS,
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
        let expected_token = cfg.auth.api_token.as_bytes();
        let header_ok = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .map(|t| constant_time_eq(t.as_bytes(), expected_token))
            .unwrap_or(false);
        header_ok || verify_session_cookie(&st, &headers, &cfg.auth)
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
    if let Some(retry_after) = st
        .login_rate_limiter
        .lock()
        .check_throttled(peer_ip, Instant::now())
    {
        return login_rate_limited_response(retry_after);
    }

    let permit = match Arc::clone(&st.login_verify_semaphore).try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => {
            return login_rate_limited_response(1);
        }
    };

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
        let now = Utc::now();
        let session = AuthSession {
            auth_fingerprint: auth_credentials_fingerprint(&cfg.auth),
            created_at: now,
            expires_at: now + chrono::Duration::seconds(SESSION_TTL_SECS),
        };
        {
            let mut sessions = st.auth_sessions.lock();
            sessions.retain(|_, existing| !existing.is_expired(now));
            if sessions.len() >= MAX_ACTIVE_SESSIONS {
                if let Some(oldest_key) = sessions
                    .iter()
                    .min_by_key(|(_, entry)| entry.created_at)
                    .map(|(k, _)| k.clone())
                {
                    sessions.remove(&oldest_key);
                }
            }
            sessions.insert(session_token.clone(), session);
        }
        let secure = is_https_request(&headers, &uri);
        let mut resp = Json(json!({
            "ok": true,
            "username": cfg.auth.username
        }))
        .into_response();
        resp.headers_mut().append(
            header::SET_COOKIE,
            build_session_cookie(&session_token, SESSION_TTL_SECS, secure),
        );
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
        st.auth_sessions.lock().remove(&token);
    }
    let secure = is_https_request(&headers, &uri);
    let mut resp = Json(json!({ "ok": true })).into_response();
    resp.headers_mut()
        .append(header::SET_COOKIE, build_session_cookie("", 0, secure));
    resp
}
