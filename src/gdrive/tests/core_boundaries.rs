use super::helpers::*;
use crate::gdrive::http::{
    drain_and_discard_response, extract_google_api_error_summary, read_bounded_bytes,
    read_bounded_error_text, BoundedBodyError, RetryJsonBody, RetryRequestSpec, RetryResponseMode,
};
use crate::gdrive::pool::{PoolBeginOutcome, PoolSelectionOutcome, PooledCallOptions};
use crate::gdrive::*;
use crate::job_control::JobControl;
use crate::models::PoolScheduleStrategy;
use axum::extract::Form;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use rsa::pkcs8::EncodePrivateKey;
use serde_json::json;
use std::sync::atomic::AtomicUsize;

#[tokio::test]
async fn test_exchange_oauth_code_success_and_error_boundaries() {
    let seen_params = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let seen_clone = seen_params.clone();
    let mode = Arc::new(AtomicUsize::new(0));
    let mode_clone = mode.clone();

    let app = Router::new().route(
        "/token",
        post(move |Form(form): Form<Vec<(String, String)>>| {
            let seen = seen_clone.clone();
            let mode = mode_clone.clone();
            async move {
                *seen.lock() = form;
                match mode.load(Ordering::SeqCst) {
                    0 => (
                        StatusCode::OK,
                        Json(json!({
                            "access_token": "acc-123",
                            "refresh_token": " ref-456 ",
                            "scope": "https://www.googleapis.com/auth/drive"
                        })),
                    )
                        .into_response(),
                    1 => (
                        StatusCode::OK,
                        Json(json!({
                            "access_token": "acc-no-refresh"
                        })),
                    )
                        .into_response(),
                    2 => (
                        StatusCode::OK,
                        Json(json!({
                            "access_token": "acc-blank-refresh",
                            "refresh_token": "   "
                        })),
                    )
                        .into_response(),
                    3 => (
                        StatusCode::BAD_REQUEST,
                        Json(json!({
                            "error": "invalid_grant",
                            "error_description": "Code was already redeemed."
                        })),
                    )
                        .into_response(),
                    _ => (StatusCode::BAD_GATEWAY, "<html>upstream 502</html>").into_response(),
                }
            }
        }),
    );

    let base = spawn_axum_mock_server(app).await;
    let hub = GoogleDriveHub::new_with_base_urls("", 50.0, &base, &base).unwrap();

    let (access, refresh, scope) = hub
        .auth()
        .exchange_oauth_code(" cid ", " csec ", " http://localhost/cb ", " code-1 ")
        .await
        .unwrap();
    assert_eq!(access, "acc-123");
    assert_eq!(refresh, "ref-456");
    assert_eq!(scope, "https://www.googleapis.com/auth/drive");
    let captured: HashMap<String, String> = seen_params.lock().iter().cloned().collect();
    assert_eq!(captured.get("client_id").unwrap(), "cid");
    assert_eq!(captured.get("client_secret").unwrap(), "csec");
    assert_eq!(captured.get("code").unwrap(), "code-1");
    assert_eq!(captured.get("redirect_uri").unwrap(), "http://localhost/cb");
    assert_eq!(captured.get("grant_type").unwrap(), "authorization_code");

    mode.store(1, Ordering::SeqCst);
    let missing_err = hub
        .auth()
        .exchange_oauth_code("cid", "csec", "http://localhost/cb", "code-2")
        .await
        .unwrap_err();
    assert!(missing_err.to_string().contains("refresh_token"));

    mode.store(2, Ordering::SeqCst);
    let blank_err = hub
        .auth()
        .exchange_oauth_code("cid", "csec", "http://localhost/cb", "code-3")
        .await
        .unwrap_err();
    assert!(blank_err.to_string().contains("refresh_token"));

    mode.store(3, Ordering::SeqCst);
    let json_err = hub
        .auth()
        .exchange_oauth_code("cid", "csec", "http://localhost/cb", "code-4")
        .await
        .unwrap_err();
    assert!(json_err.to_string().contains("HTTP 400"));
    assert!(json_err.to_string().contains("invalid_grant"));

    mode.store(4, Ordering::SeqCst);
    let html_err = hub
        .auth()
        .exchange_oauth_code("cid", "csec", "http://localhost/cb", "code-5")
        .await
        .unwrap_err();
    assert!(html_err.to_string().contains("HTTP 502"));
    assert!(!html_err.to_string().contains("upstream 502"));

    // Oversized Content-Length response is rejected before reading the body.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        if let Ok((mut stream, _)) = listener.accept().await {
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf).await;
            let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 20971520\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(resp.as_bytes()).await;
            let _ = stream.shutdown().await;
        }
    });
    let oversized_base = format!("http://{}", addr);
    let oversized_hub =
        GoogleDriveHub::new_with_base_urls("", 50.0, &oversized_base, &oversized_base).unwrap();
    let oversized_err = oversized_hub
        .auth()
        .exchange_oauth_code("cid", "csec", "http://localhost/cb", "code-6")
        .await
        .unwrap_err();
    assert!(oversized_err.to_string().contains("超过"));
}

#[tokio::test]
async fn test_token_refresh_rejects_blank_missing_and_invalid_json_responses() {
    let mode = Arc::new(AtomicUsize::new(0));
    let mode_clone = mode.clone();

    let app = Router::new().route(
        "/token",
        post(move || {
            let mode = mode_clone.clone();
            async move {
                match mode.load(Ordering::SeqCst) {
                    0 => (StatusCode::OK, Json(json!({ "access_token": "   " }))).into_response(),
                    1 => (StatusCode::OK, Json(json!({ "expires_in": 3600 }))).into_response(),
                    2 => (StatusCode::OK, "not-valid-json").into_response(),
                    _ => (
                        StatusCode::OK,
                        Json(json!({ "access_token": " valid-tok ", "expires_in": 3600 })),
                    )
                        .into_response(),
                }
            }
        }),
    );

    let base = spawn_axum_mock_server(app).await;
    let hub = GoogleDriveHub::new_with_base_urls("", 50.0, &base, &base).unwrap();
    let acc = make_acc("oa-blank", true);

    mode.store(0, Ordering::SeqCst);
    let err_blank = hub.auth().get_access_token(&acc, true).await.unwrap_err();
    assert!(err_blank.to_string().contains("access_token"));

    mode.store(1, Ordering::SeqCst);
    let err_missing = hub.auth().get_access_token(&acc, true).await.unwrap_err();
    assert!(err_missing.to_string().contains("access_token"));

    mode.store(2, Ordering::SeqCst);
    assert!(hub.auth().get_access_token(&acc, true).await.is_err());

    // Valid token trims outer whitespace and caches cleanly.
    mode.store(3, Ordering::SeqCst);
    let tok = hub.auth().get_access_token(&acc, true).await.unwrap();
    assert_eq!(tok, "valid-tok");
}

