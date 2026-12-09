use super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use chrono::Utc;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn test_pool_accounts_bounds_probe_concurrency() {
    use rsa::pkcs8::EncodePrivateKey;
    use rsa::RsaPrivateKey;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_seen = Arc::new(AtomicUsize::new(0));
    let total_hits = Arc::new(AtomicUsize::new(0));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock oauth token server");
    let addr = listener.local_addr().expect("mock oauth addr");

    let in_flight_srv = Arc::clone(&in_flight);
    let max_seen_srv = Arc::clone(&max_seen);
    let total_hits_srv = Arc::clone(&total_hits);
    let server_task = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let in_flight_c = Arc::clone(&in_flight_srv);
            let max_seen_c = Arc::clone(&max_seen_srv);
            let total_hits_c = Arc::clone(&total_hits_srv);
            tokio::spawn(async move {
                let cur = in_flight_c.fetch_add(1, Ordering::SeqCst) + 1;
                max_seen_c.fetch_max(cur, Ordering::SeqCst);
                let hit = total_hits_c.fetch_add(1, Ordering::SeqCst) + 1;

                let mut buf = [0u8; 4096];
                let _ =
                    tokio::time::timeout(Duration::from_millis(200), stream.read(&mut buf)).await;

                tokio::time::sleep(Duration::from_millis(60)).await;

                let body = format!(r#"{{"access_token":"pool_tok_{}"}}"#, hit);
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
                in_flight_c.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "pool-probe-admin-token".into();
    let state = build_test_api_state(tmp.path(), &cfg);

    // Generate one RSA key and reuse it across 24 distinct Service Account records
    // (> POOL_ACCOUNT_TEST_CONCURRENCY = 16) to trigger queueing under the semaphore.
    let mut rng = rand::thread_rng();
    let pk = RsaPrivateKey::new(&mut rng, 2048).expect("generate test RSA key");
    let pem = pk
        .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
        .expect("encode PKCS#8 PEM")
        .to_string();

    state
        .coord
        .gdrive
        .set_test_token_uri_override(format!("http://{}/token", addr));

    let account_count = POOL_ACCOUNT_TEST_CONCURRENCY + 8;
    let mut account_ids = Vec::with_capacity(account_count);
    for i in 0..account_count {
        let acc_id = format!("sa-probe-bound-{}", i);
        let acc = GoogleAccount {
            id: acc_id.clone(),
            name: format!("SA Probe {}", i),
            email: format!("sa-probe-{}@demo.iam.gserviceaccount.com", i),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: pem.clone(),
            sa_project_id: "proj-test".to_string(),
            sa_token_uri: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            oauth_scopes: String::new(),
            created_at: Utc::now(),
        };
        state
            .coord
            .db
            .upsert_account(&acc)
            .await
            .expect("insert test SA account");
        account_ids.push(acc_id);
    }

    let pool = AccountPool {
        id: "pool-bounded-probe".to_string(),
        name: "Bounded Probe Pool".to_string(),
        description: String::new(),
        account_ids,
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 16,
        cooldown_base_secs: 30,
        created_at: Utc::now(),
    };
    state
        .coord
        .db
        .upsert_pool(&pool)
        .await
        .expect("insert test pool");

    let mut app = build_router(state.clone());
    let req = Request::builder()
        .method("POST")
        .uri("/api/pools/pool-bounded-probe/test")
        .header(header::AUTHORIZATION, "Bearer pool-probe-admin-token")
        .body(Body::empty())
        .expect("build pool test request");

    let resp = tower::Service::call(&mut app, req)
        .await
        .expect("call POST /api/pools/:id/test");
    assert_eq!(resp.status(), StatusCode::OK);

    let body = read_json_body(resp).await;
    assert_eq!(body["pool_id"], "pool-bounded-probe");
    assert_eq!(body["total"], account_count);
    assert_eq!(body["ok_count"], account_count);
    assert_eq!(total_hits.load(Ordering::SeqCst), account_count);

    let observed_max = max_seen.load(Ordering::SeqCst);
    assert!(
        observed_max <= POOL_ACCOUNT_TEST_CONCURRENCY,
        "concurrent pool probe token refreshes ({}) must not exceed POOL_ACCOUNT_TEST_CONCURRENCY ({})",
        observed_max,
        POOL_ACCOUNT_TEST_CONCURRENCY
    );
    assert!(
        observed_max >= 2,
        "pool probe should execute concurrently (observed max {})",
        observed_max
    );
    assert_eq!(in_flight.load(Ordering::SeqCst), 0);

    server_task.abort();
}

#[tokio::test]
async fn test_pool_probe_api_omits_upstream_token_error_body() {
    use axum::routing::post;
    use rsa::pkcs8::EncodePrivateKey;
    use rsa::RsaPrivateKey;
    use tower::ServiceExt;

    let mock_router = Router::new().route(
        "/token",
        post(|| async {
            (
                StatusCode::UNAUTHORIZED,
                r#"{"error":"invalid_grant","secret_leak":"UPSTREAM_SENSITIVE_BODY_MARKER"}"#,
            )
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock token server");
    let addr = listener.local_addr().expect("mock token server addr");
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_router).await;
    });

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "redact-probe-token".into();
    let state = build_test_api_state(tmp.path(), &cfg);
    state
        .coord
        .gdrive
        .set_test_token_uri_override(format!("http://{}/token", addr));

    let mut rng = rand::thread_rng();
    let pk = RsaPrivateKey::new(&mut rng, 2048).expect("generate RSA key");
    let pem = pk
        .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
        .expect("encode PKCS#8 PEM")
        .to_string();

    let acc = GoogleAccount {
        id: "sa-redact-api".to_string(),
        name: "SA Redact API".to_string(),
        email: "sa-redact@demo.iam.gserviceaccount.com".to_string(),
        auth_type: GoogleAuthType::ServiceAccount,
        client_id: String::new(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: pem,
        sa_project_id: "proj-redact".to_string(),
        sa_token_uri: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: true,
        oauth_scopes: String::new(),
        created_at: Utc::now(),
    };
    state.coord.db.upsert_account(&acc).await.unwrap();
    let pool = AccountPool {
        id: "pool-redact-api".to_string(),
        name: "Redact Pool".to_string(),
        description: String::new(),
        account_ids: vec![acc.id.clone()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 4,
        cooldown_base_secs: 30,
        created_at: Utc::now(),
    };
    state.coord.db.upsert_pool(&pool).await.unwrap();

    let app = build_router(state.clone());
    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/pools/pool-redact-api/test")
                .header(header::AUTHORIZATION, "Bearer redact-probe-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = read_json_body(resp).await;
    let body_str = body.to_string();
    assert_eq!(body["ok_count"], 0);
    assert!(
        body_str.contains("401"),
        "pool probe error should preserve HTTP 401 status: {}",
        body_str
    );
    assert!(
        !body_str.contains("UPSTREAM_SENSITIVE_BODY_MARKER"),
        "API response must not leak raw upstream token response body: {}",
        body_str
    );

    server_handle.abort();
}
