use super::super::*;
use super::fixtures::spawn_mock_github_api;
use axum::{routing::get, Router};
use serde_json::json;

#[test]
fn test_build_github_client_enforces_proxy_outbound_policy() {
    let base_cfg = AppConfig::default();

    let mut strict_cfg = base_cfg.clone();
    strict_cfg.server.block_private_outbound = true;

    let blocked_proxies = [
        "http://127.0.0.1:7890",
        "http://[::1]:7890",
        "http://localhost:7890",
        "http://10.0.0.5:8080",
        "socks5://192.168.1.10:1080",
        "http://169.254.169.254:80",
        "http://metadata.google.internal:80",
    ];
    for proxy in blocked_proxies {
        let mut cfg = strict_cfg.clone();
        cfg.google.proxy_url = proxy.to_string();
        let err = build_github_client(&cfg)
            .expect_err(&format!("strict mode should reject proxy {}", proxy));
        assert!(
            err.to_string().contains("出站请求已拦截"),
            "unexpected error for proxy {}: {}",
            proxy,
            err
        );
    }

    let mut bad_scheme_cfg = strict_cfg.clone();
    bad_scheme_cfg.google.proxy_url = "ftp://proxy.example.com:21".to_string();
    let err = build_github_client(&bad_scheme_cfg).expect_err("ftp proxy must be rejected");
    assert!(
        err.to_string().contains("不允许的代理 URL 协议"),
        "unexpected scheme error: {}",
        err
    );

    let mut cred_cfg = strict_cfg.clone();
    cred_cfg.google.proxy_url = "http://secret_user:secret_pass@127.0.0.1:7890".to_string();
    let err = build_github_client(&cred_cfg).expect_err("loopback proxy with creds must fail");
    let err_msg = err.to_string();
    assert!(err_msg.contains("出站请求已拦截"));
    assert!(
        !err_msg.contains("secret_pass") && !err_msg.contains("secret_user"),
        "proxy credentials must not leak into error message: {}",
        err_msg
    );

    let allowed_proxies = [
        "http://proxy.example.com:8080",
        "https://proxy.example.com:8443",
        "socks5://proxy.example.com:1080",
        "socks5h://user:pass@proxy.example.com:1080",
    ];
    for proxy in allowed_proxies {
        let mut cfg = strict_cfg.clone();
        cfg.google.proxy_url = proxy.to_string();
        build_github_client(&cfg)
            .unwrap_or_else(|e| panic!("allowed proxy {} should succeed: {}", proxy, e));
    }

    let mut allowlisted_cfg = strict_cfg.clone();
    allowlisted_cfg.server.outbound_allowlist = vec!["192.168.1.10".to_string()];
    allowlisted_cfg.google.proxy_url = "socks5h://192.168.1.10:1080".to_string();
    build_github_client(&allowlisted_cfg).expect("allowlisted private proxy should succeed");

    let mut allowlisted_meta_cfg = strict_cfg;
    allowlisted_meta_cfg.server.outbound_allowlist = vec!["169.254.169.254".to_string()];
    allowlisted_meta_cfg.google.proxy_url = "http://169.254.169.254:80".to_string();
    let err =
        build_github_client(&allowlisted_meta_cfg).expect_err("metadata IP must never be allowed");
    assert!(err.to_string().contains("出站请求已拦截"));
}