#[tokio::test]
async fn test_fetch_account_email_direct_and_userinfo_fallbacks() {
    let about_mode = Arc::new(AtomicUsize::new(0));
    let userinfo_hits = Arc::new(AtomicUsize::new(0));
    let about_clone = about_mode.clone();
    let ui_hits_clone = userinfo_hits.clone();

    let app = Router::new()
        .route(
            "/drive/v3/about",
            get(move || {
                let mode = about_clone.clone();
                async move {
                    match mode.load(Ordering::SeqCst) {
                        0 => (
                            StatusCode::OK,
                            Json(json!({ "user": { "emailAddress": "drive@example.com" } })),
                        )
                            .into_response(),
                        1 => (
                            StatusCode::OK,
                            Json(json!({ "user": { "emailAddress": "" } })),
                        )
                            .into_response(),
                        _ => (
                            StatusCode::FORBIDDEN,
                            Json(json!({
                                "error": {
                                    "code": 403,
                                    "message": "Insufficient Permission",
                                    "errors": [{ "reason": "insufficientPermissions" }]
                                }
                            })),
                        )
                            .into_response(),
                    }
                }
            }),
        )
        .route(
            "/oauth2/v2/userinfo",
            get(move || {
                let hits = ui_hits_clone.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    (
                        StatusCode::OK,
                        Json(json!({ "email": "userinfo@example.com" })),
                    )
                }
            }),
        );

    let base = spawn_axum_mock_server(app).await;
    let hub = GoogleDriveHub::new_with_base_urls("", 50.0, &base, &base).unwrap();
    let acc = make_acc("email-acc", true);
    hub.auth().seed_access_token(&acc.id, "tok");

    about_mode.store(0, Ordering::SeqCst);
    let direct = hub.auth().fetch_account_email(&acc).await.unwrap();
    assert_eq!(direct, "drive@example.com");
    assert_eq!(userinfo_hits.load(Ordering::SeqCst), 0);

    // Empty email in /drive/v3/about falls back to /oauth2/v2/userinfo.
    about_mode.store(1, Ordering::SeqCst);
    let fallback_empty = hub.auth().fetch_account_email(&acc).await.unwrap();
    assert_eq!(fallback_empty, "userinfo@example.com");
    assert_eq!(userinfo_hits.load(Ordering::SeqCst), 1);

    // Non-429 error in /drive/v3/about falls back to /oauth2/v2/userinfo.
    about_mode.store(2, Ordering::SeqCst);
    let fallback_403 = hub.auth().fetch_account_email(&acc).await.unwrap();
    assert_eq!(fallback_403, "userinfo@example.com");
    assert_eq!(userinfo_hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn test_service_account_parsing_jwt_errors_and_key_rotation_cache_invalidation() {
    assert!(parse_service_account_jsons("   ").is_err());
    assert!(parse_service_account_jsons("{not-json").is_err());
    assert!(parse_service_account_jsons("123 \"hello\" null").is_err());
    assert!(parse_service_account_jsons(r#"[{"client_email":"only@a.com"}]"#).is_err());

    // Concatenated objects and arrays skip incomplete entries while keeping valid ones.
    let mixed = r#"
        {"client_email": "a@p.iam.gserviceaccount.com", "private_key": "KEY-A"}
        {"client_email": "", "private_key": "SKIP"}
        [
            {"client_email": "b@p.iam.gserviceaccount.com", "private_key": "KEY-B"},
            {"client_email": "skip@p.iam.gserviceaccount.com", "private_key": "  "}
        ]
    "#;
    let parsed = parse_service_account_jsons(mixed).unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].client_email, "a@p.iam.gserviceaccount.com");
    assert_eq!(parsed[1].client_email, "b@p.iam.gserviceaccount.com");

    // sign_service_account_jwt rejects empty email, empty private_key, and invalid PEM.
    let mut bad_acc = make_sa_account_with_token_uri("sa-bad", true, String::new());
    bad_acc.email = "  ".into();
    assert!(sign_service_account_jwt(&bad_acc, 1_700_000_000).is_err());

    bad_acc.email = "sa@demo.iam.gserviceaccount.com".into();
    bad_acc.sa_private_key = "  ".into();
    assert!(sign_service_account_jwt(&bad_acc, 1_700_000_000).is_err());

    bad_acc.sa_private_key =
        "-----BEGIN PRIVATE KEY-----\nnot-a-key\n-----END PRIVATE KEY-----".into();
    assert!(sign_service_account_jwt(&bad_acc, 1_700_000_000).is_err());

    // read_only_lock toggles scope between drive.readonly and drive.
    let ro_acc = make_sa_account_with_token_uri("sa-ro", true, String::new());
    let rw_acc = make_sa_account_with_token_uri("sa-rw", false, String::new());
    let decode_claims = |jwt: &str| -> serde_json::Value {
        use base64::Engine as _;
        let payload = jwt.split('.').nth(1).unwrap();
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(payload)
            .unwrap();
        serde_json::from_slice(&bytes).unwrap()
    };
    let ro_claims = decode_claims(&sign_service_account_jwt(&ro_acc, 1_700_000_000).unwrap());
    let rw_claims = decode_claims(&sign_service_account_jwt(&rw_acc, 1_700_000_000).unwrap());
    assert_eq!(
        ro_claims["scope"],
        "https://www.googleapis.com/auth/drive.readonly"
    );
    assert_eq!(rw_claims["scope"], "https://www.googleapis.com/auth/drive");

    // Rotating sa_private_key on the same account ID invalidates cached signing key hash.
    let app = Router::new().route(
        "/token",
        post(|| async {
            (
                StatusCode::OK,
                Json(json!({ "access_token": "sa-tok", "expires_in": 3600 })),
            )
        }),
    );
    let base = spawn_axum_mock_server(app).await;
    let hub = GoogleDriveHub::new("", 50.0).unwrap();
    hub.set_test_token_uri_override(format!("{}/token", base));

    let mut acc = make_sa_account_with_token_uri("sa-rot", true, String::new());
    hub.auth().get_access_token(&acc, true).await.unwrap();
    let hash_before = hub
        .inner
        .sa_signing_keys
        .read()
        .get(&acc.id)
        .unwrap()
        .key_hash;

    // Generate a distinct second RSA key to simulate key rotation.
    let mut rng = rand::thread_rng();
    let second_key = rsa::RsaPrivateKey::new(&mut rng, 1024).unwrap();
    acc.sa_private_key = second_key
        .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
        .unwrap()
        .to_string();
    hub.auth().get_access_token(&acc, true).await.unwrap();
    let hash_after = hub
        .inner
        .sa_signing_keys
        .read()
        .get(&acc.id)
        .unwrap()
        .key_hash;
    assert_ne!(hash_before, hash_after);
}

#[tokio::test]
async fn test_http_pacing_non_finite_qps_and_bounded_body_helpers() {
    let hub = GoogleDriveHub::new("", f64::NAN).unwrap();
    let mut acc = make_acc("nan-qps", true);
    acc.qps_limit = Some(f64::NAN);
    let d_nan = hub.inner.effective_rate_interval(&acc);
    assert!(d_nan >= Duration::from_millis(2) && d_nan <= Duration::from_secs(5));

    // Non-finite account QPS falls back to hub default (floored at 0.5 QPS -> 2s interval).
    acc.qps_limit = Some(f64::INFINITY);
    assert_eq!(
        hub.inner.effective_rate_interval(&acc),
        Duration::from_secs(2)
    );

    acc.qps_limit = Some(1000.0);
    assert_eq!(
        hub.inner.effective_rate_interval(&acc),
        Duration::from_secs_f64(1.0 / 500.0)
    );

    acc.qps_limit = Some(-10.0);
    assert_eq!(
        hub.inner.effective_rate_interval(&acc),
        Duration::from_secs_f64(1.0 / 0.2)
    );

    // sleep_retry_backoff with Duration::ZERO still reports pre-cancelled abort_ctx.
    let ctrl = JobControl::new();
    let active_ctx = RequestAbortCtx::from_control(Some(&ctrl));
    assert_eq!(
        hub.inner
            .sleep_retry_backoff(Duration::ZERO, Some(active_ctx))
            .await,
        None
    );
    ctrl.cancel();
    assert_eq!(
        hub.inner
            .sleep_retry_backoff(Duration::ZERO, Some(active_ctx))
            .await,
        Some(AbortReason::UserCancelled)
    );

    // Bounded body helpers: exact size boundary, streaming overflow, truncation, and drain.
    let app = Router::new()
        .route("/exact", get(|| async { "12345" }))
        .route("/long-err", get(|| async { "abcdefghij" }))
        .route(
            "/chunked-overflow",
            get(|| async {
                let body = axum::body::Body::from_stream(futures::stream::iter(vec![
                    Ok::<_, std::io::Error>(axum::body::Bytes::from_static(b"1234")),
                    Ok(axum::body::Bytes::from_static(b"5678")),
                ]));
                (StatusCode::OK, body)
            }),
        );
    let base = spawn_axum_mock_server(app).await;
    let client = hub.get_client();

    let resp_exact = client.get(format!("{}/exact", base)).send().await.unwrap();
    let bytes = read_bounded_bytes(resp_exact, 5, None).await.ok().unwrap();
    assert_eq!(bytes, b"12345");

    let resp_over = client.get(format!("{}/exact", base)).send().await.unwrap();
    assert!(matches!(
        read_bounded_bytes(resp_over, 4, None).await,
        Err(BoundedBodyError::TooLarge {
            max_bytes: 4,
            actual: Some(5)
        })
    ));

    let resp_stream = client
        .get(format!("{}/chunked-overflow", base))
        .send()
        .await
        .unwrap();
    assert!(matches!(
        read_bounded_bytes(resp_stream, 6, None).await,
        Err(BoundedBodyError::TooLarge {
            max_bytes: 6,
            actual: None
        })
    ));

    let resp_aborted = client.get(format!("{}/exact", base)).send().await.unwrap();
    assert!(matches!(
        read_bounded_bytes(resp_aborted, 10, Some(active_ctx)).await,
        Err(BoundedBodyError::Aborted(AbortReason::UserCancelled))
    ));

    let resp_err_trunc = client
        .get(format!("{}/long-err", base))
        .send()
        .await
        .unwrap();
    let truncated = read_bounded_error_text(resp_err_trunc, 4, None)
        .await
        .unwrap();
    assert_eq!(truncated, "abcd");

    let resp_err_abort = client
        .get(format!("{}/long-err", base))
        .send()
        .await
        .unwrap();
    assert_eq!(
        read_bounded_error_text(resp_err_abort, 4, Some(active_ctx)).await,
        Err(AbortReason::UserCancelled)
    );

    let resp_drain_skip = client
        .get(format!("{}/long-err", base))
        .send()
        .await
        .unwrap();
    assert!(drain_and_discard_response(resp_drain_skip, 4, None)
        .await
        .is_ok());

    let resp_drain_abort = client
        .get(format!("{}/long-err", base))
        .send()
        .await
        .unwrap();
    assert_eq!(
        drain_and_discard_response(resp_drain_abort, 64, Some(active_ctx)).await,
        Err(AbortReason::UserCancelled)
    );
}

#[tokio::test]
async fn test_http_retry_non_transient_caps_per_attempt_body_and_zero_attempts() {
    let hits = Arc::new(AtomicUsize::new(0));
    let seen_bodies = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
    let mode = Arc::new(AtomicUsize::new(0));
    let hits_clone = hits.clone();
    let bodies_clone = seen_bodies.clone();
    let mode_clone = mode.clone();

    let app = Router::new()
        .route(
            "/token",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({ "access_token": "refreshed-tok", "expires_in": 3600 })),
                )
            }),
        )
        .route(
            "/api",
            post(move |body: String| {
                let hits = hits_clone.clone();
                let bodies = bodies_clone.clone();
                let mode = mode_clone.clone();
                async move {
                    let seq = hits.fetch_add(1, Ordering::SeqCst) + 1;
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&body) {
                        bodies.lock().push(val);
                    }
                    match mode.load(Ordering::SeqCst) {
                        // 429 with Retry-After header.
                        0 => {
                            let mut h = HeaderMap::new();
                            h.insert(header::RETRY_AFTER, "20".parse().unwrap());
                            (
                                StatusCode::TOO_MANY_REQUESTS,
                                h,
                                r#"{"error":{"errors":[{"reason":"rateLimitExceeded"}],"message":"slow down"}}"#,
                            )
                                .into_response()
                        }
                        // 503 service unavailable.
                        1 => (StatusCode::SERVICE_UNAVAILABLE, "backend down").into_response(),
                        // Always 401 to verify retry_transient=false caps refresh at 1 attempt.
                        2 => (StatusCode::UNAUTHORIZED, "expired").into_response(),
                        // First call 503, second call 200 to verify PerAttempt body builder.
                        3 => {
                            if seq == 1 {
                                (StatusCode::SERVICE_UNAVAILABLE, "retry me").into_response()
                            } else {
                                (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
                            }
                        }
                        // Truncated JSON with 200 OK.
                        _ => (StatusCode::OK, "{\"incomplete\":").into_response(),
                    }
                }
            }),
        );

    let base = spawn_axum_mock_server(app).await;
    let hub = GoogleDriveHub::new_with_base_urls("", 50.0, &base, &base).unwrap();
    hub.set_retry_backoff_ms(5);
    let acc = make_acc("retry-edge", false);
    hub.auth().seed_access_token(&acc.id, "initial-tok");
    let url = format!("{}/api", base);

    // retry_transient=false on 429 fails immediately yet records Retry-After cooldown.
    mode.store(0, Ordering::SeqCst);
    hits.store(0, Ordering::SeqCst);
    let err_429 = hub
        .inner
        .execute_json_request_with_retry(
            &acc,
            RetryRequestSpec {
                method: reqwest::Method::POST,
                url: &url,
                query: &[],
                json_body: RetryJsonBody::None,
                max_attempts: 4,
                retry_transient: false,
                max_retry_delay: None,
                response_mode: RetryResponseMode::LenientJsonSuccess,
                exhaust_label: "test-429",
                abort_ctx: None,
            },
        )
        .await
        .err()
        .expect("expected 429 error");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(err_429.to_string().contains("429"));
    assert!(hub.pool().is_account_cooling(&acc.id));

    // retry_transient=true with max_retry_delay < Retry-After bails immediately on 429.
    hits.store(0, Ordering::SeqCst);
    let err_cap = hub
        .inner
        .execute_json_request_with_retry(
            &acc,
            RetryRequestSpec {
                method: reqwest::Method::POST,
                url: &url,
                query: &[],
                json_body: RetryJsonBody::None,
                max_attempts: 4,
                retry_transient: true,
                max_retry_delay: Some(Duration::from_secs(5)),
                response_mode: RetryResponseMode::LenientJsonSuccess,
                exhaust_label: "test-cap",
                abort_ctx: None,
            },
        )
        .await
        .err()
        .expect("expected max_retry_delay 429 error");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(err_cap.to_string().contains("429"));

    // retry_transient=false on 503 fails immediately without retrying.
    mode.store(1, Ordering::SeqCst);
    hits.store(0, Ordering::SeqCst);
    let err_503 = hub
        .inner
        .execute_json_request_with_retry(
            &acc,
            RetryRequestSpec {
                method: reqwest::Method::POST,
                url: &url,
                query: &[],
                json_body: RetryJsonBody::None,
                max_attempts: 4,
                retry_transient: false,
                max_retry_delay: None,
                response_mode: RetryResponseMode::LenientJsonSuccess,
                exhaust_label: "test-503",
                abort_ctx: None,
            },
        )
        .await
        .err()
        .expect("expected 503 error");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(err_503.to_string().contains("503"));

    // retry_transient=false on 401 allows 1 refresh (2 total requests), then fails.
    mode.store(2, Ordering::SeqCst);
    hits.store(0, Ordering::SeqCst);
    let err_401 = hub
        .inner
        .execute_json_request_with_retry(
            &acc,
            RetryRequestSpec {
                method: reqwest::Method::POST,
                url: &url,
                query: &[],
                json_body: RetryJsonBody::None,
                max_attempts: 5,
                retry_transient: false,
                max_retry_delay: None,
                response_mode: RetryResponseMode::LenientJsonSuccess,
                exhaust_label: "test-401",
                abort_ctx: None,
            },
        )
        .await
        .err()
        .expect("expected 401 error");
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert!(err_401.to_string().contains("401"));

    // PerAttempt body builder generates a fresh payload on each retry attempt.
    mode.store(3, Ordering::SeqCst);
    hits.store(0, Ordering::SeqCst);
    seen_bodies.lock().clear();
    let mut seq = 0u64;
    let mut builder = || {
        seq += 1;
        json!({ "attempt_seq": seq })
    };
    let ok_res = hub
        .inner
        .execute_json_request_with_retry(
            &acc,
            RetryRequestSpec {
                method: reqwest::Method::POST,
                url: &url,
                query: &[],
                json_body: RetryJsonBody::PerAttempt(&mut builder),
                max_attempts: 3,
                retry_transient: true,
                max_retry_delay: None,
                response_mode: RetryResponseMode::LenientJsonSuccess,
                exhaust_label: "test-per-attempt",
                abort_ctx: None,
            },
        )
        .await
        .unwrap();
    assert!(matches!(ok_res, ControlledJsonOutcome::Value(_)));
    assert_eq!(
        *seen_bodies.lock(),
        vec![json!({ "attempt_seq": 1 }), json!({ "attempt_seq": 2 })]
    );

    // StrictJsonOk with retry_transient=false does not retry truncated JSON, and max_attempts=0 clamps to 1.
    mode.store(4, Ordering::SeqCst);
    hits.store(0, Ordering::SeqCst);
    let err_trunc = hub
        .inner
        .execute_json_request_with_retry(
            &acc,
            RetryRequestSpec {
                method: reqwest::Method::POST,
                url: &url,
                query: &[],
                json_body: RetryJsonBody::None,
                max_attempts: 4,
                retry_transient: false,
                max_retry_delay: None,
                response_mode: RetryResponseMode::StrictJsonOk,
                exhaust_label: "test-trunc",
                abort_ctx: None,
            },
        )
        .await
        .err()
        .expect("expected truncated json error");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(err_trunc.to_string().contains("截断"));

    hits.store(0, Ordering::SeqCst);
    assert!(hub
        .inner
        .execute_json_request_with_retry(
            &acc,
            RetryRequestSpec {
                method: reqwest::Method::POST,
                url: &url,
                query: &[],
                json_body: RetryJsonBody::None,
                max_attempts: 0,
                retry_transient: true,
                max_retry_delay: None,
                response_mode: RetryResponseMode::StrictJsonOk,
                exhaust_label: "test-zero",
                abort_ctx: None,
            },
        )
        .await
        .is_err());
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[test]
fn test_http_error_formatting_and_summary_edge_cases() {
    assert_eq!(extract_google_api_error_summary("{}"), None);
    assert_eq!(extract_google_api_error_summary("[1,2,3]"), None);
    let long_utf8 = "测".repeat(200);
    let summary =
        extract_google_api_error_summary(&json!({ "message": long_utf8 }).to_string()).unwrap();
    assert_eq!(summary.chars().count(), 140);

    let gcp_disabled_link = format_google_api_hard_error(
        "https://iam.googleapis.com/v1/projects/p/serviceAccounts",
        403,
        "SERVICE_DISABLED please visit https://console.cloud.google.com/apis/api/iam.googleapis.com/overview.",
    );
    assert!(gcp_disabled_link
        .contains("https://console.cloud.google.com/apis/api/iam.googleapis.com/overview"));

    let gcp_disabled_no_link = format_google_api_hard_error(
        "https://serviceusage.googleapis.com/v1/projects/p/services",
        403,
        "accessNotConfigured",
    );
    assert!(gcp_disabled_no_link.contains("Google Cloud 控制台"));

    let non_google = format_google_api_hard_error(
        "https://www.googleapis.com/drive/v3/files/d1/permissions",
        400,
        "cannotShareTeamDriveWithNonGoogleAccounts",
    );
    assert!(non_google.contains("检测无效账号"));

    let scope_perm = format_google_api_hard_error(
        "https://www.googleapis.com/drive/v3/files/d1/permissions",
        403,
        "ACCESS_TOKEN_SCOPE_INSUFFICIENT",
    );
    assert!(scope_perm.contains("共享盘管理员"));

    let scope_group = format_google_api_hard_error(
        "https://cloudidentity.googleapis.com/v1/groups",
        403,
        "Insufficient Authentication Scopes",
    );
    assert!(scope_group.contains("域名组织群组管理权限"));
}

