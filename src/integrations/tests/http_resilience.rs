use super::super::http::{
    drain_and_discard, read_bounded_json, read_bounded_text, MAX_JSON_RESPONSE_BYTES,
};
use super::super::telegram_client::{
    send_telegram_rich_document, send_telegram_rich_photo, TelegramPhotoPayload,
    TelegramRichDocumentPayload,
};
use super::super::*;
use axum::{http::StatusCode, routing::get, routing::post, Json, Router};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn parse_metric_value(snapshot: &str, metric_name: &str, labels: &[(&str, &str)]) -> f64 {
    for line in snapshot.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let Some((head, val_str)) = line.rsplit_once(' ') else {
            continue;
        };
        let Some(rest) = head.strip_prefix(metric_name) else {
            continue;
        };
        if !rest.starts_with('{') || !rest.ends_with('}') {
            continue;
        }
        let inner = &rest[1..rest.len() - 1];
        if labels
            .iter()
            .all(|(k, v)| inner.contains(&format!(r#"{}="{}""#, k, v)))
        {
            return val_str.parse::<f64>().unwrap_or(0.0);
        }
    }
    0.0
}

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
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
    }));

    let snap_before = handle.render();
    let timeout_before = integration_req_count(&snap_before, "workflow_http", "timeout");

    let dispatcher = IntegrationDispatcher::new()
        .expect("build dispatcher")
        .with_workflow_http_timeout(Duration::from_millis(150));
    let started = Instant::now();
    let err = dispatcher
        .send_workflow_http_request("GET", &format!("http://{}/stall", addr), &[], None)
        .await
        .unwrap_err();
    let elapsed = started.elapsed();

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
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(450)).await;
                    Json(json!({ "ok": true }))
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
        .read_timeout(Duration::from_millis(120))
        .build()
        .unwrap();
    cfg.telegram.bot_token = "TOKTO".into();
    cfg.telegram.parse_mode = "html".into();
    cfg.telegram.use_google_proxy = true;

    let res_timeout = dispatcher
        .broadcast_emby_media_notification(&cfg, &short_client, &card)
        .await;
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
