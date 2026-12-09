use super::super::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn test_ssrf_loopback_and_metadata_blocked_before_connecting() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = hits.clone();

    let server = tokio::spawn(async move {
        loop {
            if let Ok((mut sock, _)) = listener.accept().await {
                hits_clone.fetch_add(1, Ordering::SeqCst);
                let _ = sock
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK")
                    .await;
            }
        }
    });

    let strict_dispatcher = IntegrationDispatcher::new_with_policy(true, &[]).unwrap();
    let default_dispatcher = IntegrationDispatcher::new().unwrap();
    let loopback_base = format!("http://127.0.0.1:{}", addr.port());
    let metadata_base = "http://169.254.169.254";
    let gcp_metadata_base = "http://metadata.google.internal";

    // Default self-hosted dispatcher unconditionally blocks cloud metadata targets
    for base in [metadata_base, gcp_metadata_base] {
        let rclone = RcloneTarget {
            id: "rc".into(),
            name: "rc".into(),
            enabled: true,
            host: base.into(),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 5,
            wait_sync: false,
            regex_mappings: vec![],
            mappings: vec![],
        };
        assert!(default_dispatcher
            .test_or_full_refresh_rclone(&rclone, false)
            .await
            .is_err());
    }

    // Strict dispatcher blocks loopback and metadata across all outbound integration paths
    for base in [loopback_base.as_str(), metadata_base] {
        let rclone = RcloneTarget {
            id: "rc".into(),
            name: "rc".into(),
            enabled: true,
            host: base.into(),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 5,
            wait_sync: false,
            regex_mappings: vec![],
            mappings: vec![],
        };
        assert!(strict_dispatcher
            .test_or_full_refresh_rclone(&rclone, false)
            .await
            .is_err());

        let alist = AlistTarget {
            id: "al".into(),
            name: "al".into(),
            enabled: true,
            host: base.into(),
            token: String::new(),
            timeout_seconds: 5,
            regex_mappings: vec![],
            mappings: vec![],
        };
        assert!(strict_dispatcher.test_alist(&alist).await.is_err());

        let emby = EmbyServerConfig {
            id: "em".into(),
            name: "em".into(),
            enabled: true,
            host: base.into(),
            public_host: String::new(),
            api_key: "dummy-key".into(),
            time_delay: 0,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            path_mappings: vec![],
        };
        assert!(strict_dispatcher.test_emby_server(&emby).await.is_err());

        let wc_bot = WeChatChannelConfig {
            enabled: true,
            mode: "webhook_bot".into(),
            proxy_url: base.into(),
            bot_webhook_key: "key".into(),
            ..Default::default()
        };
        assert!(strict_dispatcher
            .send_wechat(&wc_bot, "hello")
            .await
            .is_err());

        let wc_app = WeChatChannelConfig {
            enabled: true,
            mode: "app".into(),
            proxy_url: base.into(),
            corpid: "corp".into(),
            appsecret: "sec".into(),
            agentid: "1000002".into(),
            ..Default::default()
        };
        assert!(strict_dispatcher
            .send_wechat(&wc_app, "hello")
            .await
            .is_err());

        let custom = CustomMessageNotifyConfig {
            enabled: true,
            name: "custom".into(),
            url: format!("{}/notify", base),
            method: "POST".into(),
            body_template: r#"{"t":"{{title}}"}"#.into(),
            headers: HashMap::new(),
        };
        assert!(strict_dispatcher
            .send_custom_notify(&custom, "title", "body")
            .await
            .is_err());

        let hook = OutboundWebhookConfig {
            id: "h1".into(),
            name: "hook".into(),
            enabled: true,
            url: format!("{}/hook", base),
            format: WebhookFormat::NativeJson,
            custom_body_template: String::new(),
            secret: String::new(),
            clear_secret: false,
            headers: HashMap::new(),
            path_mappings: vec![],
            regex_mappings: vec![],
            notify_unmatched: true,
            expand_folder_delete: false,
            timeout_seconds: 5,
        };
        let ev = DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/Movies/a.mkv".into(),
            local_path: "/strm/Movies/a.strm".into(),
            file_size: 100,
        };
        let logs = strict_dispatcher
            .notify_outbound_webhooks(&[hook], "t", "d", &[ev], &[])
            .await;
        assert_eq!(logs.len(), 1);
        assert!(logs[0].contains("URL 校验失败"));
    }

    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "local listener must receive zero connections when SSRF URLs are rejected"
    );
    server.abort();
}

