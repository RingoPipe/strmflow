use super::super::*;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use serde_json::json;
use std::sync::Arc;

#[tokio::test]
async fn test_api_outbound_test_endpoints_block_ssrf_and_sanitize_errors() {
    use axum::body::to_bytes;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = hits.clone();

    let server = tokio::spawn(async move {
        loop {
            if let Ok((mut sock, _)) = listener.accept().await {
                hits_clone.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 2048];
                let _ = sock.read(&mut buf).await;
                let body = "API_UPSTREAM_LEAK_SECRET_5555";
                let resp = format!(
                    "HTTP/1.1 500 Internal Server Error\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        }
    });

    let tmp = tempfile::tempdir().expect("tempdir");
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    let api_token = cfg.auth.api_token.clone();
    let state = build_test_api_state(tmp.path(), &cfg);

    async fn post_json(
        state: ApiState,
        token: &str,
        uri: &str,
        payload: serde_json::Value,
    ) -> (StatusCode, String) {
        let mut app = build_router(state);
        let req = Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {}", token))
            .body(Body::from(payload.to_string()))
            .unwrap();
        let resp = tower::Service::call(&mut app, req).await.unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), 1024 * 64).await.unwrap();
        (status, String::from_utf8_lossy(&bytes).to_string())
    }

    let loopback_url = format!("http://127.0.0.1:{}", addr.port());
    let metadata_url = "http://169.254.169.254";
    let gcp_metadata_url = "http://metadata.google.internal";

    // Default self-hosted mode unconditionally rejects cloud metadata before connecting
    for host in [metadata_url, gcp_metadata_url] {
        let (st, _) = post_json(
            state.clone(),
            &api_token,
            "/api/test/rclone",
            json!({
                "id": "rc1",
                "name": "rc1",
                "enabled": true,
                "host": host,
                "endpoint": "/vfs/refresh",
                "username": "",
                "password": "",
                "timeout_seconds": 5,
                "wait_sync": false,
                "regex_mappings": [],
                "mappings": []
            }),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);

        for mp_uri in ["/api/moviepilot/test", "/api/moviepilot/sync-templates"] {
            let (st, _) = post_json(
                state.clone(),
                &api_token,
                mp_uri,
                json!({
                    "enabled": true,
                    "host": host,
                    "api_key": "",
                    "timeout_seconds": 5
                }),
            )
            .await;
            assert_eq!(
                st,
                StatusCode::BAD_REQUEST,
                "{} must reject metadata host {}",
                mp_uri,
                host
            );
        }
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "cloud metadata SSRF checks must fail before dialing upstream"
    );

    // Default self-hosted mode allows loopback Rclone and sanitizes upstream 500 error body
    let (st, body) = post_json(
        state.clone(),
        &api_token,
        "/api/test/rclone",
        json!({
            "id": "rc1",
            "name": "rc1",
            "enabled": true,
            "host": loopback_url,
            "endpoint": "/vfs/refresh",
            "username": "",
            "password": "",
            "timeout_seconds": 5,
            "wait_sync": false,
            "regex_mappings": [],
            "mappings": []
        }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(body.contains("500"));
    assert!(!body.contains("API_UPSTREAM_LEAK_SECRET_5555"));

    for (mp_uri, suffix) in [
        ("/api/moviepilot/test", "/mp-test-default"),
        ("/api/moviepilot/sync-templates", "/mp-sync-default"),
    ] {
        let before_hits = hits.load(Ordering::SeqCst);
        let (st, body) = post_json(
            state.clone(),
            &api_token,
            mp_uri,
            json!({
                "enabled": true,
                "host": format!("{}{}", loopback_url, suffix),
                "api_key": "",
                "timeout_seconds": 5
            }),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert!(
            hits.load(Ordering::SeqCst) > before_hits,
            "{} must reach loopback listener in default mode",
            mp_uri
        );
        assert!(body.contains("500"));
        assert!(
            !body.contains("API_UPSTREAM_LEAK_SECRET_5555"),
            "{} must sanitize upstream 500 response body: {}",
            mp_uri,
            body
        );
    }

    let hits_before_strict = hits.load(Ordering::SeqCst);

    // Enabling opt-in strict mode via PUT /api/config blocks loopback with zero new hits
    let mut strict_cfg = cfg.clone();
    strict_cfg.server.block_private_outbound = true;
    let mut app = build_router(state.clone());
    let put_strict = Request::builder()
        .method("PUT")
        .uri("/api/config")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {}", api_token))
        .body(Body::from(serde_json::to_string(&strict_cfg).unwrap()))
        .unwrap();
    let put_strict_resp = tower::Service::call(&mut app, put_strict).await.unwrap();
    assert_eq!(put_strict_resp.status(), StatusCode::OK);

    let (st, _) = post_json(
        state.clone(),
        &api_token,
        "/api/test/outbound-webhook",
        json!({
            "hook": {
                "id": "h1",
                "name": "h1",
                "enabled": true,
                "url": format!("{}/hook", loopback_url),
                "format": "native_json",
                "custom_body_template": "",
                "secret": "",
                "headers": {},
                "path_mappings": [],
                "regex_mappings": [],
                "notify_unmatched": true,
                "timeout_seconds": 5
            },
            "test_path": "/Movies/test.strm",
            "action": "create"
        }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let mut notify_cfg = AppConfig::default();
    notify_cfg.custom_notify.url = format!("{}/notify", loopback_url);
    notify_cfg.custom_notify.method = "POST".into();
    let (st, _) = post_json(
        state.clone(),
        &api_token,
        "/api/test/notify",
        json!({
            "channel": "custom",
            "config": notify_cfg
        }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    for mp_uri in ["/api/moviepilot/test", "/api/moviepilot/sync-templates"] {
        let (st, _) = post_json(
            state.clone(),
            &api_token,
            mp_uri,
            json!({
                "enabled": true,
                "host": loopback_url,
                "api_key": "",
                "timeout_seconds": 5
            }),
        )
        .await;
        assert_eq!(
            st,
            StatusCode::BAD_REQUEST,
            "{} must block loopback in strict mode",
            mp_uri
        );
    }

    assert_eq!(
        hits.load(Ordering::SeqCst),
        hits_before_strict,
        "local listener must receive zero new connections when strict mode blocks loopback"
    );

    // Adding 127.0.0.1 to outbound_allowlist in strict mode re-enables loopback
    let mut allowed_cfg = strict_cfg;
    allowed_cfg.server.outbound_allowlist = vec!["127.0.0.1".to_string()];
    let mut app = build_router(state.clone());
    let put_req = Request::builder()
        .method("PUT")
        .uri("/api/config")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {}", api_token))
        .body(Body::from(serde_json::to_string(&allowed_cfg).unwrap()))
        .unwrap();
    let put_resp = tower::Service::call(&mut app, put_req).await.unwrap();
    assert_eq!(put_resp.status(), StatusCode::OK);

    let hits_before_allowlist = hits.load(Ordering::SeqCst);
    let (st, body) = post_json(
        state.clone(),
        &api_token,
        "/api/test/rclone",
        json!({
            "id": "rc1",
            "name": "rc1",
            "enabled": true,
            "host": loopback_url,
            "endpoint": "/vfs/refresh",
            "username": "",
            "password": "",
            "timeout_seconds": 5,
            "wait_sync": false,
            "regex_mappings": [],
            "mappings": []
        }),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert!(hits.load(Ordering::SeqCst) > hits_before_allowlist);
    assert!(body.contains("500"));
    assert!(!body.contains("API_UPSTREAM_LEAK_SECRET_5555"));

    for (mp_uri, suffix) in [
        ("/api/moviepilot/test", "/mp-test-allowlist"),
        ("/api/moviepilot/sync-templates", "/mp-sync-allowlist"),
    ] {
        let before_hits = hits.load(Ordering::SeqCst);
        let (st, body) = post_json(
            state.clone(),
            &api_token,
            mp_uri,
            json!({
                "enabled": true,
                "host": format!("{}{}", loopback_url, suffix),
                "api_key": "",
                "timeout_seconds": 5
            }),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert!(hits.load(Ordering::SeqCst) > before_hits);
        assert!(body.contains("500"));
        assert!(
            !body.contains("API_UPSTREAM_LEAK_SECRET_5555"),
            "{} must sanitize upstream 500 body when allowlisted: {}",
            mp_uri,
            body
        );
    }

    server.abort();
}

#[tokio::test]
async fn test_http_outbound_test_endpoints_reject_invalid_schemes_and_metadata_ips() {
    use tower::ServiceExt;

    let (_tmp, db, app) = build_test_app();
    let token = db.load_config().unwrap().auth.api_token;

    let bad_urls = [
        "file:///etc/passwd",
        "ftp://127.0.0.1:21/test",
        "http://169.254.169.254/latest/meta-data/",
        "http://[::ffff:169.254.169.254]/latest/meta-data/",
        "http://[fe80::1]/",
        "http://metadata.google.internal/computeMetadata/v1/",
    ];

    for bad_url in bad_urls {
        let cases: Vec<(&str, serde_json::Value)> = vec![
            (
                "/api/emby/test",
                json!({
                    "id": "e1",
                    "name": "Emby",
                    "enabled": true,
                    "host": bad_url,
                    "public_host": "",
                    "api_key": "emby-key",
                    "path_mappings": [],
                    "refresh_mode": "partial",
                    "wait_after_rclone_seconds": 1
                }),
            ),
            (
                "/api/test/rclone",
                json!({
                    "id": "rc1",
                    "name": "Rclone",
                    "enabled": true,
                    "host": bad_url,
                    "endpoint": "/vfs/refresh",
                    "username": "",
                    "password": "",
                    "timeout_seconds": 5,
                    "wait_sync": false,
                    "regex_mappings": [],
                    "mappings": []
                }),
            ),
            (
                "/api/test/alist",
                json!({
                    "id": "al1",
                    "name": "Alist",
                    "enabled": true,
                    "host": bad_url,
                    "token": "tok",
                    "regex_mappings": [],
                    "mappings": []
                }),
            ),
            (
                "/api/test/mount-check",
                json!({
                    "id": "mc1",
                    "name": "MountCheck",
                    "enabled": true,
                    "sign_file": "",
                    "sign_file_url": bad_url
                }),
            ),
            (
                "/api/test/notify",
                json!({
                    "channel": "custom",
                    "config": {
                        "custom_notify": {
                            "enabled": true,
                            "name": "Custom",
                            "method": "POST",
                            "url": bad_url,
                            "headers": {},
                            "body_template": "{}"
                        }
                    }
                }),
            ),
            (
                "/api/test/outbound-webhook",
                json!({
                    "hook": {
                        "id": "wh1",
                        "name": "Hook",
                        "enabled": true,
                        "url": bad_url,
                        "timeout_seconds": 60,
                        "secret": "",
                        "format": "native_json",
                        "headers": {}
                    },
                    "test_path": "/Movies/test.strm",
                    "action": "create"
                }),
            ),
            (
                "/api/telegram/template/test",
                json!({
                    "event": "realtime_strm",
                    "scenario": "single",
                    "mode": "html",
                    "telegram": {
                        "enabled": true,
                        "bot_token": "tok",
                        "chat_id": "-100123",
                        "api_base_url": bad_url
                    }
                }),
            ),
        ];

        for (uri, payload) in cases {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(uri)
                        .header(header::CONTENT_TYPE, "application/json")
                        .header(header::AUTHORIZATION, format!("Bearer {}", token))
                        .body(Body::from(payload.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::BAD_REQUEST,
                "POST {} must reject {} with 400",
                uri,
                bad_url
            );
        }
    }
}
