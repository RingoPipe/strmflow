use super::super::{err_resp, ApiState};
use super::cookies::{verify_bearer_token, verify_session_cookie};
use super::csrf::{
    effective_request_host, is_state_changing_method, url_matches_request_origin,
    validate_csrf_same_origin,
};
use axum::{
    body::Body,
    extract::State,
    http::{Request, StatusCode},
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
    if verify_bearer_token(req.headers(), &cfg.auth.api_token) {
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

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::api::auth::cookies::{auth_credentials_fingerprint, AuthSession};
    use crate::api::build_router;
    use crate::api::test_support::build_test_api_state;
    use crate::models::AppConfig;
    use axum::http::header;
    use chrono::Utc;
    use tower::ServiceExt;

    #[test]
    fn domain_restriction_exempt_paths_are_exact() {
        assert!(is_domain_restriction_exempt_path("/healthz"));
        assert!(is_domain_restriction_exempt_path("/readyz"));
        assert!(is_domain_restriction_exempt_path("/metrics"));
        assert!(!is_domain_restriction_exempt_path("/healthz/extra"));
        assert!(!is_domain_restriction_exempt_path("/api/pools"));
    }

    #[tokio::test]
    async fn domain_restriction_rejects_missing_host_and_allows_forwarded_host() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.server.restrict_to_domain = true;
        cfg.server.public_url = "https://panel.example.com".into();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state.clone());

        // Missing Host and X-Forwarded-Host must fail closed with 403.
        let no_host = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/auth/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(no_host.status(), StatusCode::FORBIDDEN);

        // Matching X-Forwarded-Host overrides mismatched internal Host.
        let forwarded_ok = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/auth/status")
                    .header(header::HOST, "127.0.0.1:8686")
                    .header("x-forwarded-host", "panel.example.com, internal-proxy")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(forwarded_ok.status(), StatusCode::OK);

        // Empty/invalid public_url with restrict_to_domain enabled must fail closed.
        state
            .coord
            .db
            .update_config(|live| {
                live.server.public_url = String::new();
                Ok(())
            })
            .await
            .unwrap();
        let invalid_public = app
            .oneshot(
                Request::builder()
                    .uri("/api/auth/status")
                    .header(header::HOST, "panel.example.com")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(invalid_public.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn auth_guard_fails_closed_on_empty_token_and_enforces_patch_csrf() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.username = "admin".into();
        cfg.auth.api_token = String::new();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state.clone());

        // Auth enabled with empty api_token fails closed even with Authorization header.
        let empty_token_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/pools")
                    .header(header::AUTHORIZATION, "Bearer ")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(empty_token_resp.status(), StatusCode::UNAUTHORIZED);

        // Configure valid token and session, then verify PATCH requires CSRF for cookie auth.
        state
            .coord
            .db
            .update_config(|live| {
                live.auth.api_token = "guard-token".into();
                Ok(())
            })
            .await
            .unwrap();
        let live_cfg = state.coord.db.load_config().unwrap();
        let now = Utc::now();
        state.auth_sessions.lock().insert(
            "guard-sess".into(),
            AuthSession {
                auth_fingerprint: auth_credentials_fingerprint(&live_cfg.auth),
                created_at: now,
                expires_at: now + chrono::Duration::seconds(300),
            },
        );

        let patch_no_csrf = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PATCH")
                    .uri("/api/pools")
                    .header(header::COOKIE, "strmflow_session=guard-sess")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(patch_no_csrf.status(), StatusCode::FORBIDDEN);

        // Non-Bearer scheme is rejected with 401.
        let basic_auth = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/pools")
                    .header(header::AUTHORIZATION, "Basic dXNlcjpwYXNz")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(basic_auth.status(), StatusCode::UNAUTHORIZED);

        // Duplicate Authorization headers fail closed with 401 even if one matches.
        let dup_auth = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/pools")
                    .header(header::AUTHORIZATION, "Bearer guard-token")
                    .header(header::AUTHORIZATION, "Bearer extra")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(dup_auth.status(), StatusCode::UNAUTHORIZED);

        // Custom non-safe HTTP method with cookie auth and missing CSRF fails closed with 403.
        let custom_method = app
            .oneshot(
                Request::builder()
                    .method(axum::http::Method::from_bytes(b"MKCOL").unwrap())
                    .uri("/api/pools")
                    .header(header::COOKIE, "strmflow_session=guard-sess")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(custom_method.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn domain_restriction_exempts_healthz_and_rejects_duplicate_host() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.server.restrict_to_domain = true;
        cfg.server.public_url = "https://panel.example.com".into();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state);

        // Exempt health probe succeeds without a Host header.
        let health = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/healthz")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(health.status(), StatusCode::OK);

        // Duplicate Host headers fail closed with 403.
        let dup_host = app
            .oneshot(
                Request::builder()
                    .uri("/api/auth/status")
                    .header(header::HOST, "panel.example.com")
                    .header(header::HOST, "evil.example.com")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(dup_host.status(), StatusCode::FORBIDDEN);
    }
}
