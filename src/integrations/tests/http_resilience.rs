use super::super::http::{
    drain_and_discard, read_bounded_json, read_bounded_text, MAX_JSON_RESPONSE_BYTES,
};
use super::super::telegram_client::{
    send_telegram_rich_document, send_telegram_rich_message, send_telegram_rich_photo,
    TelegramPhotoPayload, TelegramRichDocumentPayload,
};
use super::super::*;
use super::{parse_metric_value, AbortOnDrop};
use axum::{http::StatusCode, routing::get, routing::post, Json, Router};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn integration_req_count(snapshot: &str, target: &str, outcome: &str) -> f64 {
    parse_metric_value(
        snapshot,
        "strmflow_integration_requests_total",
        &[("target", target), ("outcome", outcome)],
    )
}

#[tokio::test]
async fn test_per_request_timeout_aborts_stalled_body_and_records_metric() {
    let handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");
    let (release_tx, mut release_rx) = tokio::sync::watch::channel(false);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        if let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = [0u8; 512];
            let _ = socket.read(&mut buf).await;
            let _ = socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1024\r\n\r\n")
                .await;
            let _ = socket.flush().await;
            let _ = release_rx.wait_for(|&done| done).await;
        }
    }));

    let snap_before = handle.render();
    let timeout_before = integration_req_count(&snap_before, "workflow_http", "timeout");

    let dispatcher = IntegrationDispatcher::new()
        .expect("build dispatcher")
        .with_workflow_http_timeout(Duration::from_millis(250));
    let started = Instant::now();
    let err = dispatcher
        .send_workflow_http_request("GET", &format!("http://{}/stall", addr), &[], None)
        .await
        .unwrap_err();
    let elapsed = started.elapsed();
    let _ = release_tx.send(true);

    assert!(
        elapsed < Duration::from_secs(5),
        "per-request timeout should abort stalled body promptly, took {:?}",
        elapsed
    );
    let req_err = err
        .downcast_ref::<reqwest::Error>()
        .expect("expected reqwest::Error");
    assert!(req_err.is_timeout(), "expected timeout error, got {}", err);

    let snap_after = handle.render();
    assert!(
        integration_req_count(&snap_after, "workflow_http", "timeout") - timeout_before >= 1.0,
        "expected workflow_http timeout metric increment"
    );
}

#[tokio::test]
async fn test_mid_body_tcp_reset_surfaces_error_for_workflow_alist_and_rclone() {
    let handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf).await;
                let _ = socket
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4096\r\n\r\n{\"code\":200")
                    .await;
                let _ = socket.flush().await;
                drop(socket);
            });
        }
    }));

    let snap_before = handle.render();
    let wf_net_before = integration_req_count(&snap_before, "workflow_http", "network");
    let alist_net_before = integration_req_count(&snap_before, "alist", "network");
    let rclone_net_before = integration_req_count(&snap_before, "rclone", "network");

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let base_url = format!("http://{}", addr);

    assert!(
        dispatcher
            .send_workflow_http_request("GET", &format!("{}/reset", base_url), &[], None)
            .await
            .is_err(),
        "workflow HTTP must fail on truncated mid-body TCP close"
    );

    let alist_target = AlistTarget {
        id: "a-reset".into(),
        name: "AlistReset".into(),
        enabled: true,
        host: base_url.clone(),
        token: String::new(),
        timeout_seconds: 5,
        regex_mappings: vec![],
        mappings: vec![],
    };
    assert!(
        dispatcher.test_alist(&alist_target).await.is_err(),
        "test_alist must fail on truncated mid-body TCP close"
    );

    let rclone_target = RcloneTarget {
        id: "r-reset".into(),
        name: "RcloneReset".into(),
        enabled: true,
        host: base_url,
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 5,
        wait_sync: true,
        regex_mappings: vec![],
        mappings: vec![],
    };
    assert!(
        dispatcher
            .test_or_full_refresh_rclone(&rclone_target, false)
            .await
            .is_err(),
        "test_or_full_refresh_rclone must fail on truncated mid-body TCP close"
    );

    let snap_after = handle.render();
    assert!(integration_req_count(&snap_after, "workflow_http", "network") - wf_net_before >= 1.0);
    assert!(integration_req_count(&snap_after, "alist", "network") - alist_net_before >= 1.0);
    assert!(integration_req_count(&snap_after, "rclone", "network") - rclone_net_before >= 1.0);
}

#[tokio::test]
async fn test_bounded_http_body_helpers_enforce_caps_and_drain() {
    let app = Router::new()
        .route("/large-text", get(|| async { "a".repeat(2048) }))
        .route(
            "/large-json",
            get(|| async { Json(json!({ "data": "x".repeat(2048) })) }),
        )
        .route(
            "/emby-large-json",
            get(|| async { Json(json!({ "Items": [{ "Path": "p".repeat(3 * 1024 * 1024) }] })) }),
        )
        .route("/small", get(|| async { "hello" }));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    let base_url = format!("http://{}", addr);
    let dispatcher = IntegrationDispatcher::new().unwrap();

    let resp_text = dispatcher
        .lan_client
        .get(format!("{}/large-text", base_url))
        .send()
        .await
        .unwrap();
    let text = read_bounded_text(resp_text, 512).await.unwrap();
    assert_eq!(text.len(), 512);

    let resp_json = dispatcher
        .lan_client
        .get(format!("{}/large-json", base_url))
        .send()
        .await
        .unwrap();
    assert!(
        read_bounded_json::<serde_json::Value>(resp_json, 512)
            .await
            .is_err(),
        "read_bounded_json must reject payloads exceeding max_bytes"
    );

    let resp_emby_large = dispatcher
        .lan_client
        .get(format!("{}/emby-large-json", base_url))
        .send()
        .await
        .unwrap();
    let parsed_large =
        read_bounded_json::<serde_json::Value>(resp_emby_large, MAX_JSON_RESPONSE_BYTES)
            .await
            .expect("MAX_JSON_RESPONSE_BYTES must accommodate large >2 MiB Emby payloads");
    assert_eq!(
        parsed_large["Items"][0]["Path"]
            .as_str()
            .map(str::len)
            .unwrap_or(0),
        3 * 1024 * 1024
    );

    let resp_small = dispatcher
        .lan_client
        .get(format!("{}/small", base_url))
        .send()
        .await
        .unwrap();
    drain_and_discard(resp_small, 1024).await;

    let resp_oversized = dispatcher
        .lan_client
        .get(format!("{}/large-text", base_url))
        .send()
        .await
        .unwrap();
    drain_and_discard(resp_oversized, 256).await;
}

