use super::test_support::{build_test_api_state, build_test_app, read_json_body};
use super::{
    build_router, build_static_asset_response, is_api_namespace_path, is_static_asset_path,
    normalize_static_asset_path, service_err, services, static_asset_cache_control,
    static_asset_content_type, webhook_status, GENERIC_SERVICE_INTERNAL_ERR_MSG,
    UI_CONTENT_SECURITY_POLICY,
};
use crate::models::AppConfig;
use axum::body::Body;
use axum::http::{header, HeaderMap, Request, StatusCode};
use tower::ServiceExt;

fn assert_baseline_security_headers(headers: &HeaderMap, context: &str) {
    assert_eq!(
        headers
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("nosniff"),
        "missing X-Content-Type-Options on {context}"
    );
    assert_eq!(
        headers
            .get(header::REFERRER_POLICY)
            .and_then(|v| v.to_str().ok()),
        Some("strict-origin-when-cross-origin"),
        "missing Referrer-Policy on {context}"
    );
    assert_eq!(
        headers
            .get(header::X_FRAME_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("DENY"),
        "missing X-Frame-Options on {context}"
    );
    assert_eq!(
        headers
            .get("permissions-policy")
            .and_then(|v| v.to_str().ok()),
        Some("camera=(), microphone=(), geolocation=()"),
        "missing Permissions-Policy on {context}"
    );
}

#[test]
fn normalize_static_asset_path_accepts_valid_and_rejects_traversal_or_encoded_separators() {
    assert_eq!(normalize_static_asset_path("/"), Ok(String::new()));
    assert_eq!(
        normalize_static_asset_path("/files"),
        Ok("files".to_string())
    );
    assert_eq!(
        normalize_static_asset_path("/files/"),
        Ok("files/".to_string())
    );
    assert_eq!(
        normalize_static_asset_path("/assets/app-1234.js"),
        Ok("assets/app-1234.js".to_string())
    );

    for bad in [
        "/../etc/passwd",
        "/assets/../index.html",
        "/./index.html",
        "/%2e%2e/secret",
        "/assets/%2E%2E/index.html",
        "/assets/..%2findex.html",
        "/assets/..%2Findex.html",
        "/assets/%5cindex.html",
        "/assets\\index.html",
        "//evil.example/index.html",
        "/assets//app.js",
        "/foo%00bar",
        "/foo%0abar",
        "/%ff%fe",
    ] {
        assert!(
            normalize_static_asset_path(bad).is_err(),
            "expected path to be rejected: {bad}"
        );
    }
}

#[test]
fn static_asset_mime_cache_control_and_extension_classification() {
    assert_eq!(
        static_asset_content_type("index.html"),
        "text/html; charset=utf-8"
    );
    assert_eq!(
        static_asset_content_type("assets/app.js"),
        "text/javascript; charset=utf-8"
    );
    assert_eq!(
        static_asset_content_type("assets/style.css"),
        "text/css; charset=utf-8"
    );
    assert_eq!(
        static_asset_content_type("manifest.json"),
        "application/json; charset=utf-8"
    );
    assert_eq!(
        static_asset_content_type("favicon.svg"),
        "image/svg+xml; charset=utf-8"
    );
    assert_eq!(static_asset_content_type("logo.png"), "image/png");
    assert_eq!(
        static_asset_content_type("unknown.binext"),
        "application/octet-stream"
    );

    assert_eq!(
        static_asset_cache_control("index.html"),
        "no-cache, no-store, must-revalidate"
    );
    assert_eq!(
        static_asset_cache_control("favicon.svg"),
        "no-cache, no-store, must-revalidate"
    );
    assert_eq!(
        static_asset_cache_control("apple-touch-icon.png"),
        "no-cache, no-store, must-revalidate"
    );
    assert_eq!(
        static_asset_cache_control("assets/chunk-abc.js"),
        "public, max-age=31536000, immutable"
    );
    assert_eq!(static_asset_cache_control("robots.txt"), "no-cache");

    for asset_path in [
        "assets/main.js",
        "assets/",
        "missing.css",
        "missing.html",
        "missing.avif",
        "fonts/inter.otf",
        "site.webmanifest",
        "sitemap.xml",
    ] {
        assert!(
            is_static_asset_path(asset_path),
            "expected static asset path: {asset_path}"
        );
    }
    for spa_path in ["", "files", "tasks/run-1", "settings/security"] {
        assert!(
            !is_static_asset_path(spa_path),
            "expected SPA route path: {spa_path}"
        );
    }

    assert!(is_api_namespace_path("/api"));
    assert!(is_api_namespace_path("/api/"));
    assert!(is_api_namespace_path("/api/unknown"));
    assert!(!is_api_namespace_path("/api-docs"));
    assert!(!is_api_namespace_path("/files"));
}

#[tokio::test]
async fn build_static_asset_response_sets_csp_on_html_and_omits_body_for_head() {
    let html_bytes = b"<!doctype html><html></html>".to_vec();
    let head_resp = build_static_asset_response(
        "text/html; charset=utf-8".to_string(),
        "no-cache, no-store, must-revalidate",
        html_bytes.clone(),
        true,
    );
    assert_eq!(head_resp.status(), StatusCode::OK);
    assert_eq!(
        head_resp
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok()),
        Some(UI_CONTENT_SECURITY_POLICY)
    );
    assert_eq!(
        head_resp
            .headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok()),
        Some(html_bytes.len().to_string().as_str())
    );
    let head_body = axum::body::to_bytes(head_resp.into_body(), 1024)
        .await
        .expect("read head body");
    assert!(head_body.is_empty());

    let png_resp = build_static_asset_response(
        "image/png".to_string(),
        "public, max-age=31536000, immutable",
        vec![1, 2, 3, 4],
        false,
    );
    assert!(png_resp
        .headers()
        .get(header::CONTENT_SECURITY_POLICY)
        .is_none());
    let png_body = axum::body::to_bytes(png_resp.into_body(), 1024)
        .await
        .expect("read png body");
    assert_eq!(png_body.as_ref(), &[1, 2, 3, 4]);
}