#[tokio::test]
async fn test_hub_builder_controls_clock_and_cache_isolation() {
    let hub = GoogleDriveHub::new_with_base_urls("", -5.0, "  https://api.example.test/// ", "   ")
        .unwrap();
    assert_eq!(
        hub.inner.api_url("drive/v3/files"),
        "https://api.example.test/drive/v3/files"
    );
    assert_eq!(
        hub.inner.api_url("/drive/v3/files"),
        "https://api.example.test/drive/v3/files"
    );
    assert_eq!(
        hub.inner.oauth_url("token"),
        "https://oauth2.googleapis.com/token"
    );

    hub.set_list_delay_ms(u64::MAX);
    assert_eq!(hub.list_delay_ms(), 60_000);
    hub.set_list_delay_ms(0);
    assert_eq!(hub.list_delay_ms(), 0);

    // sleep_list_delay honors pre-cancelled abort_ctx at 0ms and interrupts active waits.
    let ctrl = JobControl::new();
    let ctx = RequestAbortCtx::from_control(Some(&ctrl));
    assert_eq!(hub.inner.sleep_list_delay(Some(ctx)).await, None);
    ctrl.cancel();
    assert_eq!(
        hub.inner.sleep_list_delay(Some(ctx)).await,
        Some(AbortReason::UserCancelled)
    );

    hub.set_list_delay_ms(5_000);
    let ctrl2 = JobControl::new();
    ctrl2.cancel();
    let ctx2 = RequestAbortCtx::from_control(Some(&ctrl2));
    assert_eq!(
        hub.inner.sleep_list_delay(Some(ctx2)).await,
        Some(AbortReason::UserCancelled)
    );

    // advance_clock saturates cleanly without panicking on Duration::MAX.
    hub.advance_clock(Duration::MAX);
    let _ = hub.inner.now();

    // invalidate_account_cache and reset_accounts_health isolate target accounts.
    let hub2 = GoogleDriveHub::new("", 50.0).unwrap();
    hub2.auth().seed_access_token("acc-a", "tok-a");
    hub2.auth().seed_access_token("acc-b", "tok-b");
    hub2.pool()
        .record_pool_error("acc-a", "d1", PoolErrorKind::DriveDenied, 5, "403");
    hub2.pool()
        .record_pool_error("acc-b", "d1", PoolErrorKind::DriveDenied, 5, "403");

    hub2.invalidate_account_cache("acc-a");
    assert!(!hub2.inner.tokens.read().contains_key("acc-a"));
    assert!(hub2.inner.tokens.read().contains_key("acc-b"));
    let snaps = hub2
        .pool()
        .get_account_health_snapshots(&[make_acc("acc-a", false), make_acc("acc-b", false)]);
    assert_eq!(snaps[0].status, "healthy");
    assert_eq!(snaps[1].status, "restricted");

    hub2.reset_accounts_health(&["acc-b".to_string()]);
    assert!(!hub2.inner.tokens.read().contains_key("acc-b"));
    let snaps2 = hub2
        .pool()
        .get_account_health_snapshots(&[make_acc("acc-b", false)]);
    assert_eq!(snaps2[0].status, "healthy");
}