#[tokio::test]
async fn test_build_github_client_blocks_dns_loopback_and_disallowed_redirects() {
    use axum::response::Redirect;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = hits.clone();

    let app = Router::new()
        .route(
            "/final",
            get(move || {
                let hits = hits_srv.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    "ok"
                }
            }),
        )
        .route(
            "/redirect-ok",
            get(|| async { Redirect::temporary("/final") }),
        )
        .route(
            "/redirect-meta",
            get(|| async { Redirect::temporary("http://169.254.169.254/latest/meta-data/") }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let base_cfg = AppConfig::default();

    let mut strict_cfg = base_cfg.clone();
    strict_cfg.server.block_private_outbound = true;
    let strict_client = build_github_client(&strict_cfg).expect("build strict client");

    let err = strict_client
        .get(format!("http://localhost:{}/final", addr.port()))
        .send()
        .await
        .expect_err("localhost must be blocked by ValidatingDnsResolver in strict mode");
    let formatted = format_request_error("test request failed", err);
    assert!(
        formatted.to_string().contains("出站请求已拦截"),
        "expected outbound policy error, got: {}",
        formatted
    );
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "local listener must receive zero connections when blocked"
    );

    let mgr = UpdateManager::new().with_github_api_base(format!("http://{}", addr));
    let check_err = mgr
        .check_for_updates(&strict_cfg, Some("stable"))
        .await
        .expect_err("check_for_updates must reject literal loopback in strict mode");
    assert!(
        check_err.to_string().contains("出站请求已拦截"),
        "expected outbound policy error from check_for_updates, got: {}",
        check_err
    );
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    let default_client = build_github_client(&base_cfg).expect("build default client");
    let ok_body = default_client
        .get(format!("http://{}/redirect-ok", addr))
        .send()
        .await
        .expect("legitimate redirect within MAX_REDIRECT_HOPS should succeed")
        .text()
        .await
        .unwrap();
    assert_eq!(ok_body, "ok");
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let redir_err = default_client
        .get(format!("http://{}/redirect-meta", addr))
        .send()
        .await
        .expect_err("redirect to metadata endpoint must be blocked");
    let redir_formatted = format_request_error("redirect test failed", redir_err);
    assert!(
        redir_formatted.to_string().contains("出站请求已拦截"),
        "expected outbound policy redirect error, got: {}",
        redir_formatted
    );

    server.abort();
}

#[tokio::test]
async fn test_apply_update_watchtower_api_and_docker_manual_dispatch() {
    use axum::http::HeaderMap;
    use axum::routing::post;

    let gh_base = spawn_mock_github_api(
        json!({
            "tag_name": "v99.0.0",
            "html_url": "https://github.com/RingoPipe/strmflow/releases/tag/v99.0.0",
            "body": "release notes",
            "assets": []
        }),
        json!({
            "sha": "abcdef1234567890abcdef1234567890abcdef12",
            "html_url": "https://github.com/RingoPipe/strmflow/commit/abcdef1",
            "commit": { "message": "dev" }
        }),
    )
    .await;

    let captured_auth: Arc<parking_lot::Mutex<Option<String>>> =
        Arc::new(parking_lot::Mutex::new(None));
    let captured_auth_srv = captured_auth.clone();
    let wt_app = Router::new().route(
        "/v1/update",
        post(move |headers: HeaderMap| {
            let captured = captured_auth_srv.clone();
            async move {
                *captured.lock() = headers
                    .get(axum::http::header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                axum::http::StatusCode::OK
            }
        }),
    );
    let wt_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let wt_addr = wt_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(wt_listener, wt_app).await;
    });

    let mut cfg = AppConfig::default();
    cfg.server.block_private_outbound = false;
    cfg.update.watchtower_url = format!("http://{}/v1/update", wt_addr);
    cfg.update.watchtower_token = "wt-dispatch-token".to_string();

    let wt_mgr = UpdateManager::new()
        .with_github_api_base(gh_base.clone())
        .with_docker_runtime_override(None)
        .with_in_docker_override(true);
    let wt_res = wt_mgr
        .apply_update(&cfg, Some("stable"), false, false, false, || {})
        .await
        .expect("watchtower dispatch should succeed");
    assert!(wt_res.started);
    assert!(wt_res.will_restart);
    assert_eq!(wt_res.capability, UpdateCapability::WatchtowerApi);
    assert_eq!(wt_res.target_version, "v99.0.0");
    assert_eq!(
        captured_auth.lock().as_deref(),
        Some("Bearer wt-dispatch-token")
    );
    assert!(wt_mgr.is_applying());

    // Without Watchtower URL or Docker socket, in-Docker mode must report manual guidance.
    cfg.update.watchtower_url.clear();
    let manual_mgr = UpdateManager::new()
        .with_github_api_base(gh_base)
        .with_docker_runtime_override(None)
        .with_in_docker_override(true);
    let manual_err = manual_mgr
        .apply_update(&cfg, Some("stable"), false, false, false, || {})
        .await
        .expect_err("DockerManual must return compose guidance error");
    assert!(manual_err
        .to_string()
        .contains("docker compose pull && docker compose up -d"));
    assert!(!manual_mgr.is_applying());
}