#[tokio::test]
async fn test_telegram_5xx_and_timeout_do_not_cascade_fallbacks() {
    let rich_hits = Arc::new(AtomicUsize::new(0));
    let photo_hits = Arc::new(AtomicUsize::new(0));
    let msg_hits = Arc::new(AtomicUsize::new(0));
    let timeout_photo_hits = Arc::new(AtomicUsize::new(0));
    let timeout_msg_hits = Arc::new(AtomicUsize::new(0));
    let (timeout_release_tx, timeout_release_rx) = tokio::sync::watch::channel(false);

    let app = Router::new()
        .route(
            "/botTOK5XX/sendRichMessage",
            post({
                let hits = Arc::clone(&rich_hits);
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    (
                        StatusCode::BAD_GATEWAY,
                        Json(json!({ "ok": false, "description": "Bad Gateway" })),
                    )
                }
            }),
        )
        .route(
            "/botTOK5XX/sendPhoto",
            post({
                let hits = Arc::clone(&photo_hits);
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({ "ok": true }))
                }
            }),
        )
        .route(
            "/botTOK5XX/sendMessage",
            post({
                let hits = Arc::clone(&msg_hits);
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({ "ok": true }))
                }
            }),
        )
        .route(
            "/botTOKTO/sendPhoto",
            post({
                let hits = Arc::clone(&timeout_photo_hits);
                let release_rx = timeout_release_rx.clone();
                move || {
                    let hits = Arc::clone(&hits);
                    let mut release_rx = release_rx.clone();
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        let _ = release_rx.wait_for(|&done| done).await;
                        Json(json!({ "ok": true }))
                    }
                }
            }),
        )
        .route(
            "/botTOKTO/sendMessage",
            post({
                let hits = Arc::clone(&timeout_msg_hits);
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({ "ok": true }))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_telegram_api_base(format!("http://{}", addr));

    let card = EmbyMediaNotifyCard {
        media_kind: "movie".into(),
        title: "Resilience Movie".into(),
        poster_bytes: Some(vec![0xFF, 0xD8, 0xFF, 0xE0]),
        poster_content_type: Some("image/jpeg"),
        ..Default::default()
    };

    let mut cfg = AppConfig::default();
    cfg.telegram.enabled = true;
    cfg.telegram.bot_token = "TOK5XX".into();
    cfg.telegram.chat_id = "-100123".into();
    cfg.telegram.parse_mode = "rich_html".into();
    cfg.telegram.use_google_proxy = false;
    cfg.telegram.notify_emby_event = true;

    let res_5xx = dispatcher
        .broadcast_emby_media_notification(&cfg, &dispatcher.lan_client, &card)
        .await;
    assert_eq!(rich_hits.load(Ordering::SeqCst), 3);
    assert_eq!(photo_hits.load(Ordering::SeqCst), 0);
    assert_eq!(msg_hits.load(Ordering::SeqCst), 0);
    assert!(
        res_5xx.iter().any(|m| m.contains("Telegram 发送失败")),
        "expected Telegram failure message, got {:?}",
        res_5xx
    );

    let short_client = reqwest::Client::builder()
        .no_proxy()
        .read_timeout(Duration::from_millis(250))
        .build()
        .unwrap();
    cfg.telegram.bot_token = "TOKTO".into();
    cfg.telegram.parse_mode = "html".into();
    cfg.telegram.use_google_proxy = true;

    let res_timeout = dispatcher
        .broadcast_emby_media_notification(&cfg, &short_client, &card)
        .await;
    let _ = timeout_release_tx.send(true);
    assert_eq!(timeout_photo_hits.load(Ordering::SeqCst), 3);
    assert_eq!(timeout_msg_hits.load(Ordering::SeqCst), 0);
    assert!(
        res_timeout.iter().any(|m| m.contains("Telegram 发送失败")),
        "expected Telegram timeout failure message, got {:?}",
        res_timeout
    );
}

#[tokio::test]
async fn test_telegram_http200_ok_false_and_overflow_chunk_error() {
    let handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");

    let app = Router::new()
        .route(
            "/botSECRET_OKF/sendMessage",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "ok": false,
                        "error_code": 400,
                        "description": "Bad Request: token SECRET_OKF rejected"
                    })),
                )
            }),
        )
        .route(
            "/botSECRET_OKF/sendPhoto",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "ok": false,
                        "error_code": 400,
                        "description": "Bad Request: invalid photo for SECRET_OKF"
                    })),
                )
            }),
        )
        .route(
            "/botSECRET_OKF/sendRichMessage",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "ok": false,
                        "error_code": 429,
                        "parameters": { "retry_after": 1 },
                        "description": "Too Many Requests for SECRET_OKF"
                    })),
                )
            }),
        )
        .route(
            "/botOVERFLOW_TOK/sendPhoto",
            post(|| async { (StatusCode::OK, Json(json!({ "ok": true }))) }),
        )
        .route(
            "/botOVERFLOW_TOK/sendMessage",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "ok": false,
                        "error_code": 400,
                        "description": "Bad Request: overflow chunk rejected"
                    })),
                )
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let snap_before = handle.render();
    let tg_app_err_before = integration_req_count(&snap_before, "telegram", "app_error");

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_telegram_api_base(format!("http://{}", addr));

    let tg = TelegramChannelConfig {
        enabled: true,
        bot_token: "SECRET_OKF".into(),
        chat_id: "-100123".into(),
        ..Default::default()
    };

    let msg_err = dispatcher
        .send_telegram(&dispatcher.lan_client, &tg, "hello")
        .await
        .unwrap_err();
    assert!(!msg_err.to_string().contains("SECRET_OKF"));

    let photo_bytes = [0xFFu8, 0xD8, 0xFF, 0xE0];
    let photo_err = send_telegram_rich_photo(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "emby_event",
        &TelegramPhotoPayload {
            caption: "caption",
            parse_mode: None,
            reply_markup: None,
            photo_bytes: &photo_bytes,
            photo_content_type: "image/jpeg",
        },
    )
    .await
    .unwrap_err()
    .into_anyhow();
    assert!(!photo_err.to_string().contains("SECRET_OKF"));

    let rich_err = send_telegram_rich_document(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "emby_event",
        &TelegramRichDocumentPayload {
            is_markdown: false,
            content: "<p>hello</p>",
            reply_markup: None,
            inline_photo: None,
        },
    )
    .await
    .unwrap_err();
    assert!(!rich_err.allows_format_fallback());
    let rich_err_msg = rich_err.into_anyhow().to_string();
    assert!(rich_err_msg.contains("429"));
    assert!(!rich_err_msg.contains("SECRET_OKF"));

    let tg_overflow = TelegramChannelConfig {
        enabled: true,
        bot_token: "OVERFLOW_TOK".into(),
        chat_id: "-100123".into(),
        ..Default::default()
    };
    let long_caption = format!("{}\n{}", "a".repeat(900), "b".repeat(400));
    let overflow_err = send_telegram_rich_photo(
        &dispatcher,
        &dispatcher.lan_client,
        &tg_overflow,
        "emby_event",
        &TelegramPhotoPayload {
            caption: &long_caption,
            parse_mode: None,
            reply_markup: None,
            photo_bytes: &photo_bytes,
            photo_content_type: "image/jpeg",
        },
    )
    .await
    .expect_err("overflow chunk delivery failure must be propagated");
    assert!(
        !overflow_err.allows_format_fallback(),
        "post-sendPhoto overflow failure must not allow format fallback resend"
    );

    let snap_after = handle.render();
    assert!(
        integration_req_count(&snap_after, "telegram", "app_error") - tg_app_err_before >= 4.0,
        "expected telegram app_error metric increments for HTTP 200 ok=false responses"
    );
}