#[tokio::test]
async fn test_pool_same_tick_cooldown_overflow_guards_and_least_inflight_tiebreak() {
    let hub = GoogleDriveHub::new("", 50.0).unwrap();
    let pool = hub.pool();

    // Cooldown expiring at exact `now` tick must report healthy (0 remaining), matching is_account_cooling.
    let acc = make_acc("acc-tick", false);
    {
        let now = hub.inner.now();
        let mut state = hub.inner.pool.lock();
        let st = state.health.entry(acc.id.clone()).or_default();
        st.cooldown_until = Some(now);
    }
    assert!(!pool.is_account_cooling(&acc.id));
    let snap = pool.get_account_health_snapshots(std::slice::from_ref(&acc));
    assert_eq!(snap[0].cooldown_remaining_secs, 0);
    assert_eq!(snap[0].status, "healthy");

    // Overflow-safe cooldown & retry_after handling never panics.
    hub.inner
        .apply_retry_after_cooldown("acc-zero-ra", Duration::ZERO);
    assert!(!hub.inner.pool.lock().health.contains_key("acc-zero-ra"));
    hub.inner
        .apply_retry_after_cooldown("acc-max-ra", Duration::MAX);
    pool.record_pool_error(
        "acc-huge",
        "d1",
        PoolErrorKind::RateLimited,
        u64::MAX,
        "429",
    );
    pool.record_pool_error(
        "acc-huge",
        "d1",
        PoolErrorKind::DownloadQuota,
        u64::MAX,
        "dl",
    );
    // Empty drive_id denial is a no-op.
    pool.record_pool_error("acc-empty-d", "", PoolErrorKind::DriveDenied, 5, "403");
    let empty_d_snap = pool.get_account_health_snapshots(&[make_acc("acc-empty-d", false)]);
    assert_eq!(empty_d_snap[0].status, "healthy");
    assert!(empty_d_snap[0].denied_drives.is_empty());

    // LeastInflight breaks ties by avg_latency_ms, then rotates round-robin on equal score.
    let cands = vec![
        make_acc("a1", false),
        make_acc("a2", false),
        make_acc("a3", false),
    ];
    {
        let mut state = hub.inner.pool.lock();
        state.health.entry("a1".into()).or_default().avg_latency_ms = 200.0;
        state.health.entry("a2".into()).or_default().avg_latency_ms = 50.0;
        state.health.entry("a3".into()).or_default().avg_latency_ms = 50.0;
    }
    let empty_excl = HashSet::new();
    let picks: Vec<String> = (0..3)
        .map(|_| {
            pool.select_from_pool(
                "k-lat",
                PoolScheduleStrategy::LeastInflight,
                &cands,
                "d1",
                &empty_excl,
                false,
            )
            .unwrap()
            .id
        })
        .collect();
    assert!(picks.iter().all(|id| id != "a1"));
    assert!(picks.iter().any(|id| id == "a2"));
    assert!(picks.iter().any(|id| id == "a3"));

    // AllCooling reports the earliest cooldown_until across multiple accounts.
    let now = hub.inner.now();
    let early = now + Duration::from_secs(10);
    let late = now + Duration::from_secs(60);
    {
        let mut state = hub.inner.pool.lock();
        state.health.entry("a1".into()).or_default().cooldown_until = Some(late);
        state.health.entry("a2".into()).or_default().cooldown_until = Some(early);
        state.health.entry("a3".into()).or_default().cooldown_until = Some(late);
    }
    assert_eq!(
        pool.peek_pool_selection(
            "k-cool",
            PoolScheduleStrategy::Failover,
            &cands,
            "d1",
            &empty_excl,
            false
        ),
        PoolSelectionOutcome::AllCooling {
            earliest_until: early
        }
    );

    // Excluding all candidates yields Unavailable.
    let all_excl: HashSet<String> = cands.iter().map(|a| a.id.clone()).collect();
    assert!(matches!(
        pool.select_and_begin_from_pool(
            "k-excl",
            PoolScheduleStrategy::Failover,
            &cands,
            "d1",
            &all_excl,
            false
        ),
        PoolBeginOutcome::Unavailable
    ));
}