#[test]
fn service_err_maps_all_variants_and_redacts_internal_details() {
    let cases = [
        (
            services::ServiceError::BadRequest("invalid input".into()),
            StatusCode::BAD_REQUEST,
            "invalid input",
        ),
        (
            services::ServiceError::NotFound("missing item".into()),
            StatusCode::NOT_FOUND,
            "missing item",
        ),
        (
            services::ServiceError::Conflict("already exists".into()),
            StatusCode::CONFLICT,
            "already exists",
        ),
        (
            services::ServiceError::TooManyRequests("slow down".into()),
            StatusCode::TOO_MANY_REQUESTS,
            "slow down",
        ),
        (
            services::ServiceError::GatewayTimeout("upstream timeout".into()),
            StatusCode::GATEWAY_TIMEOUT,
            "upstream timeout",
        ),
        (
            services::ServiceError::ServiceUnavailable("shutting down".into()),
            StatusCode::SERVICE_UNAVAILABLE,
            "shutting down",
        ),
    ];
    for (err, expected_status, expected_msg) in cases {
        let (status, axum::Json(body)) = service_err(err);
        assert_eq!(status, expected_status);
        assert_eq!(body["error"].as_str(), Some(expected_msg));
    }

    // Internal service errors must be redacted so SQLite/OS details never leak to clients.
    let (status, axum::Json(body)) = service_err(services::ServiceError::Internal(
        "sqlite error: no such table secret_tokens at /var/lib/strmflow.db".into(),
    ));
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    let msg = body["error"].as_str().expect("error string");
    assert_eq!(msg, GENERIC_SERVICE_INTERNAL_ERR_MSG);
    assert!(!msg.contains("sqlite"));
    assert!(!msg.contains("secret_tokens"));

    // FileManager error classification routes access-denied, timeout, unavailable, and generic errors accurately.
    let (status_fm_bad, _) =
        service_err(services::ServiceError::FileManager("path invalid".into()));
    assert_eq!(status_fm_bad, StatusCode::BAD_REQUEST);
    let (status_fm_denied, _) = service_err(services::ServiceError::FileManager(format!(
        "{}路径超出允许根目录",
        crate::filemanager::ACCESS_DENIED_PREFIX
    )));
    assert_eq!(status_fm_denied, StatusCode::FORBIDDEN);
    let (status_fm_timeout, _) = service_err(services::ServiceError::FileManager(format!(
        "{}列目录超时",
        crate::filemanager::BLOCKING_FS_TIMEOUT_PREFIX
    )));
    assert_eq!(status_fm_timeout, StatusCode::GATEWAY_TIMEOUT);
    let (status_fm_unavail, _) = service_err(services::ServiceError::FileManager(format!(
        "{}阻塞线程池饱和",
        crate::filemanager::BLOCKING_FS_UNAVAILABLE_PREFIX
    )));
    assert_eq!(status_fm_unavail, StatusCode::SERVICE_UNAVAILABLE);

    assert_eq!(
        webhook_status(services::webhooks::WebhookOutcome::Ok),
        StatusCode::OK
    );
    assert_eq!(
        webhook_status(services::webhooks::WebhookOutcome::NoContent),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        webhook_status(services::webhooks::WebhookOutcome::Forbidden),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        webhook_status(services::webhooks::WebhookOutcome::ServiceUnavailable),
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        webhook_status(services::webhooks::WebhookOutcome::InternalError),
        StatusCode::INTERNAL_SERVER_ERROR
    );
}

