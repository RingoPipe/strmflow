use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};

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
        .clone()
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

    // Safe GET request with cross-origin cookie is not blocked by CSRF guard
    let cross_origin_get = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/config")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::ORIGIN, "https://evil.example")
                .header("sec-fetch-site", "cross-site")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cross_origin_get.status(), StatusCode::OK);

    // Malformed Origin header fails closed with 403 Forbidden
    let malformed_origin_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logs/clear-mem")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::ORIGIN, "not-a-valid-origin")
                .header("sec-fetch-site", "same-origin")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(malformed_origin_resp.status(), StatusCode::FORBIDDEN);

    // Duplicate Origin headers fail closed with 403 Forbidden
    let dup_origin_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logs/clear-mem")
                .header(header::HOST, "127.0.0.1:8686")
                .header(header::ORIGIN, "http://127.0.0.1:8686")
                .header(header::ORIGIN, "https://evil.example")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dup_origin_resp.status(), StatusCode::FORBIDDEN);

    // Comma-separated X-Forwarded-Proto uses first entry and case-insensitive host matching
    let xfp_match_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logs/clear-mem")
                .header(header::HOST, "APP.EXAMPLE")
                .header("x-forwarded-proto", "https, http")
                .header(header::ORIGIN, "https://app.example")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(xfp_match_resp.status(), StatusCode::OK);
}
