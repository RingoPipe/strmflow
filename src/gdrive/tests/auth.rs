use super::helpers::*;
use crate::gdrive::*;
use crate::models::GoogleAuthType;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use serde_json::json;
use std::sync::atomic::AtomicUsize;

#[test]
fn test_service_account_json_parse_and_rs256_jwt_signing() {
    let pem = test_sa_private_key_pem();

    let raw_json = serde_json::to_string(&json!([
        {
            "type": "service_account",
            "project_id": "proj-alpha",
            "client_email": "sa1@proj-alpha.iam.gserviceaccount.com",
            "private_key": pem,
            "token_uri": "https://oauth2.googleapis.com/token"
        }
    ]))
    .unwrap();

    let parsed = crate::gdrive::parse_service_account_jsons(&raw_json).unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].project_id, "proj-alpha");

    let mut acc = make_acc("sa-1", true);
    acc.auth_type = GoogleAuthType::ServiceAccount;
    acc.email = parsed[0].client_email.clone();
    acc.sa_private_key = parsed[0].private_key.clone();
    acc.sa_project_id = parsed[0].project_id.clone();

    let jwt = crate::gdrive::sign_service_account_jwt(&acc, 1700000000).unwrap();
    let parts: Vec<&str> = jwt.split('.').collect();
    assert_eq!(parts.len(), 3);
    let claims_bytes = URL_SAFE_NO_PAD.decode(parts[1]).unwrap();
    let claims: serde_json::Value = serde_json::from_slice(&claims_bytes).unwrap();
    assert_eq!(claims["iss"], "sa1@proj-alpha.iam.gserviceaccount.com");
    assert_eq!(
        claims["scope"],
        "https://www.googleapis.com/auth/drive.readonly"
    );
    assert_eq!(claims["exp"], 1700003600);
}