#[tokio::test]
async fn api_fallback_and_bare_api_return_json_404_with_no_store_and_security_headers() {
    let (_tmp, _db, app) = build_test_app();

    for (method, uri) in [
        ("GET", "/api"),
        ("GET", "/api/"),
        ("GET", "/api/does-not-exist"),
        ("POST", "/api/does-not-exist"),
        ("DELETE", "/api"),
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .body(Body::empty())
                    .expect("build request"),
            )
            .await
            .expect("oneshot request");
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{method} {uri}");
        assert_eq!(
            resp.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store"),
            "{method} {uri}"
        );
        assert!(
            resp.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|ct| ct.starts_with("application/json")),
            "expected JSON content-type for {method} {uri}"
        );
        assert_baseline_security_headers(resp.headers(), &format!("{method} {uri}"));
        let body = read_json_body(resp).await;
        assert_eq!(body["error"].as_str(), Some("Not Found"));
    }
}

#[tokio::test]
async fn fallback_router_rejects_disallowed_methods_and_traversal_paths() {
    let (_tmp, _db, app) = build_test_app();

    for method in ["PUT", "DELETE", "PATCH"] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri("/files")
                    .body(Body::empty())
                    .expect("build request"),
            )
            .await
            .expect("oneshot request");
        assert_eq!(
            resp.status(),
            StatusCode::METHOD_NOT_ALLOWED,
            "method={method}"
        );
        assert_eq!(
            resp.headers()
                .get(header::ALLOW)
                .and_then(|v| v.to_str().ok()),
            Some("GET, HEAD"),
            "method={method}"
        );
        assert_eq!(
            resp.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store"),
            "method={method}"
        );
        assert_baseline_security_headers(resp.headers(), method);
    }

    for traversal_uri in [
        "/%2e%2e/etc/passwd",
        "/assets/..%2Findex.html",
        "/files/%5csecret",
        "/files%00.js",
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(traversal_uri)
                    .body(Body::empty())
                    .expect("build request"),
            )
            .await
            .expect("oneshot request");
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "uri={traversal_uri}"
        );
        assert_eq!(
            resp.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store"),
            "uri={traversal_uri}"
        );
        assert_baseline_security_headers(resp.headers(), traversal_uri);
    }

    // Unmatched POST returns 404 with no-store and security headers.
    let unmatched_post = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/not-a-webhook")
                .body(Body::empty())
                .expect("build request"),
        )
        .await
        .expect("oneshot request");
    assert_eq!(unmatched_post.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        unmatched_post
            .headers()
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    assert_baseline_security_headers(unmatched_post.headers(), "unmatched POST");
}

#[tokio::test]
async fn security_headers_apply_on_auth_and_domain_rejections_and_preserve_custom_csp() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "router-hardening-token".into();
    cfg.server.restrict_to_domain = true;
    cfg.server.public_url = "https://panel.example.com".into();
    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state);

    // Domain restriction 403 must still include baseline security headers.
    let domain_rejected = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/pools")
                .header(header::HOST, "evil.example.com")
                .body(Body::empty())
                .expect("build request"),
        )
        .await
        .expect("oneshot request");
    assert_eq!(domain_rejected.status(), StatusCode::FORBIDDEN);
    assert_baseline_security_headers(domain_rejected.headers(), "domain rejection");

    // Auth guard 401 must still include baseline security headers.
    let auth_rejected = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/pools")
                .header(header::HOST, "panel.example.com")
                .body(Body::empty())
                .expect("build request"),
        )
        .await
        .expect("oneshot request");
    assert_eq!(auth_rejected.status(), StatusCode::UNAUTHORIZED);
    assert_baseline_security_headers(auth_rejected.headers(), "auth rejection");

    // OAuth callback sets its own strict CSP and Referrer-Policy which middleware must preserve.
    let oauth_cb = app
        .oneshot(
            Request::builder()
                .uri("/api/oauth/callback?error=access_denied")
                .header(header::HOST, "panel.example.com")
                .body(Body::empty())
                .expect("build request"),
        )
        .await
        .expect("oneshot request");
    assert_eq!(oauth_cb.status(), StatusCode::OK);
    assert_eq!(
        oauth_cb
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    assert_eq!(
        oauth_cb
            .headers()
            .get(header::X_FRAME_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("DENY")
    );
    assert_eq!(
        oauth_cb
            .headers()
            .get("permissions-policy")
            .and_then(|v| v.to_str().ok()),
        Some("camera=(), microphone=(), geolocation=()")
    );
    assert_eq!(
        oauth_cb
            .headers()
            .get(header::REFERRER_POLICY)
            .and_then(|v| v.to_str().ok()),
        Some("no-referrer")
    );
    let csp = oauth_cb
        .headers()
        .get(header::CONTENT_SECURITY_POLICY)
        .and_then(|v| v.to_str().ok())
        .expect("oauth callback CSP");
    assert_ne!(csp, UI_CONTENT_SECURITY_POLICY);
    assert!(csp.contains("default-src 'none'"));
}

#[tokio::test]
async fn api_state_spawn_background_task_rejects_after_shutdown() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let cfg = AppConfig::default();
    let mut state = build_test_api_state(tmp.path(), &cfg);
    assert!(!state.is_shutting_down());

    let (tx, rx) = tokio::sync::watch::channel(true);
    state.shutdown_rx = rx;
    assert!(state.is_shutting_down());
    assert!(!state.spawn_background_task(async {}));
    drop(tx);
}