#[tokio::test]
async fn test_alist_http200_non200_code_reports_failure_and_app_error_metric() {
    let handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");

    let app = Router::new()
        .route(
            "/api/fs/list",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({ "code": 401, "message": "token ALIST_SECRET expired" })),
                )
            }),
        )
        .route(
            "/api/public/settings",
            get(|| async {
                (
                    StatusCode::OK,
                    Json(json!({ "code": 500, "message": "backend down ALIST_SECRET" })),
                )
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let snap_before = handle.render();
    let app_err_before = integration_req_count(&snap_before, "alist", "app_error");

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let target = AlistTarget {
        id: "al-err".into(),
        name: "AlistErr".into(),
        enabled: true,
        host: format!("http://{}", addr),
        token: "ALIST_SECRET".into(),
        timeout_seconds: 10,
        regex_mappings: vec![],
        mappings: vec![],
    };

    let logs = dispatcher
        .notify_alist(
            std::slice::from_ref(&target),
            &[("/Movies/Demo/a.mkv".into(), false)],
        )
        .await;
    assert_eq!(logs.len(), 1);
    assert!(logs[0].contains("code=401"), "unexpected log: {}", logs[0]);
    assert!(!logs[0].contains("ALIST_SECRET"));
    assert!(!logs[0].contains("expired"));

    let test_err = dispatcher.test_alist(&target).await.unwrap_err();
    assert!(
        test_err.to_string().contains("code 500"),
        "unexpected test error: {}",
        test_err
    );
    assert!(!test_err.to_string().contains("ALIST_SECRET"));
    assert!(!test_err.to_string().contains("backend down"));

    let snap_after = handle.render();
    assert!(
        integration_req_count(&snap_after, "alist", "app_error") - app_err_before >= 2.0,
        "expected alist app_error metric increments"
    );
}

#[tokio::test]
async fn test_rclone_http200_error_and_failed_result_report_failure_and_app_error_metric() {
    let handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");

    let app = Router::new()
        .route(
            "/err/vfs/refresh",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({ "error": "directory not found RC_SECRET" })),
                )
            }),
        )
        .route(
            "/partial/vfs/refresh",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "result": {
                            "Movies": "OK",
                            "TV": "file does not exist"
                        }
                    })),
                )
            }),
        )
        .route(
            "/err/rc/noop",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({ "error": "auth failed RC_SECRET" })),
                )
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    let base_url = format!("http://{}", addr);

    let snap_before = handle.render();
    let app_err_before = integration_req_count(&snap_before, "rclone", "app_error");

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let err_target = RcloneTarget {
        id: "rc-err".into(),
        name: "RcloneErr".into(),
        enabled: true,
        host: format!("{}/err", base_url),
        endpoint: "/vfs/refresh".into(),
        username: "admin".into(),
        password: "RC_SECRET".into(),
        clear_password: false,
        timeout_seconds: 10,
        wait_sync: true,
        regex_mappings: vec![],
        mappings: vec![],
    };
    let partial_target = RcloneTarget {
        id: "rc-partial".into(),
        name: "RclonePartial".into(),
        host: format!("{}/partial", base_url),
        ..err_target.clone()
    };
    let hints = vec![RcloneRefreshHint {
        path: "/Movies/Demo/a.mkv".into(),
        is_dir: false,
        is_deleted: false,
    }];

    let logs = dispatcher
        .notify_rclone(&[], &[err_target.clone(), partial_target], &hints, true)
        .await;
    assert_eq!(logs.len(), 2);
    assert!(
        logs[0].contains("刷新失败") && logs[0].contains("应用层错误"),
        "unexpected log: {}",
        logs[0]
    );
    assert!(!logs[0].contains("RC_SECRET"));
    assert!(!logs[0].contains("directory not found"));
    assert!(
        logs[1].contains("刷新失败") && logs[1].contains("应用层错误"),
        "unexpected log: {}",
        logs[1]
    );
    assert!(!logs[1].contains("file does not exist"));

    let test_err = dispatcher
        .test_or_full_refresh_rclone(&err_target, false)
        .await
        .unwrap_err();
    assert!(
        test_err.to_string().contains("返回应用层错误"),
        "unexpected error: {}",
        test_err
    );
    assert!(!test_err.to_string().contains("RC_SECRET"));
    assert!(!test_err.to_string().contains("auth failed"));

    let snap_after = handle.render();
    assert!(
        integration_req_count(&snap_after, "rclone", "app_error") - app_err_before >= 3.0,
        "expected rclone app_error metric increments"
    );
}

#[tokio::test]
async fn test_emby_manual_force_refresh_isolates_server_and_item_failures() {
    let bad_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let bad_addr = bad_listener.local_addr().unwrap();
    let _bad_server = AbortOnDrop(tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = bad_listener.accept().await else {
                break;
            };
            drop(socket);
        }
    }));

    let good_app = Router::new()
        .route(
            "/emby/Items",
            get(|| async {
                Json(json!({
                    "Items": [
                        { "Id": "item-bad" },
                        { "Id": "item-ok" }
                    ]
                }))
            }),
        )
        .route(
            "/emby/Items/item-bad/Refresh",
            post(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
        )
        .route(
            "/emby/Items/item-ok/Refresh",
            post(|| async { StatusCode::NO_CONTENT }),
        );
    let good_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let good_addr = good_listener.local_addr().unwrap();
    let _good_server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(good_listener, good_app).await;
    }));

    let servers = vec![
        EmbyServerConfig {
            id: "emby-bad".into(),
            name: "EmbyBad".into(),
            server_type: crate::models::MediaServerType::Emby,
            enabled: true,
            host: format!("http://{}", bad_addr),
            public_host: String::new(),
            api_key: "key".into(),
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            time_delay: 0,
            path_mappings: vec![],
        },
        EmbyServerConfig {
            id: "emby-good".into(),
            name: "EmbyGood".into(),
            server_type: crate::models::MediaServerType::Emby,
            enabled: true,
            host: format!("http://{}", good_addr),
            public_host: String::new(),
            api_key: "key".into(),
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            time_delay: 0,
            path_mappings: vec![],
        },
    ];

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let results = dispatcher
        .manual_force_refresh_emby_with_options(
            &servers,
            None,
            "/strm/Movies/Demo.strm",
            EmbyManualRefreshOptions {
                refresh_mode: None,
                replace_all_metadata: false,
                replace_all_images: true,
                sync_external_subtitles: false,
                extract_missing_media_info: false,
            },
        )
        .await
        .expect("healthy Emby server must succeed despite sibling server failure");

    assert_eq!(results.len(), 2);
    assert!(
        results[0].contains("Emby [EmbyBad] 刷新失败"),
        "expected per-server failure entry, got: {}",
        results[0]
    );
    assert!(
        results[1].contains("Emby [EmbyGood] 深度刷新部分成功")
            && results[1].contains("ItemId=[item-ok]")
            && results[1].contains("失败=[item-bad(HTTP 500)]"),
        "expected partial item refresh report, got: {}",
        results[1]
    );
}

#[test]
fn test_parse_retry_after_delta_seconds_and_http_date() {
    use super::super::http::parse_retry_after;
    use chrono::TimeZone;
    use reqwest::header::{HeaderMap, HeaderValue, RETRY_AFTER};

    let now = chrono::Utc
        .with_ymd_and_hms(2026, 12, 21, 12, 0, 0)
        .unwrap();

    let mut headers = HeaderMap::new();
    headers.insert(RETRY_AFTER, HeaderValue::from_static(" 7 "));
    assert_eq!(
        parse_retry_after(&headers, now),
        Some(Duration::from_secs(7))
    );

    headers.insert(RETRY_AFTER, HeaderValue::from_static("0"));
    assert_eq!(parse_retry_after(&headers, now), Some(Duration::ZERO));

    headers.insert(
        RETRY_AFTER,
        HeaderValue::from_static("Mon, 21 Dec 2026 12:00:15 GMT"),
    );
    assert_eq!(
        parse_retry_after(&headers, now),
        Some(Duration::from_secs(15))
    );

    headers.insert(
        RETRY_AFTER,
        HeaderValue::from_static("Mon, 21 Dec 2026 11:59:00 GMT"),
    );
    assert_eq!(parse_retry_after(&headers, now), Some(Duration::ZERO));

    headers.insert(RETRY_AFTER, HeaderValue::from_static("invalid-value"));
    assert_eq!(parse_retry_after(&headers, now), None);
}