#[tokio::test]
async fn test_single_flight_token_refresh_dedup_and_signing_key_cache() {
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = hits.clone();
    let base_url = spawn_mock_http_server(move |_| {
        let n = hits_srv.fetch_add(1, Ordering::SeqCst) + 1;
        (200, format!(r#"{{"access_token":"tok_{}"}}"#, n), 80)
    })
    .await;

    let pem1 = test_sa_private_key_pem().to_string();

    let mut acc = make_acc("sa-sf-1", true);
    acc.auth_type = GoogleAuthType::ServiceAccount;
    acc.email = "sa-sf-1@demo.iam.gserviceaccount.com".into();
    acc.sa_private_key = pem1;

    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    hub.set_test_token_uri_override(format!("{}/token", base_url));

    // 1. Concurrent cache misses must deduplicate to a single OAuth POST
    let mut tasks = Vec::new();
    for _ in 0..8 {
        let h = hub.clone();
        let a = acc.clone();
        tasks.push(tokio::spawn(async move {
            h.auth().get_access_token(&a, false).await.unwrap()
        }));
    }
    for t in tasks {
        assert_eq!(t.await.unwrap(), "tok_1");
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "concurrent cache misses should trigger only 1 token POST"
    );
    assert!(
        hub.inner.sa_signing_keys.read().contains_key(&acc.id),
        "RSA signing key should be cached after first SA refresh"
    );

    // 2. Concurrent forced refreshes (e.g. simultaneous 401s) must also deduplicate
    let mut force_tasks = Vec::new();
    for _ in 0..8 {
        let h = hub.clone();
        let a = acc.clone();
        force_tasks.push(tokio::spawn(async move {
            h.auth().get_access_token(&a, true).await.unwrap()
        }));
    }
    for t in force_tasks {
        assert_eq!(t.await.unwrap(), "tok_2");
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "concurrent forced refreshes should trigger only 1 additional token POST"
    );

    // 3. Cache invalidation and health reset clear both tokens and cached signing keys
    hub.invalidate_account_cache(&acc.id);
    assert!(!hub.inner.tokens.read().contains_key(&acc.id));
    assert!(!hub.inner.sa_signing_keys.read().contains_key(&acc.id));

    assert_eq!(
        hub.auth().get_access_token(&acc, false).await.unwrap(),
        "tok_3"
    );
    assert!(hub.inner.sa_signing_keys.read().contains_key(&acc.id));

    hub.reset_accounts_health(&[acc.id.clone()]);
    assert!(!hub.inner.tokens.read().contains_key(&acc.id));
    assert!(!hub.inner.sa_signing_keys.read().contains_key(&acc.id));
}

#[tokio::test]
async fn test_get_access_token_spawn_blocking_error_and_retry_releases_lock() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_srv = attempts.clone();
    let base_url = spawn_mock_http_server(move |_| {
        let n = attempts_srv.fetch_add(1, Ordering::SeqCst) + 1;
        if n == 1 {
            (500, r#"{"error":"server_error"}"#.to_string(), 10)
        } else {
            (
                200,
                format!(r#"{{"access_token":"recovered_tok_{}"}}"#, n),
                10,
            )
        }
    })
    .await;

    // 1. Invalid PKCS#8 PEM fails inside spawn_blocking, propagates error, and releases lock.
    let mut acc = make_acc("sa-err-retry", true);
    acc.auth_type = GoogleAuthType::ServiceAccount;
    acc.email = "sa-err-retry@demo.iam.gserviceaccount.com".into();
    acc.sa_private_key = "-----BEGIN PRIVATE KEY-----\nINVALID\n-----END PRIVATE KEY-----".into();

    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    hub.set_test_token_uri_override(format!("{}/token", base_url));
    let err = hub
        .auth()
        .get_access_token(&acc, false)
        .await
        .expect_err("invalid PKCS#8 PEM must fail");
    assert!(
        err.to_string().contains("PKCS#8"),
        "unexpected error message: {}",
        err
    );
    assert_eq!(
        attempts.load(Ordering::SeqCst),
        0,
        "invalid PEM must fail before hitting token endpoint"
    );

    // 2. Replace with a valid RSA key; first HTTP call returns 500 and releases lock cleanly.
    acc.sa_private_key = test_sa_private_key_pem().to_string();

    let http_err = hub
        .auth()
        .get_access_token(&acc, false)
        .await
        .expect_err("500 token endpoint response must return Err");
    assert!(
        http_err.to_string().contains("500"),
        "expected HTTP 500 error, got: {}",
        http_err
    );
    assert_eq!(attempts.load(Ordering::SeqCst), 1);

    // 3. Subsequent retry acquires the released lock and succeeds.
    let tok = hub
        .auth()
        .get_access_token(&acc, false)
        .await
        .expect("retry after transient error must succeed");
    assert_eq!(tok, "recovered_tok_2");
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn test_get_access_token_rejects_disallowed_token_uri_and_redacts_upstream_error_body() {
    // 1. Direct validator checks
    assert_eq!(
        crate::models::validate_google_token_uri("").unwrap(),
        "https://oauth2.googleapis.com/token"
    );
    assert_eq!(
        crate::models::validate_google_token_uri("https://oauth2.googleapis.com/token").unwrap(),
        "https://oauth2.googleapis.com/token"
    );
    assert_eq!(
        crate::models::validate_google_token_uri("https://accounts.google.com/o/oauth2/token")
            .unwrap(),
        "https://accounts.google.com/o/oauth2/token"
    );
    for bad in [
        "http://oauth2.googleapis.com/token",
        "https://oauth2.googleapis.com/token?extra=1",
        "https://oauth2.googleapis.com.evil.example/token",
        "http://127.0.0.1:8080/token",
        "https://127.0.0.1/token",
        "http://10.0.0.1/token",
        "http://192.168.1.10/token",
        "http://169.254.169.254/latest/meta-data/",
        "http://metadata.google.internal/computeMetadata/v1/",
    ] {
        assert!(
            crate::models::validate_google_token_uri(bad).is_err(),
            "expected token_uri to be rejected: {}",
            bad
        );
    }

    // 2. Runtime re-validation in get_access_token blocks persisted malicious sa_token_uri
    // without touching the mock server.
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = hits.clone();
    let base_url = spawn_mock_http_server(move |_| {
        hits_srv.fetch_add(1, Ordering::SeqCst);
        (
            400,
            r#"{"error":"invalid_grant","secret":"INTERNAL_METADATA_SECRET_LEAK_MARKER"}"#
                .to_string(),
            0,
        )
    })
    .await;

    let hub = GoogleDriveHub::new("", 20.0).unwrap();
    for disallowed_uri in [
        format!("{}/token", base_url),
        "http://10.0.0.5:8080/token".to_string(),
        "http://169.254.169.254/latest/meta-data/".to_string(),
        "http://metadata.google.internal/computeMetadata/v1/".to_string(),
    ] {
        let acc = make_sa_account_with_token_uri("sa-disallowed", true, disallowed_uri.clone());
        let err = hub
            .auth()
            .get_access_token(&acc, true)
            .await
            .expect_err("disallowed sa_token_uri must be rejected at runtime");
        assert!(
            err.to_string()
                .contains("Disallowed Service Account token_uri"),
            "unexpected error for {}: {}",
            disallowed_uri,
            err
        );
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "disallowed sa_token_uri must never reach outbound HTTP server"
    );

    // 3. Upstream non-success response bodies must NOT be echoed in returned errors,
    // while still preserving HTTP status and AuthDead classification.
    hub.set_test_token_uri_override(format!("{}/token", base_url));
    let valid_acc = make_sa_account_with_token_uri("sa-redact", true, String::new());
    let err = hub
        .auth()
        .get_access_token(&valid_acc, true)
        .await
        .expect_err("400 response must fail");
    let err_msg = err.to_string();
    assert!(
        err_msg.contains("400"),
        "error should retain HTTP status code, got: {}",
        err_msg
    );
    assert!(
        !err_msg.contains("INTERNAL_METADATA_SECRET_LEAK_MARKER"),
        "raw upstream body must not be echoed in token error: {}",
        err_msg
    );
    assert!(
        !err_msg.contains("invalid_grant"),
        "raw upstream JSON must not be echoed in token error: {}",
        err_msg
    );
    assert_eq!(
        crate::gdrive::classify_error(&err_msg),
        PoolErrorKind::AuthDead,
        "400 token refresh failure must still classify as AuthDead"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn test_oauth_refresh_without_test_token_uri_override_does_not_deadlock() {
    use axum::routing::post;
    use axum::Router;

    let token_app = Router::new().route(
        "/token",
        post(|| async {
            axum::Json(serde_json::json!({
                "access_token": "oauth-base-token",
                "expires_in": 3600
            }))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, token_app).await;
    });

    // Do NOT call set_test_token_uri_override so test_token_uri_override remains None
    // and the fallback path calls self.oauth_url("/token") after releasing self.state.lock().
    let hub =
        GoogleDriveHub::new_with_base_urls("", 10.0, "", &format!("http://{}", addr)).unwrap();
    let mut acc = make_acc("oauth-no-override", true);
    acc.client_id = "test-client-id".to_string();
    acc.client_secret = "test-client-secret".to_string();
    acc.refresh_token = "test-refresh-token".to_string();

    let token = tokio::time::timeout(
        Duration::from_secs(5),
        hub.auth().get_access_token(&acc, true),
    )
    .await
    .expect("OAuth token refresh must not self-deadlock when test_token_uri_override is None")
    .expect("OAuth token refresh against injected oauth_base_url should succeed");
    assert_eq!(token, "oauth-base-token");
}

#[tokio::test]
async fn test_get_access_token_controlled_aborts_waiting_lock_and_stalled_response() {
    use axum::routing::post;
    use axum::Router;

    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let entered_srv = Arc::clone(&entered);
    let release_srv = Arc::clone(&release);

    let token_app = Router::new().route(
        "/token",
        post(move || {
            let entered = Arc::clone(&entered_srv);
            let release = Arc::clone(&release_srv);
            async move {
                entered.notify_one();
                release.notified().await;
                axum::Json(serde_json::json!({
                    "access_token": "delayed-token",
                    "expires_in": 3600
                }))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, token_app).await;
    });

    let hub =
        GoogleDriveHub::new_with_base_urls("", 50.0, "", &format!("http://{}", addr)).unwrap();
    let mut acc = make_acc("oauth-cancel-lock", true);
    acc.client_id = "cid".to_string();
    acc.client_secret = "csec".to_string();
    acc.refresh_token = "rtok".to_string();

    let ctrl1 = Arc::new(crate::job_control::JobControl::new());
    let ctrl2 = Arc::new(crate::job_control::JobControl::new());
    let hub1 = hub.clone();
    let acc1 = acc.clone();
    let ctrl1_t = Arc::clone(&ctrl1);
    let h1 = tokio::spawn(async move {
        let abort_ctx = RequestAbortCtx::from_control(Some(ctrl1_t.as_ref()));
        hub1.auth()
            .get_access_token_controlled(&acc1, true, Some(abort_ctx))
            .await
    });

    entered.notified().await;

    // Second caller blocks on the per-account token lock and aborts promptly on cancel.
    let hub2 = hub.clone();
    let acc2 = acc.clone();
    let ctrl2_t = Arc::clone(&ctrl2);
    let started2 = Instant::now();
    let h2 = tokio::spawn(async move {
        let abort_ctx = RequestAbortCtx::from_control(Some(ctrl2_t.as_ref()));
        hub2.auth()
            .get_access_token_controlled(&acc2, true, Some(abort_ctx))
            .await
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    ctrl2.cancel();
    let res2 = tokio::time::timeout(Duration::from_secs(2), h2)
        .await
        .expect("lock waiter must abort promptly")
        .unwrap()
        .unwrap();
    assert!(matches!(res2, ControlledTokenOutcome::Aborted(_)));
    assert!(started2.elapsed() < Duration::from_secs(2));

    // First caller stalled on HTTP token response also aborts promptly on cancel.
    let started1 = Instant::now();
    ctrl1.cancel();
    let res1 = tokio::time::timeout(Duration::from_secs(2), h1)
        .await
        .expect("in-flight token refresh must abort promptly")
        .unwrap()
        .unwrap();
    assert!(matches!(res1, ControlledTokenOutcome::Aborted(_)));
    assert!(started1.elapsed() < Duration::from_secs(2));

    release.notify_one();
}

#[tokio::test]
async fn test_controlled_patch_post_delete_abort_during_retry_backoff() {
    use axum::http::StatusCode;
    use axum::routing::{delete, patch, post};
    use axum::Router;

    let hits = Arc::new(AtomicUsize::new(0));
    let hit_notify = Arc::new(tokio::sync::Notify::new());
    let h_patch = Arc::clone(&hits);
    let n_patch = Arc::clone(&hit_notify);
    let h_post = Arc::clone(&hits);
    let n_post = Arc::clone(&hit_notify);
    let h_del = Arc::clone(&hits);
    let n_del = Arc::clone(&hit_notify);
    let app = Router::new()
        .route(
            "/patch",
            patch(move || {
                h_patch.fetch_add(1, Ordering::SeqCst);
                n_patch.notify_one();
                async { (StatusCode::SERVICE_UNAVAILABLE, "unavailable") }
            }),
        )
        .route(
            "/post",
            post(move || {
                h_post.fetch_add(1, Ordering::SeqCst);
                n_post.notify_one();
                async { (StatusCode::SERVICE_UNAVAILABLE, "unavailable") }
            }),
        )
        .route(
            "/del",
            delete(move || {
                h_del.fetch_add(1, Ordering::SeqCst);
                n_del.notify_one();
                async { (StatusCode::SERVICE_UNAVAILABLE, "unavailable") }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{}", addr);

    let hub = GoogleDriveHub::new_with_base_urls("", 100.0, &base, &base).unwrap();
    hub.set_retry_backoff_ms(10_000);

    for (label, path) in [("patch", "/patch"), ("post", "/post"), ("del", "/del")] {
        let mut acc = make_acc(&format!("ctrl-{}", label), true);
        acc.read_only_lock = false;
        hub.seed_test_access_token(&acc.id, &format!("tok-{}", label));

        let ctrl = Arc::new(crate::job_control::JobControl::new());
        let ctrl_c = Arc::clone(&ctrl);
        let notify_c = Arc::clone(&hit_notify);
        tokio::spawn(async move {
            notify_c.notified().await;
            tokio::time::sleep(Duration::from_millis(20)).await;
            ctrl_c.cancel();
        });
        let started = Instant::now();
        let url = format!("{}{}", base, path);
        let body = serde_json::json!({"ok": true});
        let abort_ctx = RequestAbortCtx::from_control(Some(ctrl.as_ref()));
        let outcome = match label {
            "patch" => hub
                .inner
                .patch_json_with_retry_controlled(&acc, &url, &[], &body, Some(abort_ctx))
                .await
                .expect("cancelled patch returns ControlledJsonOutcome::Aborted"),
            "post" => hub
                .inner
                .post_json_with_retry_controlled(&acc, &url, &[], &body, Some(abort_ctx))
                .await
                .expect("cancelled post returns ControlledJsonOutcome::Aborted"),
            _ => hub
                .inner
                .delete_generic_with_retry_controlled(&acc, &url, &[], Some(abort_ctx))
                .await
                .expect("cancelled delete returns ControlledJsonOutcome::Aborted"),
        };
        assert!(
            matches!(
                outcome,
                ControlledJsonOutcome::Aborted(AbortReason::UserCancelled)
            ),
            "{} must return Aborted(UserCancelled) on cancel",
            label
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{} must abort retry backoff promptly (elapsed {:?})",
            label,
            started.elapsed()
        );
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        3,
        "each verb should execute only its first attempt before backoff cancel"
    );
}

#[tokio::test]
async fn test_get_access_token_honors_expires_in_and_default_fallback_ttl() {
    use axum::extract::State as AxState;
    use axum::response::IntoResponse;
    use axum::routing::post;

    #[derive(Clone, Default)]
    struct TtlState {
        hits: Arc<AtomicUsize>,
        mode: Arc<Mutex<String>>,
    }

    async fn handle_token(AxState(st): AxState<TtlState>) -> impl IntoResponse {
        let hit = st.hits.fetch_add(1, Ordering::SeqCst) + 1;
        let mode = st.mode.lock().clone();
        match mode.as_str() {
            "short" => axum::Json(serde_json::json!({
                "access_token": format!("short-tok-{}", hit),
                "expires_in": 30
            })),
            "absent" => axum::Json(serde_json::json!({
                "access_token": format!("absent-tok-{}", hit)
            })),
            "huge" => axum::Json(serde_json::json!({
                "access_token": format!("huge-tok-{}", hit),
                "expires_in": u64::MAX
            })),
            _ => axum::Json(serde_json::json!({
                "access_token": format!("long-tok-{}", hit),
                "expires_in": 3600
            })),
        }
    }

    let state = TtlState::default();
    let router = axum::Router::new()
        .route("/token", post(handle_token))
        .with_state(state.clone());
    let base_url = spawn_axum_mock_server(router).await;

    let hub = GoogleDriveHub::new("", 50.0).unwrap();
    hub.set_test_token_uri_override(format!("{}/token", base_url));

    // Short expires_in within the safety margin expires immediately so the next call refreshes.
    *state.mode.lock() = "short".to_string();
    let short_acc = make_sa_account_with_token_uri("sa-ttl-short", true, String::new());
    let first = hub
        .auth()
        .get_access_token(&short_acc, false)
        .await
        .unwrap();
    let second = hub
        .auth()
        .get_access_token(&short_acc, false)
        .await
        .unwrap();
    assert_eq!(first, "short-tok-1");
    assert_eq!(second, "short-tok-2");
    assert_eq!(state.hits.load(Ordering::SeqCst), 2);

    // Absent expires_in falls back to DEFAULT_TOKEN_TTL_SECS (2400s) and caches subsequent calls.
    state.hits.store(0, Ordering::SeqCst);
    *state.mode.lock() = "absent".to_string();
    let absent_acc = make_sa_account_with_token_uri("sa-ttl-absent", true, String::new());
    let a1 = hub
        .auth()
        .get_access_token(&absent_acc, false)
        .await
        .unwrap();
    let a2 = hub
        .auth()
        .get_access_token(&absent_acc, false)
        .await
        .unwrap();
    assert_eq!(a1, "absent-tok-1");
    assert_eq!(a2, "absent-tok-1");
    assert_eq!(state.hits.load(Ordering::SeqCst), 1);
    {
        let tokens = hub.inner.tokens.read();
        let cached = tokens.get(&absent_acc.id).unwrap();
        let ttl = cached
            .expires_at
            .saturating_duration_since(cached.obtained_at);
        assert_eq!(ttl, Duration::from_secs(DEFAULT_TOKEN_TTL_SECS));
    }

    // Standard expires_in (3600s) stores expires_at = obtained_at + (3600 - margin).
    state.hits.store(0, Ordering::SeqCst);
    *state.mode.lock() = "long".to_string();
    let long_acc = make_sa_account_with_token_uri("sa-ttl-long", true, String::new());
    let l1 = hub.auth().get_access_token(&long_acc, false).await.unwrap();
    let l2 = hub.auth().get_access_token(&long_acc, false).await.unwrap();
    assert_eq!(l1, "long-tok-1");
    assert_eq!(l2, "long-tok-1");
    assert_eq!(state.hits.load(Ordering::SeqCst), 1);
    {
        let tokens = hub.inner.tokens.read();
        let cached = tokens.get(&long_acc.id).unwrap();
        let ttl = cached
            .expires_at
            .saturating_duration_since(cached.obtained_at);
        assert_eq!(
            ttl,
            Duration::from_secs(3600 - TOKEN_EXPIRY_SAFETY_MARGIN_SECS)
        );
    }

    // Unbounded expires_in (e.g. u64::MAX) is clamped to MAX_TOKEN_TTL_SECS and never panics Instant::add.
    state.hits.store(0, Ordering::SeqCst);
    *state.mode.lock() = "huge".to_string();
    let huge_acc = make_sa_account_with_token_uri("sa-ttl-huge", true, String::new());
    let h1 = hub.auth().get_access_token(&huge_acc, false).await.unwrap();
    assert_eq!(h1, "huge-tok-1");
    {
        let tokens = hub.inner.tokens.read();
        let cached = tokens.get(&huge_acc.id).unwrap();
        let ttl = cached
            .expires_at
            .saturating_duration_since(cached.obtained_at);
        assert_eq!(
            ttl,
            Duration::from_secs(MAX_TOKEN_TTL_SECS - TOKEN_EXPIRY_SAFETY_MARGIN_SECS)
        );
    }

    // Direct CachedToken::new with an overflowing Duration falls back cleanly instead of panicking.
    let now = Instant::now();
    let overflow_tok = CachedToken::new("overflow".to_string(), now, Duration::MAX);
    assert_eq!(
        overflow_tok.expires_at.saturating_duration_since(now),
        Duration::from_secs(DEFAULT_TOKEN_TTL_SECS)
    );
}

#[tokio::test]
async fn test_get_access_token_429_retry_after_cooldown_and_concurrent_backoff() {
    use axum::extract::State as AxState;
    use axum::http::{HeaderMap, HeaderValue, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::post;

    #[derive(Clone, Default)]
    struct RlState {
        hits: Arc<AtomicUsize>,
        allow_success: Arc<AtomicBool>,
    }

    async fn handle_token(AxState(st): AxState<RlState>) -> impl IntoResponse {
        let hit = st.hits.fetch_add(1, Ordering::SeqCst) + 1;
        if !st.allow_success.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(40)).await;
            let mut headers = HeaderMap::new();
            headers.insert(
                axum::http::header::RETRY_AFTER,
                HeaderValue::from_static("10"),
            );
            return (
                StatusCode::TOO_MANY_REQUESTS,
                headers,
                r#"{"error":"rate_limit_exceeded"}"#.to_string(),
            );
        }
        (
            StatusCode::OK,
            HeaderMap::new(),
            format!(
                r#"{{"access_token":"recovered-{}","expires_in":3600}}"#,
                hit
            ),
        )
    }

    let state = RlState::default();
    let router = axum::Router::new()
        .route("/token", post(handle_token))
        .with_state(state.clone());
    let base_url = spawn_axum_mock_server(router).await;

    let hub = GoogleDriveHub::new("", 50.0).unwrap();
    hub.set_test_token_uri_override(format!("{}/token", base_url));
    hub.set_retry_after_cap(Duration::from_millis(180));
    let acc = make_sa_account_with_token_uri("sa-429-backoff", true, String::new());

    // Concurrent callers during a 429 window fire only one token request and honor Retry-After.
    let mut tasks = Vec::new();
    for _ in 0..6 {
        let h = hub.clone();
        let a = acc.clone();
        tasks.push(tokio::spawn(async move {
            h.auth().get_access_token(&a, false).await
        }));
    }
    for t in tasks {
        let err = t
            .await
            .unwrap()
            .expect_err("concurrent callers during 429 backoff must fail");
        assert_eq!(
            crate::gdrive::classify_error(&err.to_string()),
            PoolErrorKind::RateLimited
        );
    }
    assert_eq!(
        state.hits.load(Ordering::SeqCst),
        1,
        "queued callers must not hammer /token during active 429 backoff"
    );
    assert!(
        hub.account_cooldown_until(&acc.id)
            .is_some_and(|until| until > Instant::now()),
        "429 Retry-After must set account cooldown"
    );

    // Once the capped Retry-After window expires, token refresh resumes and succeeds.
    state.allow_success.store(true, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(220)).await;
    let tok = hub
        .auth()
        .get_access_token(&acc, false)
        .await
        .expect("token refresh must succeed after 429 backoff expires");
    assert_eq!(tok, "recovered-2");
    assert_eq!(state.hits.load(Ordering::SeqCst), 2);
}
