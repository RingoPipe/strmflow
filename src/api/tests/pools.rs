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

    // Reuse the shared 2048-bit RSA key fixture across 24 distinct Service Account records
    // (> POOL_ACCOUNT_TEST_CONCURRENCY = 16) to trigger queueing under the semaphore.
    let pem = crate::gdrive::test_sa_private_key_pem().to_string();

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

    let pem = crate::gdrive::test_sa_private_key_pem().to_string();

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

#[tokio::test]
async fn test_pool_accounts_drop_and_shutdown_abort_probes_and_stop_health_mutations() {
    use axum::routing::post;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_c = Arc::clone(&hits);
    let (entered_tx, mut entered_rx) = tokio::sync::watch::channel(0usize);
    let (release_tx, release_rx) = tokio::sync::watch::channel(false);

    let mock_router = Router::new().route(
        "/token",
        post(move || {
            let hits = Arc::clone(&hits_c);
            let entered = entered_tx.clone();
            let mut rel = release_rx.clone();
            async move {
                let count = hits.fetch_add(1, Ordering::SeqCst) + 1;
                let _ = entered.send(count);
                let _ = rel.wait_for(|&v| v).await;
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    r#"{"error":"server_error"}"#,
                )
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock token server");
    let addr = listener.local_addr().expect("mock token addr");
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_router).await;
    });

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "pool-drop-token".into();
    let mut state = build_test_api_state(tmp.path(), &cfg);
    state
        .coord
        .gdrive
        .set_test_token_uri_override(format!("http://{}/token", addr));

    let pem = crate::gdrive::test_sa_private_key_pem().to_string();
    let account_count = POOL_ACCOUNT_TEST_CONCURRENCY + 8;
    let mut account_ids = Vec::with_capacity(account_count);
    let mut accounts = Vec::with_capacity(account_count);
    for i in 0..account_count {
        let acc_id = format!("sa-pool-drop-{}", i);
        let acc = GoogleAccount {
            id: acc_id.clone(),
            name: format!("SA Drop {}", i),
            email: format!("sa-drop-{}@demo.iam.gserviceaccount.com", i),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: pem.clone(),
            sa_project_id: "proj-drop".to_string(),
            sa_token_uri: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            oauth_scopes: String::new(),
            created_at: Utc::now(),
        };
        state.coord.db.upsert_account(&acc).await.unwrap();
        account_ids.push(acc_id);
        accounts.push(acc);
    }

    let pool = AccountPool {
        id: "pool-drop-test".to_string(),
        name: "Drop Test Pool".to_string(),
        description: String::new(),
        account_ids,
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 16,
        cooldown_base_secs: 30,
        created_at: Utc::now(),
    };
    state.coord.db.upsert_pool(&pool).await.unwrap();

    // Dropping the request future mid-flight aborts remaining OAuth probes and stops health mutations.
    {
        let app = build_router(state.clone());
        let req = Request::builder()
            .method("POST")
            .uri("/api/pools/pool-drop-test/test")
            .header(header::AUTHORIZATION, "Bearer pool-drop-token")
            .body(Body::empty())
            .unwrap();
        let fut = app.oneshot(req);
        tokio::pin!(fut);
        tokio::select! {
            _ = &mut fut => panic!("pool test should wait on release gate"),
            res = entered_rx.wait_for(|&n| n >= 1) => {
                res.unwrap();
            }
        }
    }
    release_tx.send(true).unwrap();
    tokio::time::sleep(Duration::from_millis(80)).await;
    let hits_after_drop = hits.load(Ordering::SeqCst);
    assert!(
        hits_after_drop < account_count,
        "dropping test_pool_accounts must abort remaining OAuth requests, got {}/{}",
        hits_after_drop,
        account_count
    );
    let health = state
        .coord
        .gdrive
        .pool()
        .get_account_health_snapshots(&accounts);
    assert!(
        health
            .iter()
            .all(|h| h.total_errors == 0 && h.consecutive_failures == 0 && h.inflight == 0),
        "aborted pool test tasks must not mutate pool health state: {:?}",
        health
    );

    // Signalling shutdown_rx mid-flight aborts remaining probes promptly.
    hits.store(0, Ordering::SeqCst);
    release_tx.send(false).unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    state.shutdown_rx = shutdown_rx.clone();
    state.coord = state.coord.with_shutdown_rx(shutdown_rx);

    let app = build_router(state.clone());
    let req = Request::builder()
        .method("POST")
        .uri("/api/pools/pool-drop-test/test")
        .header(header::AUTHORIZATION, "Bearer pool-drop-token")
        .body(Body::empty())
        .unwrap();
    let fut = app.oneshot(req);
    tokio::pin!(fut);
    tokio::select! {
        _ = &mut fut => panic!("pool test should wait before shutdown"),
        res = entered_rx.wait_for(|&n| n >= 1) => {
            res.unwrap();
        }
    }
    shutdown_tx.send(true).unwrap();
    let resp = tokio::time::timeout(Duration::from_secs(3), fut)
        .await
        .expect("test_pool_accounts must exit promptly on shutdown")
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let hits_after_shutdown = hits.load(Ordering::SeqCst);
    assert!(
        hits_after_shutdown < account_count,
        "shutdown must abort remaining pool test probes, got {}/{}",
        hits_after_shutdown,
        account_count
    );

    server_handle.abort();
}