#[tokio::test]
async fn test_trigger_watchtower_update_rejects_empty_and_ssrf_urls() {
    use axum::response::Redirect;
    use axum::routing::post;

    let mut cfg = AppConfig::default();
    for empty in ["", "   "] {
        cfg.update.watchtower_url = empty.to_string();
        let err = trigger_watchtower_update(&cfg)
            .await
            .expect_err("empty watchtower url must fail");
        assert!(err.to_string().contains("未配置 Watchtower HTTP API 地址"));
    }

    cfg.server.block_private_outbound = true;
    cfg.server.outbound_allowlist.clear();
    for (blocked, expected_fragments) in [
        ("http://127.0.0.1:8080/v1/update", &["出站请求已拦截"][..]),
        ("http://localhost:8080/v1/update", &["出站请求已拦截"][..]),
        ("http://10.0.0.5:8080/v1/update", &["出站请求已拦截"][..]),
        (
            "http://192.168.1.10:8080/v1/update",
            &["出站请求已拦截"][..],
        ),
        (
            "http://169.254.169.254/latest/meta-data/",
            &["出站请求已拦截", "链路本地/云元数据"][..],
        ),
        ("file:///etc/passwd", &["协议"][..]),
    ] {
        cfg.update.watchtower_url = blocked.to_string();
        let err = trigger_watchtower_update(&cfg)
            .await
            .expect_err("SSRF or non-http watchtower url must be rejected");
        let chain = format!("{:#}", err);
        for expected in expected_fragments {
            assert!(
                chain.contains(expected),
                "blocked URL {} error chain must contain {:?}, got: {}",
                blocked,
                expected,
                chain
            );
        }
    }

    // Allow initial loopback hop so the redirect policy is exercised against a metadata target.
    let redirect_app = Router::new().route(
        "/v1/update",
        post(|| async { Redirect::temporary("http://169.254.169.254/latest/meta-data/") }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, redirect_app).await;
    });

    cfg.server.block_private_outbound = true;
    cfg.server.outbound_allowlist = vec!["127.0.0.1".to_string()];
    cfg.update.watchtower_url = format!("http://{}/v1/update", addr);
    let redirect_err = trigger_watchtower_update(&cfg)
        .await
        .expect_err("redirect to metadata IP must be blocked by OutboundPolicy");
    assert!(redirect_err
        .to_string()
        .contains("调用 Watchtower 更新接口失败"));
    let redirect_chain = format!("{:#}", redirect_err);
    assert!(
        redirect_chain.contains("出站请求已拦截") && redirect_chain.contains("链路本地/云元数据"),
        "redirect error chain must confirm OutboundPolicy metadata block, got: {}",
        redirect_chain
    );
}

#[tokio::test]
async fn test_trigger_watchtower_update_auth_header_and_status_handling() {
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::post;

    let observed_auths: Arc<parking_lot::Mutex<Vec<Option<String>>>> =
        Arc::new(parking_lot::Mutex::new(Vec::new()));
    let auths_ok = observed_auths.clone();
    let auths_no_content = observed_auths.clone();

    let app = Router::new()
        .route(
            "/ok",
            post(move |headers: HeaderMap| {
                let auths = auths_ok.clone();
                async move {
                    auths.lock().push(
                        headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_string),
                    );
                    StatusCode::OK
                }
            }),
        )
        .route(
            "/no-content",
            post(move |headers: HeaderMap| {
                let auths = auths_no_content.clone();
                async move {
                    auths.lock().push(
                        headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_string),
                    );
                    StatusCode::NO_CONTENT
                }
            }),
        )
        .route("/fail", post(|| async { StatusCode::BAD_GATEWAY }));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut cfg = AppConfig::default();
    cfg.server.block_private_outbound = false;

    cfg.update.watchtower_url = format!("http://{}/ok", addr);
    cfg.update.watchtower_token = "  wt-secret-123  ".to_string();
    let ok_msg = trigger_watchtower_update(&cfg)
        .await
        .expect("200 OK watchtower response should succeed");
    assert!(ok_msg.contains("Watchtower API"));

    cfg.update.watchtower_url = format!("http://{}/no-content", addr);
    cfg.update.watchtower_token = "   ".to_string();
    let no_content_msg = trigger_watchtower_update(&cfg)
        .await
        .expect("204 No Content watchtower response should succeed");
    assert!(no_content_msg.contains("Watchtower API"));

    let recorded = observed_auths.lock().clone();
    assert_eq!(
        recorded,
        vec![Some("Bearer wt-secret-123".to_string()), None]
    );

    cfg.update.watchtower_url = format!("http://{}/fail", addr);
    let err = trigger_watchtower_update(&cfg)
        .await
        .expect_err("502 watchtower response must fail");
    assert!(err.to_string().contains("HTTP 502"));
}