#[tokio::test]
async fn test_redirect_validates_every_hop_allows_safe_redirects_and_blocks_disallowed_or_excessive_hops(
) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    // 1. Safe destination server (e.g. reverse-proxied media server)
    let ok_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ok_addr = ok_listener.local_addr().unwrap();
    let ok_hits = Arc::new(AtomicUsize::new(0));
    let ok_hits_clone = ok_hits.clone();
    let ok_server = tokio::spawn(async move {
        loop {
            if let Ok((mut sock, _)) = ok_listener.accept().await {
                ok_hits_clone.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let _ = sock
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK")
                    .await;
            }
        }
    });

    // 2. Redirector server handling /safe (308 -> ok_server), /ssrf (302 -> metadata), /loop (302 -> /loop)
    let redirect_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let redirect_addr = redirect_listener.local_addr().unwrap();
    let safe_location = format!("http://127.0.0.1:{}/final", ok_addr.port());
    let loop_location = format!("http://127.0.0.1:{}/loop", redirect_addr.port());
    let redirect_server = tokio::spawn(async move {
        loop {
            if let Ok((mut sock, _)) = redirect_listener.accept().await {
                let mut buf = [0u8; 1024];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let resp = if req.contains("GET /safe") || req.contains("POST /safe") {
                    format!(
                        "HTTP/1.1 308 Permanent Redirect\r\nLocation: {}\r\nContent-Length: 0\r\n\r\n",
                        safe_location
                    )
                } else if req.contains("/ssrf") {
                    "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/latest/meta-data/\r\nContent-Length: 0\r\n\r\n"
                        .to_string()
                } else {
                    format!(
                        "HTTP/1.1 302 Found\r\nLocation: {}\r\nContent-Length: 0\r\n\r\n",
                        loop_location
                    )
                };
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        }
    });

    // Default self-hosted dispatcher follows safe 308 redirect to local server
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let base = format!("http://127.0.0.1:{}", redirect_addr.port());

    let safe_custom = CustomMessageNotifyConfig {
        enabled: true,
        name: "safe".into(),
        url: format!("{}/safe", base),
        method: "GET".into(),
        body_template: String::new(),
        headers: HashMap::new(),
    };
    assert!(dispatcher
        .send_custom_notify(&safe_custom, "t", "b")
        .await
        .is_ok());
    assert_eq!(ok_hits.load(Ordering::SeqCst), 1);

    // Redirect to cloud metadata (169.254.169.254) is denied by custom redirect policy
    let ssrf_custom = CustomMessageNotifyConfig {
        enabled: true,
        name: "ssrf".into(),
        url: format!("{}/ssrf", base),
        method: "GET".into(),
        body_template: String::new(),
        headers: HashMap::new(),
    };
    let ssrf_err = dispatcher
        .send_custom_notify(&ssrf_custom, "t", "b")
        .await
        .unwrap_err();
    assert!(
        ssrf_err.to_string().contains("disallowed") || ssrf_err.to_string().contains("redirect"),
        "unexpected ssrf redirect error: {}",
        ssrf_err
    );

    // Excessive redirects (> 5 hops) are rejected
    let loop_custom = CustomMessageNotifyConfig {
        enabled: true,
        name: "loop".into(),
        url: format!("{}/loop", base),
        method: "GET".into(),
        body_template: String::new(),
        headers: HashMap::new(),
    };
    let loop_err = dispatcher
        .send_custom_notify(&loop_custom, "t", "b")
        .await
        .unwrap_err();
    assert!(
        loop_err.to_string().contains("maximum redirect hops")
            || loop_err.to_string().contains("redirect"),
        "unexpected loop redirect error: {}",
        loop_err
    );

    redirect_server.abort();
    ok_server.abort();
}