#[tokio::test]
async fn test_execute_pooled_cancellation_during_wait_and_single_account_not_found() {
    let hub = GoogleDriveHub::new("", 50.0).unwrap();
    hub.set_retry_backoff_ms(5_000);
    let pool = hub.pool();
    pool.set_max_pool_cooldown_wait(Duration::from_secs(30));

    // Cancellation while waiting in handle_all_cooling aborts immediately.
    let acc = make_acc("cool-cancel", false);
    hub.inner
        .apply_retry_after_cooldown(&acc.id, Duration::from_secs(10));
    let ctrl = Arc::new(JobControl::new());
    let ctrl_trigger = ctrl.clone();
    let entered = Arc::new(tokio::sync::Notify::new());
    let entered_wait = entered.clone();
    tokio::spawn(async move {
        entered_wait.notified().await;
        ctrl_trigger.cancel();
    });
    // Notify immediately before entering execute_pooled so cancellation races the cooldown sleep.
    entered.notify_one();
    let err = pool
        .execute_pooled(
            std::slice::from_ref(&acc),
            PooledCallOptions {
                pool_key: "k-cancel-cool",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 5,
                drive_id: "d1",
                max_attempt_cap: 3,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "empty",
                download_quota_file_id: None,
                control: Some(&ctrl),
            },
            |_| async { Ok::<(), anyhow::Error>(()) },
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("取消"));

    // Single-account NotFound followed by success on the same account does not self-mark DriveDenied.
    let acc_nf = make_acc("single-nf", false);
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_clone = calls.clone();
    let res = pool
        .execute_pooled(
            std::slice::from_ref(&acc_nf),
            PooledCallOptions {
                pool_key: "k-nf",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 5,
                drive_id: "d1",
                max_attempt_cap: 3,
                require_writable: false,
                record_drive_denied: true,
                empty_pool_msg: "empty",
                download_quota_file_id: None,
                control: None,
            },
            move |_| {
                let c = calls_clone.clone();
                async move {
                    let n = c.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        Err(anyhow::anyhow!("HTTP 404 Not Found"))
                    } else {
                        Ok("recovered")
                    }
                }
            },
        )
        .await;
    // With a single account and NotFound, no second untried account exists so it stops after 1 attempt
    // without poisoning DriveDenied.
    assert!(res.is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let snap = pool.get_account_health_snapshots(std::slice::from_ref(&acc_nf));
    assert_eq!(snap[0].status, "healthy");
    assert!(snap[0].denied_drives.is_empty());

    // max_attempt_cap == 0 clamps to 1 attempt.
    let acc_zero_cap = make_acc("zero-cap", false);
    let zero_calls = Arc::new(AtomicUsize::new(0));
    let zero_clone = zero_calls.clone();
    let _ = pool
        .execute_pooled(
            std::slice::from_ref(&acc_zero_cap),
            PooledCallOptions {
                pool_key: "k-zero-cap",
                strategy: PoolScheduleStrategy::Failover,
                cooldown_base_secs: 5,
                drive_id: "d1",
                max_attempt_cap: 0,
                require_writable: false,
                record_drive_denied: false,
                empty_pool_msg: "empty",
                download_quota_file_id: None,
                control: None,
            },
            move |_| {
                let c = zero_clone.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    Err::<(), _>(anyhow::anyhow!("HTTP 503"))
                }
            },
        )
        .await
        .unwrap_err();
    assert_eq!(zero_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn test_calibration_ramp_ladder_non_finite_window_and_rl_boundary() {
    assert_eq!(RampUpCalibrator::next_ramp_step(0, 0), 1);
    assert_eq!(RampUpCalibrator::next_ramp_step(1, 16), 4);
    assert_eq!(RampUpCalibrator::next_ramp_step(4, 16), 8);
    assert_eq!(RampUpCalibrator::next_ramp_step(8, 16), 12);
    assert_eq!(RampUpCalibrator::next_ramp_step(12, 16), 16);
    assert_eq!(RampUpCalibrator::next_ramp_step(16, 200), 32);
    assert_eq!(RampUpCalibrator::next_ramp_step(32, 200), 64);
    assert_eq!(RampUpCalibrator::next_ramp_step(64, 200), 96);
    assert_eq!(RampUpCalibrator::next_ramp_step(96, 200), 144);
    assert_eq!(RampUpCalibrator::next_ramp_step(144, 200), 200);

    // Zero cap clamps to 1 and starts locked.
    let zero_cal = RampUpCalibrator::new_with_start(0, 0);
    assert_eq!(zero_cal.max_avail, 1);
    assert_eq!(zero_cal.current_workers, 1);
    assert!(zero_cal.locked);

    // Non-finite window_secs returns KeepMeasuring without advancing windows_seen.
    let mut cal = RampUpCalibrator::new_with_start(4, 32);
    assert_eq!(
        cal.evaluate_window(10_000, 10, f64::NAN, 0),
        RampDecision::KeepMeasuring
    );
    assert_eq!(
        cal.evaluate_window(10_000, 10, f64::INFINITY, 0),
        RampDecision::KeepMeasuring
    );
    assert_eq!(cal.windows_seen, 0);

    // 2 hits out of 100 pages (<3% and <6 hits) does not backoff; 3 hits out of 97 pages (=3%) does.
    assert_eq!(
        cal.evaluate_window(20_000, 100, 4.0, 2),
        RampDecision::ScaleUp(8)
    );
    assert_eq!(
        cal.evaluate_window(20_000, 97, 4.0, 3),
        RampDecision::BackoffAndLock(4)
    );
    assert_eq!(cal.finalize_calibration(100_000, 20.0), (4, true));

    // Zero-page window stalls; 2 consecutive stalls lock back to best_workers.
    let mut stall_cal = RampUpCalibrator::new_with_start(4, 16);
    assert_eq!(
        stall_cal.evaluate_window(2_000, 4, 4.0, 0),
        RampDecision::ScaleUp(8)
    );
    assert_eq!(
        stall_cal.evaluate_window(0, 0, 4.0, 0),
        RampDecision::KeepMeasuring
    );
    assert_eq!(
        stall_cal.evaluate_window(2_050, 4, 4.0, 0),
        RampDecision::PlateauLock(4)
    );
    assert_eq!(stall_cal.current_workers, 4);

    // Fast drive with windows_seen > 0 finalizes at reached stream count.
    let mut fast_cal = RampUpCalibrator::new_with_start(4, 16);
    assert_eq!(
        fast_cal.evaluate_window(2_000, 4, 4.0, 0),
        RampDecision::ScaleUp(8)
    );
    assert_eq!(fast_cal.finalize_calibration(2_000, 6.0), (8, true));
}

#[test]
fn test_secret_redaction_for_service_account_debug_and_proxy_urls() {
    let parsed = ParsedServiceAccountJson {
        client_email: "sa@demo.iam.gserviceaccount.com".into(),
        private_key: "-----BEGIN PRIVATE KEY-----\nSUPER_SECRET_PEM\n-----END PRIVATE KEY-----"
            .into(),
        project_id: "demo-proj".into(),
        token_uri: "https://oauth2.googleapis.com/token".into(),
        client_id: "123456".into(),
    };
    let dbg = format!("{:?}", parsed);
    assert!(dbg.contains("[REDACTED]"));
    assert!(!dbg.contains("SUPER_SECRET_PEM"));

    let empty_key = ParsedServiceAccountJson {
        client_email: "sa@demo.iam.gserviceaccount.com".into(),
        private_key: String::new(),
        project_id: String::new(),
        token_uri: String::new(),
        client_id: String::new(),
    };
    assert!(!format!("{:?}", empty_key).contains("[REDACTED]"));

    // Proxy validation errors must never echo proxy credentials or query strings.
    let hub = GoogleDriveHub::new("", 50.0).unwrap();
    let err = hub
        .prepare_reconfigure(
            "http://alice:proxy_secret_pw@127.0.0.1:8080/path?token=leak_me#frag",
            50.0,
            true,
            &[],
        )
        .err()
        .expect("private loopback proxy must be rejected when block_private_outbound=true");
    let msg = format!("{:#}", err);
    assert!(!msg.contains("proxy_secret_pw"));
    assert!(!msg.contains("leak_me"));
    assert!(msg.contains("***@127.0.0.1:8080"));

    // Malformed proxy URLs containing credentials also redact userinfo.
    let malformed = crate::gdrive::transport::redact_url_for_display(
        "http://bob:raw_secret@bad host:99999/p?key=secret_q#frag",
    );
    assert!(!malformed.contains("raw_secret"));
    assert!(!malformed.contains("secret_q"));
    assert!(malformed.contains("http://***@bad host:99999/p"));
}

#[tokio::test]
async fn test_credential_rotation_auto_invalidates_token_and_auth_dead_clears_all_caches() {
    let token_hits = Arc::new(AtomicUsize::new(0));
    let token_hits_srv = token_hits.clone();
    let fail_401 = Arc::new(AtomicBool::new(false));
    let fail_401_srv = fail_401.clone();

    let app = Router::new().route(
        "/token",
        post(move || {
            let hits = token_hits_srv.clone();
            let fail = fail_401_srv.clone();
            async move {
                let n = hits.fetch_add(1, Ordering::SeqCst) + 1;
                if fail.load(Ordering::SeqCst) {
                    (
                        StatusCode::BAD_REQUEST,
                        Json(json!({
                            "error": "invalid_grant",
                            "error_description": "REFRESH_TOKEN_SECRET_ECHO"
                        })),
                    )
                        .into_response()
                } else {
                    (
                        StatusCode::OK,
                        Json(json!({
                            "access_token": format!("tok-{}", n),
                            "expires_in": 3600
                        })),
                    )
                        .into_response()
                }
            }
        }),
    );

    let base = spawn_axum_mock_server(app).await;
    let hub = GoogleDriveHub::new_with_base_urls("", 50.0, &base, &base).unwrap();
    let mut acc = make_acc("rot-oauth", true);
    acc.refresh_token = "refresh-v1".into();

    let t1 = hub.auth().get_access_token(&acc, false).await.unwrap();
    assert_eq!(t1, "tok-1");
    assert_eq!(token_hits.load(Ordering::SeqCst), 1);

    // Same credentials hit the cache without a second network round-trip.
    let t1_cached = hub.auth().get_access_token(&acc, false).await.unwrap();
    assert_eq!(t1_cached, "tok-1");
    assert_eq!(token_hits.load(Ordering::SeqCst), 1);

    // Rotating refresh_token invalidates the cached token automatically even when force_refresh=false.
    acc.refresh_token = "refresh-v2".into();
    let t2 = hub.auth().get_access_token(&acc, false).await.unwrap();
    assert_eq!(t2, "tok-2");
    assert_eq!(token_hits.load(Ordering::SeqCst), 2);

    // Toggling read_only_lock also invalidates the cached token automatically.
    acc.read_only_lock = false;
    let t3 = hub.auth().get_access_token(&acc, false).await.unwrap();
    assert_eq!(t3, "tok-3");
    assert_eq!(token_hits.load(Ordering::SeqCst), 3);

    // HTTP 400 on forced refresh evicts any stale cached token and never echoes secret body.
    fail_401.store(true, Ordering::SeqCst);
    let err = hub.auth().get_access_token(&acc, true).await.unwrap_err();
    assert!(!err.to_string().contains("REFRESH_TOKEN_SECRET_ECHO"));
    assert!(!hub.inner.tokens.read().contains_key(&acc.id));

    // AuthDead pool error clears tokens, SA signing keys, and auth backoffs together.
    let sa = make_sa_account_with_token_uri("sa-dead-cache", true, String::new());
    fail_401.store(false, Ordering::SeqCst);
    hub.set_test_token_uri_override(format!("{}/token", base));
    hub.auth().get_access_token(&sa, true).await.unwrap();
    hub.inner.auth_backoffs.write().insert(
        sa.id.clone(),
        crate::gdrive::auth::AuthBackoffState {
            until: hub.inner.now() + Duration::from_secs(60),
            rate_limited: true,
        },
    );
    assert!(hub.inner.tokens.read().contains_key(&sa.id));
    assert!(hub.inner.sa_signing_keys.read().contains_key(&sa.id));
    assert!(hub.inner.auth_backoffs.read().contains_key(&sa.id));

    hub.pool()
        .record_pool_error(&sa.id, "d1", PoolErrorKind::AuthDead, 5, "HTTP 401");
    assert!(!hub.inner.tokens.read().contains_key(&sa.id));
    assert!(!hub.inner.sa_signing_keys.read().contains_key(&sa.id));
    assert!(!hub.inner.auth_backoffs.read().contains_key(&sa.id));
}

#[test]
fn test_backoff_clamping_pool_download_quota_cap_and_calibration_overflow_bounds() {
    let hub = GoogleDriveHub::new("", f64::INFINITY).unwrap();
    // Non-finite hub QPS normalizes to 0.5 QPS (2s interval).
    let mut acc = make_acc("inf-qps", true);
    acc.qps_limit = None;
    assert_eq!(
        hub.inner.effective_rate_interval(&acc),
        Duration::from_secs(2)
    );

    // DownloadQuota cooldown is capped at 300s even with u64::MAX cooldown_base_secs.
    hub.pool().record_pool_error(
        "acc-dl-cap",
        "d1",
        PoolErrorKind::DownloadQuota,
        u64::MAX,
        "downloadQuotaExceeded",
    );
    let snap = hub
        .pool()
        .get_account_health_snapshots(&[make_acc("acc-dl-cap", false)]);
    assert!(snap[0].cooldown_remaining_secs >= 295 && snap[0].cooldown_remaining_secs <= 300);

    // Round-robin and LeastInflight cursors at usize::MAX never overflow.
    let cands = vec![make_acc("rr-1", false), make_acc("rr-2", false)];
    {
        let mut pool = hub.inner.pool.lock();
        pool.rr_cursors.insert("k-max-rr".into(), usize::MAX);
        pool.rr_cursors.insert("k-max-li".into(), usize::MAX);
    }
    let excl = HashSet::new();
    assert!(hub
        .pool()
        .select_from_pool(
            "k-max-rr",
            PoolScheduleStrategy::RoundRobin,
            &cands,
            "d1",
            &excl,
            false
        )
        .is_some());
    assert!(hub
        .pool()
        .select_from_pool(
            "k-max-li",
            PoolScheduleStrategy::LeastInflight,
            &cands,
            "d1",
            &excl,
            false
        )
        .is_some());

    // Calibration stream caps and ramp steps never panic on usize::MAX inputs.
    assert_eq!(recommended_tree_stream_cap(usize::MAX, usize::MAX), 512);
    assert_eq!(
        recommended_meta_download_stream_cap(usize::MAX, usize::MAX),
        256
    );
    assert_eq!(auto_meta_download_streams(usize::MAX, usize::MAX, 0), 96);
    assert_eq!(recommended_cloud_write_stream_cap(usize::MAX), 12);
    assert_eq!(auto_cloud_write_streams(usize::MAX, 0), 8);
    assert_eq!(
        RampUpCalibrator::next_ramp_step(usize::MAX, usize::MAX),
        usize::MAX
    );

    let cal = RampUpCalibrator::new_with_start(4, 16);
    let (workers, finalized) = cal.finalize_calibration(usize::MAX, 2.0);
    assert!((1..=16).contains(&workers));
    assert!(finalized);

    // Error summary bounds oversized reason strings and rejects control characters in activation links.
    let long_reason = "r".repeat(200);
    let summary = extract_google_api_error_summary(
        &json!({ "error": { "status": long_reason } }).to_string(),
    )
    .unwrap();
    assert_eq!(summary.chars().count(), 64);
}