#[tokio::test]
async fn test_probe_pool_drive_roles_drop_and_shutdown_abort_probes() {
    use axum::routing::get;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_c = Arc::clone(&hits);
    let (entered_tx, mut entered_rx) = tokio::sync::watch::channel(0usize);
    let (release_tx, release_rx) = tokio::sync::watch::channel(false);

    let mock_router = Router::new().route(
        "/drive/v3/drives/:drive_id",
        get(move || {
            let hits = Arc::clone(&hits_c);
            let entered = entered_tx.clone();
            let mut rel = release_rx.clone();
            async move {
                let count = hits.fetch_add(1, Ordering::SeqCst) + 1;
                let _ = entered.send(count);
                let _ = rel.wait_for(|&v| v).await;
                Json(serde_json::json!({
                    "id": "drv-probe-drop",
                    "name": "Probe Drop Drive",
                    "capabilities": { "canListChildren": true }
                }))
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock drive server");
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_router).await;
    });

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    cfg.auth.api_token = "pool-role-drop-token".into();
    let mut state = build_test_api_state_with_gdrive_urls(tmp.path(), &cfg, &base_url, &base_url);

    let account_count = 24usize;
    let mut account_ids = Vec::with_capacity(account_count);
    for i in 0..account_count {
        let acc_id = format!("sa-role-drop-{}", i);
        let acc = GoogleAccount {
            id: acc_id.clone(),
            name: format!("SA Role {}", i),
            email: format!("sa-role-{}@demo.iam.gserviceaccount.com", i),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: "proj-role".to_string(),
            sa_token_uri: String::new(),
            qps_limit: Some(500.0),
            enabled: true,
            read_only_lock: true,
            oauth_scopes: String::new(),
            created_at: Utc::now(),
        };
        state.coord.db.upsert_account(&acc).await.unwrap();
        state
            .coord
            .gdrive
            .seed_test_access_token(&acc_id, "tok-role");
        account_ids.push(acc_id);
    }

    let pool = AccountPool {
        id: "pool-role-drop".to_string(),
        name: "Role Drop Pool".to_string(),
        description: String::new(),
        account_ids,
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 16,
        cooldown_base_secs: 30,
        created_at: Utc::now(),
    };
    state.coord.db.upsert_pool(&pool).await.unwrap();
    state
        .coord
        .db
        .upsert_drive(&DriveRecord {
            drive_id: "drv-probe-drop".into(),
            account_id: "sa-role-drop-0".into(),
            watch_account_id: String::new(),
            pool_id: pool.id.clone(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Probe Drop Drive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        })
        .await
        .unwrap();

    // Dropping the handler future aborts remaining drive role probes and skips DB writes.
    {
        let app = build_router(state.clone());
        let req = Request::builder()
            .method("POST")
            .uri("/api/pools/pool-role-drop/probe-roles")
            .header(header::AUTHORIZATION, "Bearer pool-role-drop-token")
            .body(Body::empty())
            .unwrap();
        let fut = app.oneshot(req);
        tokio::pin!(fut);
        tokio::select! {
            _ = &mut fut => panic!("probe_pool_drive_roles should wait on release gate"),
            res = entered_rx.wait_for(|&n| n >= 1) => {
                res.unwrap();
            }
        }
    }
    release_tx.send(true).unwrap();
    tokio::time::sleep(Duration::from_millis(80)).await;
    let hits_after_drop = hits.load(Ordering::SeqCst);
    assert!(
        hits_after_drop < account_count,
        "dropping probe_pool_drive_roles must abort remaining probes, got {}/{}",
        hits_after_drop,
        account_count
    );
    assert!(
        state
            .coord
            .db
            .list_account_drive_roles()
            .await
            .unwrap()
            .is_empty(),
        "dropped role probe must not persist roles"
    );

    // Signalling shutdown_rx mid-flight aborts remaining role probes promptly.
    hits.store(0, Ordering::SeqCst);
    release_tx.send(false).unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    state.shutdown_rx = shutdown_rx.clone();
    state.coord = state.coord.with_shutdown_rx(shutdown_rx);

    let app = build_router(state.clone());
    let req = Request::builder()
        .method("POST")
        .uri("/api/pools/pool-role-drop/probe-roles")
        .header(header::AUTHORIZATION, "Bearer pool-role-drop-token")
        .body(Body::empty())
        .unwrap();
    let fut = app.oneshot(req);
    tokio::pin!(fut);
    tokio::select! {
        _ = &mut fut => panic!("probe_pool_drive_roles should wait before shutdown"),
        res = entered_rx.wait_for(|&n| n >= 1) => {
            res.unwrap();
        }
    }
    shutdown_tx.send(true).unwrap();
    let resp = tokio::time::timeout(Duration::from_secs(3), fut)
        .await
        .expect("probe_pool_drive_roles must exit promptly on shutdown")
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let hits_after_shutdown = hits.load(Ordering::SeqCst);
    assert!(
        hits_after_shutdown < account_count,
        "shutdown must abort remaining role probes, got {}/{}",
        hits_after_shutdown,
        account_count
    );

    server_handle.abort();
}

#[tokio::test]
async fn test_pool_http_not_found_and_validation_boundaries() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let token = db.load_config().unwrap().auth.api_token;

    // Empty pool name and malformed JSON payload return 400 Bad Request.
    for (label, body) in [
        ("empty name", json!({ "name": "   " }).to_string()),
        ("malformed json", "{invalid".to_string()),
    ] {
        let resp = app
            .clone()
            .oneshot(build_json_request("POST", "/api/pools", Some(&token), body))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "case={label}");
    }

    // Operations targeting a missing pool ID return 404 Not Found.
    for (method, uri) in [
        ("POST", "/api/pools/no-such-pool/reset-health"),
        ("POST", "/api/pools/no-such-pool/test"),
        ("GET", "/api/pools/no-such-pool/sa-emails"),
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{method} {uri}");
    }
}