#[tokio::test]
async fn test_upstream_error_bodies_are_not_reflected_to_callers() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let err_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let err_addr = err_listener.local_addr().unwrap();
    let err_server = tokio::spawn(async move {
        loop {
            if let Ok((mut sock, _)) = err_listener.accept().await {
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req_line = String::from_utf8_lossy(&buf[..n]);
                let resp = if req_line.contains("/cgi-bin/webhook/send") {
                    let body = r#"{"errcode":40001,"errmsg":"SENSITIVE_WECHAT_BOT_SECRET"}"#;
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                        body.len(),
                        body
                    )
                } else if req_line.contains("/cgi-bin/gettoken") {
                    let body = r#"{"errcode":40013,"errmsg":"SENSITIVE_WECHAT_TOKEN_SECRET"}"#;
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                        body.len(),
                        body
                    )
                } else {
                    let body = "SENSITIVE_UPSTREAM_INTERNAL_BODY_9999";
                    format!(
                        "HTTP/1.1 500 Internal Server Error\r\nContent-Length: {}\r\n\r\n{}",
                        body.len(),
                        body
                    )
                };
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        }
    });

    // Default self-hosted dispatcher connects to 127.0.0.1 out of the box
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let base = format!("http://127.0.0.1:{}", err_addr.port());

    let rclone = RcloneTarget {
        id: "rc".into(),
        name: "rc".into(),
        enabled: true,
        host: base.clone(),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 5,
        wait_sync: false,
        regex_mappings: vec![],
        mappings: vec![],
    };
    let rc_err = dispatcher
        .test_or_full_refresh_rclone(&rclone, false)
        .await
        .unwrap_err()
        .to_string();
    assert!(rc_err.contains("500"));
    assert!(!rc_err.contains("SENSITIVE_UPSTREAM_INTERNAL_BODY_9999"));

    let wc_bot = WeChatChannelConfig {
        enabled: true,
        mode: "webhook_bot".into(),
        proxy_url: base.clone(),
        bot_webhook_key: "key".into(),
        ..Default::default()
    };
    let bot_err = dispatcher
        .send_wechat(&wc_bot, "hi")
        .await
        .unwrap_err()
        .to_string();
    assert!(
        bot_err.contains("40001"),
        "expected errcode 40001 in {}",
        bot_err
    );
    assert!(!bot_err.contains("SENSITIVE_WECHAT_BOT_SECRET"));

    let wc_app = WeChatChannelConfig {
        enabled: true,
        mode: "app".into(),
        proxy_url: base.clone(),
        corpid: "corp".into(),
        appsecret: "sec".into(),
        agentid: "1000002".into(),
        ..Default::default()
    };
    let app_err = dispatcher
        .send_wechat(&wc_app, "hi")
        .await
        .unwrap_err()
        .to_string();
    assert!(
        app_err.contains("40013"),
        "expected errcode 40013 in {}",
        app_err
    );
    assert!(!app_err.contains("SENSITIVE_WECHAT_TOKEN_SECRET"));

    let custom = CustomMessageNotifyConfig {
        enabled: true,
        name: "custom".into(),
        url: format!("{}/notify", base),
        method: "POST".into(),
        body_template: r#"{"a":"1"}"#.into(),
        headers: HashMap::new(),
    };
    let custom_err = dispatcher
        .send_custom_notify(&custom, "t", "b")
        .await
        .unwrap_err()
        .to_string();
    assert!(custom_err.contains("500"));
    assert!(!custom_err.contains("SENSITIVE_UPSTREAM_INTERNAL_BODY_9999"));

    err_server.abort();
}

#[tokio::test]
async fn test_lan_client_connect_timeout_fails_fast_on_unreachable_port() {
    let dispatcher = IntegrationDispatcher::new().unwrap();
    // Bind an ephemeral port and immediately drop the listener so TCP connect fails fast.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let unused_port = listener.local_addr().unwrap().port();
    drop(listener);

    let t0 = std::time::Instant::now();
    let res = dispatcher
        .lan_client
        .post(format!("http://127.0.0.1:{}/unreachable", unused_port))
        .send()
        .await;
    assert!(res.is_err(), "request to closed port must fail");
    let err = res.unwrap_err();
    assert!(
        err.is_connect() || err.is_timeout(),
        "expected connect or timeout error, got: {}",
        err
    );
    assert!(
        t0.elapsed() < Duration::from_secs(15),
        "unreachable endpoint must fail fast, took {:?}",
        t0.elapsed()
    );
}
