use super::super::{err_resp, ApiState};
use super::cookies::verify_session_cookie;
use super::csrf::{
    effective_request_host, is_state_changing_method, url_matches_request_origin,
    validate_csrf_same_origin,
};
use crate::models::constant_time_eq;
use axum::{
    body::Body,
    extract::State,
    http::{header, Request, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};

fn is_domain_restriction_exempt_path(path: &str) -> bool {
    matches!(path, "/healthz" | "/readyz" | "/metrics")
}

pub(in crate::api) async fn domain_restriction_middleware(
    State(st): State<ApiState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    if is_domain_restriction_exempt_path(req.uri().path()) {
        return next.run(req).await;
    }
    let cfg = match st.coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(
                "Domain restriction middleware failed to load configuration; rejecting request fail-closed: {}",
                err
            );
            return err_resp(StatusCode::SERVICE_UNAVAILABLE, "域名访问限制配置不可用")
                .into_response();
        }
    };
    if !cfg.server.restrict_to_domain {
        return next.run(req).await;
    }
    let host_allowed = effective_request_host(req.headers())
        .is_some_and(|host| url_matches_request_origin(&cfg.server.public_url, host, None));
    if !host_allowed {
        return err_resp(StatusCode::FORBIDDEN, "仅允许通过已配置的公网域名访问").into_response();
    }
    next.run(req).await
}

pub(in crate::api) async fn auth_guard_middleware(
    State(st): State<ApiState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let cfg = match st.coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(
                "Authentication guard failed to load configuration; rejecting request fail-closed: {}",
                err
            );
            return err_resp(StatusCode::SERVICE_UNAVAILABLE, "认证配置不可用").into_response();
        }
    };
    if !cfg.auth.enabled {
        return next.run(req).await;
    }
    if cfg.auth.api_token.is_empty() {
        return err_resp(StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }
    let expected_token = cfg.auth.api_token.as_bytes();
    let header_ok = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(|t| constant_time_eq(t.as_bytes(), expected_token))
        .unwrap_or(false);

    if header_ok {
        return next.run(req).await;
    }

    let cookie_ok = verify_session_cookie(&st, req.headers(), &cfg.auth);
    if cookie_ok {
        if is_state_changing_method(req.method())
            && !validate_csrf_same_origin(req.headers(), req.uri())
        {
            return err_resp(StatusCode::FORBIDDEN, "CSRF validation failed").into_response();
        }
        return next.run(req).await;
    }

    err_resp(StatusCode::UNAUTHORIZED, "Unauthorized").into_response()
}
