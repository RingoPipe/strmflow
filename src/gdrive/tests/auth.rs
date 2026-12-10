use super::helpers::*;
use crate::gdrive::*;
use crate::models::GoogleAuthType;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use rsa::pkcs8::EncodePrivateKey;
use rsa::RsaPrivateKey;
use serde_json::json;
use std::sync::atomic::AtomicUsize;

#[test]
fn test_service_account_json_parse_and_rs256_jwt_signing() {
    let mut rng = rand::thread_rng();
    let pk = RsaPrivateKey::new(&mut rng, 2048).unwrap();
    let pem = pk
        .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
        .unwrap()
        .to_string();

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

    let parsed = GoogleDriveHub::parse_service_account_jsons(&raw_json).unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].project_id, "proj-alpha");

    let mut acc = make_acc("sa-1", true);
    acc.auth_type = GoogleAuthType::ServiceAccount;
    acc.email = parsed[0].client_email.clone();
    acc.sa_private_key = parsed[0].private_key.clone();
    acc.sa_project_id = parsed[0].project_id.clone();

    let jwt = GoogleDriveHub::sign_service_account_jwt(&acc, 1700000000).unwrap();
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

    let mut rng = rand::thread_rng();
    let pk1 = RsaPrivateKey::new(&mut rng, 2048).unwrap();
    let pem1 = pk1
        .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
        .unwrap()
        .to_string();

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
            h.get_access_token(&a, false).await.unwrap()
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
        hub.state.lock().sa_signing_keys.contains_key(&acc.id),
        "RSA signing key should be cached after first SA refresh"
    );

    // 2. Concurrent forced refreshes (e.g. simultaneous 401s) must also deduplicate
    let mut force_tasks = Vec::new();
    for _ in 0..8 {
        let h = hub.clone();
        let a = acc.clone();
        force_tasks.push(tokio::spawn(async move {
            h.get_access_token(&a, true).await.unwrap()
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
    {
        let guard = hub.state.lock();
        assert!(!guard.tokens.contains_key(&acc.id));
        assert!(!guard.sa_signing_keys.contains_key(&acc.id));
    }

    assert_eq!(hub.get_access_token(&acc, false).await.unwrap(), "tok_3");
    assert!(hub.state.lock().sa_signing_keys.contains_key(&acc.id));

    hub.reset_accounts_health(&[acc.id.clone()]);
    {
        let guard = hub.state.lock();
        assert!(!guard.tokens.contains_key(&acc.id));
        assert!(!guard.sa_signing_keys.contains_key(&acc.id));
    }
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
    let mut rng = rand::thread_rng();
    let pk = RsaPrivateKey::new(&mut rng, 2048).unwrap();
    acc.sa_private_key = pk
        .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
        .unwrap()
        .to_string();

    let http_err = hub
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
        GoogleDriveHub::classify_error(&err_msg),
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

    let token = tokio::time::timeout(Duration::from_secs(5), hub.get_access_token(&acc, true))
        .await
        .expect("OAuth token refresh must not self-deadlock when test_token_uri_override is None")
        .expect("OAuth token refresh against injected oauth_base_url should succeed");
    assert_eq!(token, "oauth-base-token");
}