#[test]
fn test_circuit_breaker_closed_open_half_open_and_retry_after() {
    use super::super::http::{CircuitBreakerPolicy, CircuitBreakerRegistry, IntegrationTarget};

    let registry = Arc::new(CircuitBreakerRegistry::new());
    let policy = CircuitBreakerPolicy {
        failure_threshold: 2,
        base_cooldown: Duration::from_secs(15),
        max_cooldown: Duration::from_secs(60),
    };
    let host = "http://127.0.0.1:5572";

    let p1 = registry
        .acquire(IntegrationTarget::Rclone, host, policy)
        .expect("closed circuit must issue permit");
    p1.record_failure(None);
    assert!(
        registry.is_open(IntegrationTarget::Rclone, host).is_none(),
        "single failure below threshold must keep circuit closed"
    );

    let p2 = registry
        .acquire(IntegrationTarget::Rclone, host, policy)
        .expect("closed circuit must issue second permit");
    p2.record_failure(Some(Duration::from_secs(30)));
    let remaining = registry
        .is_open(IntegrationTarget::Rclone, host)
        .expect("reaching failure threshold must open circuit");
    assert!(
        remaining > Duration::from_secs(15) && remaining <= Duration::from_secs(30),
        "Retry-After within [base_cooldown, max_cooldown] should govern cooldown, got {:?}",
        remaining
    );
    assert!(
        registry.is_open(IntegrationTarget::Alist, host).is_none(),
        "breaker state must be isolated per IntegrationTarget on the same host"
    );
    assert!(
        registry
            .acquire(IntegrationTarget::Rclone, host, policy)
            .is_err(),
        "open circuit must reject callers during cooldown"
    );

    registry.expire_open_for_test(IntegrationTarget::Rclone, host);
    let probe = registry
        .acquire(IntegrationTarget::Rclone, host, policy)
        .expect("expired cooldown must allow single half-open probe");
    assert!(
        registry
            .acquire(IntegrationTarget::Rclone, host, policy)
            .is_err(),
        "concurrent caller while half-open probe is in flight must be rejected"
    );

    drop(probe);
    let probe_fail = registry
        .acquire(IntegrationTarget::Rclone, host, policy)
        .expect("dropped unresolved half-open permit must release probe slot");
    probe_fail.record_failure(Some(Duration::from_secs(120)));
    let reopened_remaining = registry
        .is_open(IntegrationTarget::Rclone, host)
        .expect("failed half-open probe must immediately re-open circuit");
    assert!(
        reopened_remaining <= policy.max_cooldown,
        "re-opened cooldown must be clamped to max_cooldown, got {:?}",
        reopened_remaining
    );

    registry.expire_open_for_test(IntegrationTarget::Rclone, host);
    let probe_retry = registry
        .acquire(IntegrationTarget::Rclone, host, policy)
        .expect("re-expired cooldown must allow half-open probe");
    probe_retry.record_success();

    assert!(
        registry.is_open(IntegrationTarget::Rclone, host).is_none(),
        "successful half-open probe must close circuit"
    );

    for _ in 0..2 {
        registry
            .acquire(IntegrationTarget::Rclone, host, policy)
            .unwrap()
            .record_failure(None);
    }
    assert!(registry.is_open(IntegrationTarget::Rclone, host).is_some());
    registry.clear();
    assert!(
        registry.is_open(IntegrationTarget::Rclone, host).is_none(),
        "clear must reset all breaker state"
    );
}

#[tokio::test]
async fn test_rclone_retries_429_retry_after_and_transient_5xx_without_retrying_401_403() {
    use axum::http::header::RETRY_AFTER;
    use axum::response::IntoResponse;

    let hits_429 = Arc::new(AtomicUsize::new(0));
    let hits_5xx = Arc::new(AtomicUsize::new(0));
    let hits_401 = Arc::new(AtomicUsize::new(0));
    let hits_403 = Arc::new(AtomicUsize::new(0));

    let app = Router::new()
        .route(
            "/rl429/vfs/refresh",
            post({
                let hits = Arc::clone(&hits_429);
                move || async move {
                    let n = hits.fetch_add(1, Ordering::SeqCst) + 1;
                    if n == 1 {
                        (
                            StatusCode::TOO_MANY_REQUESTS,
                            [(RETRY_AFTER, "1")],
                            Json(json!({ "error": "rate limited" })),
                        )
                            .into_response()
                    } else {
                        (
                            StatusCode::OK,
                            Json(json!({ "result": { "Movies": "OK" } })),
                        )
                            .into_response()
                    }
                }
            }),
        )
        .route(
            "/flaky5xx/vfs/refresh",
            post({
                let hits = Arc::clone(&hits_5xx);
                move || async move {
                    let n = hits.fetch_add(1, Ordering::SeqCst) + 1;
                    if n < 3 {
                        StatusCode::SERVICE_UNAVAILABLE.into_response()
                    } else {
                        (
                            StatusCode::OK,
                            Json(json!({ "result": { "Movies": "OK" } })),
                        )
                            .into_response()
                    }
                }
            }),
        )
        .route(
            "/auth401/vfs/refresh",
            post({
                let hits = Arc::clone(&hits_401);
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    StatusCode::UNAUTHORIZED
                }
            }),
        )
        .route(
            "/auth403/vfs/refresh",
            post({
                let hits = Arc::clone(&hits_403);
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    StatusCode::FORBIDDEN
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    let base_url = format!("http://{}", addr);

    let make_target = |id: &str, path_prefix: &str| RcloneTarget {
        id: id.into(),
        name: id.into(),
        enabled: true,
        host: format!("{}{}", base_url, path_prefix),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 10,
        wait_sync: true,
        regex_mappings: vec![],
        mappings: vec![],
    };
    let hints = vec![RcloneRefreshHint {
        path: "/Movies/Demo/a.mkv".into(),
        is_dir: false,
        is_deleted: false,
    }];

    let dispatcher = IntegrationDispatcher::new().unwrap();

    let t0 = Instant::now();
    let report_429 = dispatcher
        .notify_rclone_report(&[], &[make_target("rc-429", "/rl429")], &hints, true)
        .await;
    let elapsed_429 = t0.elapsed();
    assert_eq!(report_429.succeeded, 1);
    assert!(!report_429.has_failures());
    assert_eq!(hits_429.load(Ordering::SeqCst), 2);
    assert!(
        elapsed_429 >= Duration::from_millis(900),
        "429 Retry-After: 1 must be honored before retrying, took {:?}",
        elapsed_429
    );

    let report_5xx = dispatcher
        .notify_rclone_report(&[], &[make_target("rc-5xx", "/flaky5xx")], &hints, true)
        .await;
    assert_eq!(report_5xx.succeeded, 1);
    assert!(!report_5xx.has_failures());
    assert_eq!(hits_5xx.load(Ordering::SeqCst), 3);

    let report_401 = dispatcher
        .notify_rclone_report(&[], &[make_target("rc-401", "/auth401")], &hints, true)
        .await;
    assert_eq!(report_401.succeeded, 0);
    assert_eq!(report_401.failed.len(), 1);
    assert_eq!(
        hits_401.load(Ordering::SeqCst),
        1,
        "HTTP 401 must not be retried"
    );

    let report_403 = dispatcher
        .notify_rclone_report(&[], &[make_target("rc-403", "/auth403")], &hints, true)
        .await;
    assert_eq!(report_403.succeeded, 0);
    assert_eq!(report_403.failed.len(), 1);
    assert_eq!(
        hits_403.load(Ordering::SeqCst),
        1,
        "HTTP 403 must not be retried"
    );
}

#[tokio::test]
async fn test_rclone_batch_opens_circuit_breaker_and_skips_remaining_directories() {
    let hits = Arc::new(AtomicUsize::new(0));
    let app = Router::new().route(
        "/vfs/refresh",
        post({
            let hits = Arc::clone(&hits);
            move || async move {
                hits.fetch_add(1, Ordering::SeqCst);
                StatusCode::BAD_GATEWAY
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let target = RcloneTarget {
        id: "rc-down".into(),
        name: "RcloneDown".into(),
        enabled: true,
        host: format!("http://{}", addr),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 10,
        wait_sync: true,
        regex_mappings: vec![],
        mappings: vec![],
    };
    let hints: Vec<RcloneRefreshHint> = (0..20)
        .map(|i| RcloneRefreshHint {
            path: format!("/Lib{}/Show{}/ep.mkv", i, i),
            is_dir: false,
            is_deleted: false,
        })
        .collect();

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let report = dispatcher
        .notify_rclone_report(&[], std::slice::from_ref(&target), &hints, true)
        .await;
    let first_batch_hits = hits.load(Ordering::SeqCst);
    assert_eq!(report.succeeded, 0);
    assert!(report.has_failures());
    assert!(
        report.failed.iter().any(|m| m.contains("熔断")),
        "expected circuit breaker summary in failures, got: {:?}",
        report.failed
    );
    assert!(
        first_batch_hits < 20,
        "breaker must stop dispatching remaining waves (expected < 20 hits vs 60 without breaker, got {})",
        first_batch_hits
    );

    let second_report = dispatcher
        .notify_rclone_report(&[], std::slice::from_ref(&target), &hints[..2], true)
        .await;
    assert_eq!(second_report.succeeded, 0);
    assert!(second_report.has_failures());
    assert_eq!(
        hits.load(Ordering::SeqCst),
        first_batch_hits,
        "subsequent call during breaker cooldown must fast-fail with zero upstream requests"
    );

    dispatcher.update_outbound_policy(false, &[]);
    let _ = dispatcher
        .notify_rclone_report(&[], &[target], &hints[..1], true)
        .await;
    assert!(
        hits.load(Ordering::SeqCst) > first_batch_hits,
        "update_outbound_policy must clear circuit breaker state"
    );
}

#[tokio::test]
async fn test_rclone_refresh_aborts_promptly_on_cancellation() {
    use crate::job_control::JobControl;
    use axum::http::header::RETRY_AFTER;
    use axum::response::IntoResponse;

    let slow_entered = Arc::new(tokio::sync::Notify::new());
    let (slow_release_tx, slow_release_rx) = tokio::sync::watch::channel(false);
    let retry_entered = Arc::new(tokio::sync::Notify::new());

    let app = Router::new()
        .route(
            "/slow/vfs/refresh",
            post({
                let entered = Arc::clone(&slow_entered);
                let release_rx = slow_release_rx.clone();
                move || {
                    let entered = Arc::clone(&entered);
                    let mut release_rx = release_rx.clone();
                    async move {
                        entered.notify_one();
                        let _ = release_rx.wait_for(|&done| done).await;
                        StatusCode::OK
                    }
                }
            }),
        )
        .route(
            "/retry-after/vfs/refresh",
            post({
                let entered = Arc::clone(&retry_entered);
                move || {
                    let entered = Arc::clone(&entered);
                    async move {
                        entered.notify_one();
                        (
                            StatusCode::TOO_MANY_REQUESTS,
                            [(RETRY_AFTER, "5")],
                            Json(json!({ "error": "slow down" })),
                        )
                            .into_response()
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    let base_url = format!("http://{}", addr);

    let slow_target = RcloneTarget {
        id: "rc-slow".into(),
        name: "RcloneSlow".into(),
        enabled: true,
        host: format!("{}/slow", base_url),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 15,
        wait_sync: true,
        regex_mappings: vec![],
        mappings: vec![],
    };
    let hints: Vec<RcloneRefreshHint> = (0..10)
        .map(|i| RcloneRefreshHint {
            path: format!("/SlowLib{}/Item{}/a.mkv", i, i),
            is_dir: false,
            is_deleted: false,
        })
        .collect();

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let ctrl = Arc::new(JobControl::new());
    let ctrl_cancel = Arc::clone(&ctrl);
    let slow_entered_wait = Arc::clone(&slow_entered);
    tokio::spawn(async move {
        slow_entered_wait.notified().await;
        ctrl_cancel.cancel();
    });

    let t0 = Instant::now();
    let report = dispatcher
        .notify_rclone_report_with_control(&[], &[slow_target], &hints, true, Some(&ctrl))
        .await;
    let elapsed = t0.elapsed();
    let _ = slow_release_tx.send(true);
    assert!(
        elapsed < Duration::from_secs(3),
        "JobControl cancellation must abort Rclone batch promptly, took {:?}",
        elapsed
    );
    assert!(
        report.failed.iter().any(|m| m.contains("已取消")),
        "expected cancellation failure message, got: {:?}",
        report.failed
    );

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let shutdown_dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_shutdown_rx(shutdown_rx);
    let retry_target = RcloneTarget {
        id: "rc-retry-cancel".into(),
        name: "RcloneRetryCancel".into(),
        enabled: true,
        host: format!("{}/retry-after", base_url),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 15,
        wait_sync: true,
        regex_mappings: vec![],
        mappings: vec![],
    };
    let retry_entered_wait = Arc::clone(&retry_entered);
    tokio::spawn(async move {
        retry_entered_wait.notified().await;
        let _ = shutdown_tx.send(true);
    });

    let t1 = Instant::now();
    let err = shutdown_dispatcher
        .test_or_full_refresh_rclone(&retry_target, true)
        .await
        .expect_err("shutdown cancellation during Retry-After sleep must fail");
    let elapsed_retry_cancel = t1.elapsed();
    assert!(
        elapsed_retry_cancel < Duration::from_secs(3),
        "shutdown signal must interrupt Retry-After delay promptly, took {:?}",
        elapsed_retry_cancel
    );
    assert!(
        err.to_string().contains("已取消"),
        "expected cancellation error, got: {}",
        err
    );
}

#[tokio::test]
async fn test_circuit_breaker_target_key_isolates_reverse_proxy_paths_and_moviepilot_instances() {
    use super::super::http::circuit_breaker_target_key;

    assert_eq!(
        circuit_breaker_target_key(
            "https://User:Pass@RC.Example.com:443/a/vfs/refresh/?_async=true#frag"
        ),
        "https://rc.example.com/a/vfs/refresh"
    );
    assert_eq!(
        circuit_breaker_target_key("https://rc.example.com/b/vfs/refresh?_async=true"),
        "https://rc.example.com/b/vfs/refresh"
    );
    assert_ne!(
        circuit_breaker_target_key("http://127.0.0.1:5572/vfs/fail500"),
        circuit_breaker_target_key("http://127.0.0.1:5572/vfs/apperr")
    );

    let app = Router::new()
        .route(
            "/mp-down/api/v1/media/recognize",
            get(|| async { StatusCode::BAD_GATEWAY }),
        )
        .route(
            "/mp-ok/api/v1/media/recognize",
            get(|| async {
                Json(json!({
                    "meta_info": { "resource_pix": "2160p" },
                    "media_info": { "tmdb_id": "42", "year": "2026" }
                }))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let mp_down = MoviePilotConfig {
        enabled: true,
        host: format!("http://{}/mp-down", addr),
        api_key: String::new(),
        timeout_seconds: 5,
        enable_recognize_fallback: true,
        ..MoviePilotConfig::default()
    };
    let mp_ok = MoviePilotConfig {
        host: format!("http://{}/mp-ok", addr),
        ..mp_down.clone()
    };

    for i in 0..3 {
        let res = super::super::moviepilot::recognize_media_fallback(
            &dispatcher,
            &mp_down,
            &format!("Down Title {}", i),
        )
        .await;
        assert!(res.is_none());
    }

    let ok_res =
        super::super::moviepilot::recognize_media_fallback(&dispatcher, &mp_ok, "Healthy Title")
            .await
            .expect("distinct MoviePilot instance behind same proxy must remain isolated");
    assert_eq!(ok_res.tmdb_id, "42");
}

#[test]
fn test_circuit_breaker_record_failure_enforces_max_entries_after_eviction() {
    use super::super::http::{
        CircuitBreakerPolicy, CircuitBreakerRegistry, IntegrationTarget,
        CIRCUIT_BREAKER_MAX_ENTRIES,
    };

    let registry = Arc::new(CircuitBreakerRegistry::new());
    let policy = CircuitBreakerPolicy {
        failure_threshold: 2,
        base_cooldown: Duration::from_secs(5),
        max_cooldown: Duration::from_secs(10),
    };

    let evicted_permit = registry
        .acquire(IntegrationTarget::Rclone, "http://evicted.local/a", policy)
        .expect("initial permit");

    for i in 0..CIRCUIT_BREAKER_MAX_ENTRIES {
        let host = format!("http://filler-{}.local/vfs", i);
        registry
            .acquire(IntegrationTarget::Rclone, &host, policy)
            .expect("filler permit")
            .record_success();
    }
    assert_eq!(registry.entry_count(), CIRCUIT_BREAKER_MAX_ENTRIES);

    evicted_permit.record_failure(None);
    assert_eq!(
        registry.entry_count(),
        CIRCUIT_BREAKER_MAX_ENTRIES,
        "record_failure must enforce CIRCUIT_BREAKER_MAX_ENTRIES when re-inserting an evicted key"
    );
}

#[tokio::test]
async fn test_send_measured_with_retry_half_open_probe_is_single_shot() {
    use super::super::http::{
        send_measured_with_retry, CancelSignal, CircuitBreakerPolicy, IntegrationTarget,
        ResiliencePolicy, RetryPolicy,
    };

    let hits = Arc::new(AtomicUsize::new(0));
    let app = Router::new().route(
        "/probe",
        get({
            let hits = Arc::clone(&hits);
            move || async move {
                hits.fetch_add(1, Ordering::SeqCst);
                StatusCode::BAD_GATEWAY
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    let url = format!("http://{}/probe", addr);

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let policy = ResiliencePolicy {
        retry: RetryPolicy {
            max_attempts: 3,
            base_delay: Duration::ZERO,
            max_delay: Duration::ZERO,
            max_retry_after: Duration::from_secs(1),
        },
        breaker: CircuitBreakerPolicy {
            failure_threshold: 1,
            base_cooldown: Duration::from_secs(15),
            max_cooldown: Duration::from_secs(60),
        },
    };

    let mut cancel = CancelSignal::from_dispatcher(&dispatcher, None);
    let (resp1, _) = send_measured_with_retry(
        &dispatcher,
        IntegrationTarget::Rclone,
        &url,
        policy,
        &mut cancel,
        || dispatcher.lan_client.get(&url),
    )
    .await
    .expect("initial closed call returns 502 after retries");
    assert_eq!(resp1.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(hits.load(Ordering::SeqCst), 3);

    dispatcher
        .circuit_breakers
        .expire_open_for_test(IntegrationTarget::Rclone, &url);
    hits.store(0, Ordering::SeqCst);

    let (resp2, _) = send_measured_with_retry(
        &dispatcher,
        IntegrationTarget::Rclone,
        &url,
        policy,
        &mut cancel,
        || dispatcher.lan_client.get(&url),
    )
    .await
    .expect("half-open probe returns 502");
    assert_eq!(resp2.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "HalfOpen probe must be single-shot and not retry while probe_in_flight is true"
    );
    assert!(
        dispatcher
            .circuit_breakers
            .is_open(IntegrationTarget::Rclone, &url)
            .is_some(),
        "failed HalfOpen probe must immediately re-open circuit"
    );
}

#[tokio::test]
async fn test_rclone_noop_probe_is_single_shot_and_bypasses_open_breaker() {
    let noop_hits = Arc::new(AtomicUsize::new(0));
    let app = Router::new()
        .route(
            "/rc/noop",
            post({
                let hits = Arc::clone(&noop_hits);
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    StatusCode::INTERNAL_SERVER_ERROR
                }
            }),
        )
        .route("/vfs/refresh", post(|| async { StatusCode::BAD_GATEWAY }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let target = RcloneTarget {
        id: "rc-noop".into(),
        name: "RcloneNoop".into(),
        enabled: true,
        host: format!("http://{}", addr),
        endpoint: "/vfs/refresh".into(),
        username: String::new(),
        password: String::new(),
        clear_password: false,
        timeout_seconds: 5,
        wait_sync: true,
        regex_mappings: vec![],
        mappings: vec![],
    };

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let breaker_policy = super::super::http::ResiliencePolicy::rclone_default().breaker;
    let noop_url = format!("http://{}/rc/noop", addr);
    for _ in 0..3 {
        dispatcher
            .circuit_breakers
            .acquire(
                super::super::http::IntegrationTarget::Rclone,
                &noop_url,
                breaker_policy,
            )
            .unwrap()
            .record_failure(None);
    }
    assert!(dispatcher
        .circuit_breakers
        .is_open(super::super::http::IntegrationTarget::Rclone, &noop_url)
        .is_some());

    let err = dispatcher
        .test_or_full_refresh_rclone(&target, false)
        .await
        .expect_err("HTTP 500 on /rc/noop must return error");
    assert!(
        err.to_string().contains("500") && !err.to_string().contains("熔断"),
        "expected HTTP 500 rather than circuit breaker error, got: {}",
        err
    );
    assert_eq!(
        noop_hits.load(Ordering::SeqCst),
        1,
        "POST /api/test/rclone (/rc/noop) must be single-shot with no retries"
    );
}

#[test]
fn test_resolve_retry_delay_respects_max_retry_after_and_fails_fast() {
    use super::super::http::{resolve_retry_delay, RetryPolicy};
    use chrono::{TimeZone, Utc};
    use reqwest::header::{HeaderMap, HeaderValue, RETRY_AFTER};

    let now = Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0).unwrap();
    let policy = RetryPolicy::outbound_default();

    let mut h_secs = HeaderMap::new();
    h_secs.insert(RETRY_AFTER, HeaderValue::from_static("3"));
    assert_eq!(
        resolve_retry_delay(policy, 1, Some(&h_secs), now),
        Some(Duration::from_secs(3))
    );

    let mut h_large = HeaderMap::new();
    h_large.insert(RETRY_AFTER, HeaderValue::from_static("120"));
    assert_eq!(
        resolve_retry_delay(policy, 1, Some(&h_large), now),
        None,
        "Retry-After exceeding max_retry_after must fail fast instead of retrying early"
    );

    let mut h_date_within = HeaderMap::new();
    h_date_within.insert(
        RETRY_AFTER,
        HeaderValue::from_static("Mon, 01 Jun 2026 12:00:04 GMT"),
    );
    assert_eq!(
        resolve_retry_delay(policy, 1, Some(&h_date_within), now),
        Some(Duration::from_secs(4))
    );

    let mut h_date_over = HeaderMap::new();
    h_date_over.insert(
        RETRY_AFTER,
        HeaderValue::from_static("Mon, 01 Jun 2026 12:05:00 GMT"),
    );
    assert_eq!(
        resolve_retry_delay(policy, 1, Some(&h_date_over), now),
        None,
        "HTTP-date Retry-After exceeding max_retry_after must fail fast"
    );

    let mut h_date_past = HeaderMap::new();
    h_date_past.insert(
        RETRY_AFTER,
        HeaderValue::from_static("Mon, 01 Jun 2026 11:59:50 GMT"),
    );
    assert_eq!(
        resolve_retry_delay(policy, 1, Some(&h_date_past), now),
        Some(Duration::ZERO)
    );

    let mut h_invalid = HeaderMap::new();
    h_invalid.insert(RETRY_AFTER, HeaderValue::from_static("not-a-date"));
    let fallback = resolve_retry_delay(policy, 1, Some(&h_invalid), now);
    assert!(
        fallback.is_some_and(|d| d > Duration::ZERO && d <= policy.max_delay),
        "invalid Retry-After should fall back to bounded backoff, got {:?}",
        fallback
    );
}

#[tokio::test]
async fn test_bounded_retry_fails_fast_on_large_retry_after_and_aborts_on_shutdown() {
    use super::super::http::{
        send_measured_bounded_retry, CancelSignal, IntegrationTarget, RetryPolicy, RetrySendError,
    };
    use axum::http::header;

    let large_ra_hits = Arc::new(AtomicUsize::new(0));
    let slow_ra_hits = Arc::new(AtomicUsize::new(0));
    let slow_ra_entered = Arc::new(tokio::sync::Notify::new());
    let app = Router::new()
        .route(
            "/large-ra",
            post({
                let hits = Arc::clone(&large_ra_hits);
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    (
                        StatusCode::TOO_MANY_REQUESTS,
                        [(header::RETRY_AFTER, "120")],
                        "back off 120s",
                    )
                }
            }),
        )
        .route(
            "/slow-ra",
            post({
                let hits = Arc::clone(&slow_ra_hits);
                let entered = Arc::clone(&slow_ra_entered);
                move || {
                    let hits = Arc::clone(&hits);
                    let entered = Arc::clone(&entered);
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        entered.notify_one();
                        (
                            StatusCode::TOO_MANY_REQUESTS,
                            [(header::RETRY_AFTER, "5")],
                            "wait 5s",
                        )
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let mut cancel = CancelSignal::from_dispatcher(&dispatcher, None);
    let large_url = format!("http://{}/large-ra", addr);
    let t0 = Instant::now();
    let (resp, _) = send_measured_bounded_retry(
        IntegrationTarget::Webhook,
        RetryPolicy::outbound_default(),
        &mut cancel,
        || dispatcher.lan_client.post(&large_url),
    )
    .await
    .expect("large Retry-After should return 429 response instead of transport error");
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        large_ra_hits.load(Ordering::SeqCst),
        1,
        "Retry-After: 120 exceeding max_retry_after (5s) must fail fast after 1 attempt"
    );
    assert!(
        t0.elapsed() < Duration::from_secs(2),
        "fail-fast on large Retry-After should not sleep, took {:?}",
        t0.elapsed()
    );

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let shutdown_dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_shutdown_rx(shutdown_rx);
    let mut shutdown_cancel = CancelSignal::from_dispatcher(&shutdown_dispatcher, None);
    let slow_url = format!("http://{}/slow-ra", addr);

    let slow_ra_entered_wait = Arc::clone(&slow_ra_entered);
    let trigger = tokio::spawn(async move {
        slow_ra_entered_wait.notified().await;
        let _ = shutdown_tx.send(true);
    });
    let t_cancel = Instant::now();
    let res = send_measured_bounded_retry(
        IntegrationTarget::Webhook,
        RetryPolicy::outbound_default(),
        &mut shutdown_cancel,
        || shutdown_dispatcher.lan_client.post(&slow_url),
    )
    .await;
    let _ = trigger.await;
    assert!(
        matches!(res, Err(RetrySendError::Cancelled)),
        "expected Cancelled error during Retry-After sleep, got {:?}",
        res
    );
    assert_eq!(slow_ra_hits.load(Ordering::SeqCst), 1);
    assert!(
        t_cancel.elapsed() < Duration::from_secs(3),
        "shutdown signal must abort Retry-After sleep promptly, took {:?}",
        t_cancel.elapsed()
    );
}

#[tokio::test]
async fn test_alist_retries_429_5xx_and_classifies_dispatch_report() {
    use axum::http::header;
    use parking_lot::Mutex;

    let path_hits = Arc::new(Mutex::new(HashMap::<String, usize>::new()));
    let app = Router::new().route(
        "/api/fs/list",
        post({
            let hits = path_hits.clone();
            move |Json(body): Json<serde_json::Value>| async move {
                let path = body["path"].as_str().unwrap_or_default().to_string();
                let n = {
                    let mut map = hits.lock();
                    let entry = map.entry(path.clone()).or_insert(0);
                    *entry += 1;
                    *entry
                };
                match path.as_str() {
                    "/RateLimited" if n == 1 => (
                        StatusCode::TOO_MANY_REQUESTS,
                        [(header::RETRY_AFTER, "0")],
                        Json(json!({ "code": 429, "message": "slow down" })),
                    ),
                    "/Flaky5xx" if n == 1 => (
                        StatusCode::SERVICE_UNAVAILABLE,
                        [(header::RETRY_AFTER, "0")],
                        Json(json!({ "code": 503, "message": "upstream busy" })),
                    ),
                    "/Forbidden403" => (
                        StatusCode::FORBIDDEN,
                        [(header::RETRY_AFTER, "0")],
                        Json(json!({ "code": 403, "message": "forbidden" })),
                    ),
                    "/AppErr401" => (
                        StatusCode::OK,
                        [(header::RETRY_AFTER, "0")],
                        Json(json!({ "code": 401, "message": "bad token ALIST_SECRET_TOK" })),
                    ),
                    _ => (
                        StatusCode::OK,
                        [(header::RETRY_AFTER, "0")],
                        Json(json!({ "code": 200, "message": "success" })),
                    ),
                }
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let target = AlistTarget {
        id: "al-retry".into(),
        name: "AlistRetry".into(),
        enabled: true,
        host: format!("http://{}", addr),
        token: "ALIST_SECRET_TOK".into(),
        timeout_seconds: 10,
        regex_mappings: vec![],
        mappings: vec![],
    };

    let paths = vec![
        ("/RateLimited/a.mkv".into(), false),
        ("/Flaky5xx/b.mkv".into(), false),
        ("/Forbidden403/c.mkv".into(), false),
        ("/AppErr401/d.mkv".into(), false),
    ];

    let report = dispatcher.notify_alist_report(&[target], &paths).await;

    assert_eq!(report.succeeded, 2);
    assert_eq!(report.failed.len(), 2);
    assert!(report.has_failures());

    {
        let hits = path_hits.lock();
        assert_eq!(hits.get("/RateLimited").copied(), Some(2));
        assert_eq!(hits.get("/Flaky5xx").copied(), Some(2));
        assert_eq!(
            hits.get("/Forbidden403").copied(),
            Some(1),
            "HTTP 403 must not be retried"
        );
        assert_eq!(
            hits.get("/AppErr401").copied(),
            Some(1),
            "HTTP 200 application error code 401 must not be retried"
        );
    }

    let classified = report.into_classified_logs();
    assert_eq!(classified.len(), 4);
    for (_, msg) in &classified {
        assert!(!msg.contains("ALIST_SECRET_TOK"));
    }
    assert!(classified
        .iter()
        .any(|(is_fail, m)| !*is_fail && m.contains("/RateLimited")));
    assert!(classified
        .iter()
        .any(|(is_fail, m)| !*is_fail && m.contains("/Flaky5xx")));
    assert!(classified
        .iter()
        .any(|(is_fail, m)| *is_fail && m.contains("/Forbidden403") && m.contains("HTTP 403")));
    assert!(classified
        .iter()
        .any(|(is_fail, m)| *is_fail && m.contains("/AppErr401") && m.contains("code=401")));
}

#[tokio::test]
async fn test_telegram_rich_document_multipart_success_fields() {
    use axum::body::Bytes;
    use axum::http::HeaderMap;
    use parking_lot::Mutex;

    let captured_ctype = Arc::new(Mutex::new(String::new()));
    let captured_body = Arc::new(Mutex::new(Vec::<u8>::new()));

    let app = Router::new().route(
        "/botRICH_MP_TOK/sendRichMessage",
        post({
            let ct = Arc::clone(&captured_ctype);
            let bd = Arc::clone(&captured_body);
            move |headers: HeaderMap, body: Bytes| async move {
                *ct.lock() = headers
                    .get(axum::http::header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_string();
                *bd.lock() = body.to_vec();
                (StatusCode::OK, Json(json!({ "ok": true })))
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_telegram_api_base(format!("http://{}", addr));

    let tg = TelegramChannelConfig {
        enabled: true,
        bot_token: "RICH_MP_TOK".into(),
        chat_id: "-100777".into(),
        message_thread_id: Some(88),
        disable_notification: true,
        protect_content: true,
        ..Default::default()
    };
    let markup = json!({
        "inline_keyboard": [[{"text": "Watch", "url": "https://emby.example.com"}]]
    });
    let png_bytes = [0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

    let msg = send_telegram_rich_document(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "emby_event",
        &TelegramRichDocumentPayload {
            is_markdown: false,
            content: "<p><b>Poster Card</b></p>",
            reply_markup: Some(&markup),
            inline_photo: Some((&png_bytes, "image/png")),
        },
    )
    .await
    .expect("multipart sendRichMessage must succeed");
    assert_eq!(msg, "Telegram Rich 图文推送成功");

    let ctype = captured_ctype.lock().clone();
    assert!(
        ctype.starts_with("multipart/form-data; boundary=----StrmFlowTgRich"),
        "unexpected content-type: {}",
        ctype
    );
    let raw = captured_body.lock().clone();
    let text = String::from_utf8_lossy(&raw);
    assert!(text.contains("name=\"chat_id\"\r\n\r\n-100777\r\n"));
    assert!(text.contains("name=\"message_thread_id\"\r\n\r\n88\r\n"));
    assert!(text.contains("name=\"disable_notification\"\r\n\r\ntrue\r\n"));
    assert!(text.contains("name=\"protect_content\"\r\n\r\ntrue\r\n"));
    assert!(text.contains("name=\"reply_markup\"\r\n\r\n"));
    assert!(text.contains("https://emby.example.com"));
    assert!(text.contains("name=\"rich_message\"\r\n\r\n"));
    assert!(text.contains("<p><b>Poster Card</b></p>"));
    assert!(text.contains("attach://poster"));
    assert!(text.contains("name=\"poster\"; filename=\"poster.png\"\r\n"));
    assert!(text.contains("Content-Type: image/png\r\n\r\n"));
    assert!(raw.windows(png_bytes.len()).any(|w| w == png_bytes));
}

#[tokio::test]
async fn test_telegram_entity_parse_failed_plain_text_fallback() {
    use axum::body::Bytes;
    use parking_lot::Mutex;

    let msg_requests = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
    let photo_requests = Arc::new(Mutex::new(Vec::<String>::new()));

    let app = Router::new()
        .route(
            "/botEPF_TOK/sendMessage",
            post({
                let reqs = Arc::clone(&msg_requests);
                move |Json(body): Json<serde_json::Value>| async move {
                    let has_parse_mode = body.get("parse_mode").is_some();
                    reqs.lock().push(body);
                    if has_parse_mode {
                        (
                            StatusCode::BAD_REQUEST,
                            Json(json!({
                                "ok": false,
                                "description": "Bad Request: can't parse entities: Can't find end of the entity"
                            })),
                        )
                    } else {
                        (StatusCode::OK, Json(json!({ "ok": true })))
                    }
                }
            }),
        )
        .route(
            "/botEPF_TOK/sendPhoto",
            post({
                let reqs = Arc::clone(&photo_requests);
                move |body: Bytes| async move {
                    let body_str = String::from_utf8_lossy(&body).to_string();
                    let has_parse_mode = body_str.contains("name=\"parse_mode\"");
                    reqs.lock().push(body_str);
                    if has_parse_mode {
                        (
                            StatusCode::BAD_REQUEST,
                            Json(json!({
                                "ok": false,
                                "description": "Bad Request: can't parse entities: Unsupported start tag"
                            })),
                        )
                    } else {
                        (StatusCode::OK, Json(json!({ "ok": true })))
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_telegram_api_base(format!("http://{}", addr));

    let tg = TelegramChannelConfig {
        enabled: true,
        bot_token: "EPF_TOK".into(),
        chat_id: "-100888".into(),
        ..Default::default()
    };

    let html_res = send_telegram_rich_message(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "sync_task",
        "<b>Hello</b> <i>World</i>",
        Some("HTML"),
        None,
    )
    .await
    .expect("HTML sendMessage must fall back to plain text on EntityParseFailed");
    assert_eq!(html_res, "Telegram 消息推送成功");

    let md_res = send_telegram_rich_message(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "sync_task",
        "*Bold* \\_Escaped\\_",
        Some("MarkdownV2"),
        None,
    )
    .await
    .expect("MarkdownV2 sendMessage must fall back to plain text on EntityParseFailed");
    assert_eq!(md_res, "Telegram 消息推送成功");

    {
        let reqs = msg_requests.lock();
        assert_eq!(reqs.len(), 4);
        assert_eq!(reqs[0]["parse_mode"], "HTML");
        assert!(reqs[1].get("parse_mode").is_none());
        assert_eq!(reqs[1]["text"], "Hello World");
        assert_eq!(reqs[2]["parse_mode"], "MarkdownV2");
        assert!(reqs[3].get("parse_mode").is_none());
        let plain_md = reqs[3]["text"].as_str().unwrap_or_default();
        assert!(plain_md.contains("Bold"));
        assert!(plain_md.contains("_Escaped_"));
        assert!(!plain_md.contains("\\_"));
    }

    let photo_bytes = [0xFFu8, 0xD8, 0xFF, 0xE0];
    let photo_html_res = send_telegram_rich_photo(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "emby_event",
        &TelegramPhotoPayload {
            caption: "<b>Movie</b> <code>4K</code>",
            parse_mode: Some("HTML"),
            reply_markup: None,
            photo_bytes: &photo_bytes,
            photo_content_type: "image/jpeg",
        },
    )
    .await
    .expect("HTML sendPhoto must fall back to plain text on EntityParseFailed");
    assert_eq!(photo_html_res, "Telegram 图文推送成功");

    let photo_md_res = send_telegram_rich_photo(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "emby_event",
        &TelegramPhotoPayload {
            caption: "*Movie* \\(2024\\)",
            parse_mode: Some("MarkdownV2"),
            reply_markup: None,
            photo_bytes: &photo_bytes,
            photo_content_type: "image/jpeg",
        },
    )
    .await
    .expect("MarkdownV2 sendPhoto must fall back to plain text on EntityParseFailed");
    assert_eq!(photo_md_res, "Telegram 图文推送成功");

    {
        let reqs = photo_requests.lock();
        assert_eq!(reqs.len(), 4);
        assert!(reqs[0].contains("name=\"parse_mode\"\r\n\r\nHTML\r\n"));
        assert!(!reqs[1].contains("name=\"parse_mode\""));
        assert!(reqs[1].contains("name=\"caption\"\r\n\r\nMovie 4K\r\n"));
        assert!(reqs[1].contains("name=\"photo\"; filename=\"poster.jpg\""));

        assert!(reqs[2].contains("name=\"parse_mode\"\r\n\r\nMarkdownV2\r\n"));
        assert!(!reqs[3].contains("name=\"parse_mode\""));
        assert!(reqs[3].contains("Movie (2024)"));
        assert!(!reqs[3].contains("\\(2024\\)"));
    }
}

#[tokio::test]
async fn test_dns_blocked_outbound_error_is_not_retryable() {
    use crate::outbound::{OutboundPolicy, ValidatingDnsResolver};
    use parking_lot::RwLock;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    let policy = Arc::new(RwLock::new(OutboundPolicy::from_options(true, &[])));
    let resolver = ValidatingDnsResolver::with_lookup(policy, |_host| async {
        Ok(vec![SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
            80,
        )])
    });
    let client = reqwest::Client::builder()
        .dns_resolver(Arc::new(resolver))
        .build()
        .expect("build client with validating dns resolver");

    let err = client
        .get("http://blocked-dns.example.test/check")
        .send()
        .await
        .expect_err("DNS-blocked metadata IP must fail");

    assert!(
        err.is_connect(),
        "expected connect error wrapping DNS policy block, got: {err:?}"
    );
    assert!(
        !super::super::http::is_retryable_reqwest_error(&err),
        "DNS-blocked outbound policy error must not be retryable: {err:?}"
    );
    let chain = format!("{:#}", anyhow::Error::from(err));
    assert!(
        chain.contains("出站请求已拦截"),
        "expected localized outbound block error in chain, got: {chain}"
    );
}

#[tokio::test]
async fn test_bounded_retry_never_retries_non_retryable_4xx_statuses() {
    use super::super::http::{
        send_measured_bounded_retry, CancelSignal, IntegrationTarget, RetryPolicy,
    };
    use axum::extract::Path as AxumPath;

    let hits = Arc::new(AtomicUsize::new(0));
    let app = Router::new().route(
        "/status/:code",
        get({
            let hits = Arc::clone(&hits);
            move |AxumPath(code): AxumPath<u16>| {
                let hits = Arc::clone(&hits);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST)
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let mut cancel = CancelSignal::from_dispatcher(&dispatcher, None);
    let policy = RetryPolicy {
        max_attempts: 4,
        base_delay: Duration::ZERO,
        max_delay: Duration::ZERO,
        max_retry_after: Duration::from_secs(1),
    };

    for status in [
        StatusCode::BAD_REQUEST,
        StatusCode::UNAUTHORIZED,
        StatusCode::FORBIDDEN,
        StatusCode::NOT_FOUND,
        StatusCode::METHOD_NOT_ALLOWED,
        StatusCode::UNPROCESSABLE_ENTITY,
    ] {
        hits.store(0, Ordering::SeqCst);
        let url = format!("http://{}/status/{}", addr, status.as_u16());
        let (resp, _) =
            send_measured_bounded_retry(IntegrationTarget::Webhook, policy, &mut cancel, || {
                dispatcher.lan_client.get(&url)
            })
            .await
            .expect("4xx response should be returned without transport error");
        assert_eq!(resp.status(), status);
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "non-retryable HTTP {} must be sent exactly once",
            status.as_u16()
        );
    }
}
