use super::super::http::{
    send_measured, send_measured_deferred, IntegrationOutcome, IntegrationTarget,
};
use super::super::*;
use axum::{http::StatusCode, routing::get, routing::post, Json, Router};
use serde_json::json;
use std::time::Duration;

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
        if labels.is_empty() {
            if head == metric_name {
                return val_str.parse::<f64>().unwrap_or(0.0);
            }
            continue;
        }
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

#[tokio::test]
async fn test_integration_requests_record_outcomes_and_duration_metrics() {
    let handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");

    let slow_release = Arc::new(tokio::sync::Notify::new());
    let app = Router::new()
        .route("/emby/System/Info", get(|| async { Json(json!({ "ServerName": "MockEmby", "Version": "4.8", "OperatingSystem": "Linux" })) }))
        .route("/emby/Library/VirtualFolders", get(|| async { Json(json!([])) }))
        .route("/rc/noop", post(|| async { StatusCode::NOT_FOUND }))
        .route("/api/public/settings", get(|| async { StatusCode::INTERNAL_SERVER_ERROR }))
        .route("/webhook", post(|| async { StatusCode::OK }))
        .route("/botTOK/sendMessage", post(|| async { Json(json!({ "ok": true })) }))
        .route("/custom", post(|| async { StatusCode::OK }))
        .route(
            "/slow",
            get({
                let release = Arc::clone(&slow_release);
                move || async move {
                    release.notified().await;
                    StatusCode::OK
                }
            }),
        )
        .route(
            "/cgi-bin/webhook/send",
            post(|| async { Json(json!({ "errcode": 93000, "errmsg": "invalid webhook" })) }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    let base_url = format!("http://{}", addr);

    let snap_before = handle.render();
    let req_before = |target: &str, outcome: &str| {
        parse_metric_value(
            &snap_before,
            "strmflow_integration_requests_total",
            &[("target", target), ("outcome", outcome)],
        )
    };
    let hist_before = |target: &str, outcome: &str| {
        parse_metric_value(
            &snap_before,
            "strmflow_integration_request_duration_seconds_count",
            &[("target", target), ("outcome", outcome)],
        )
    };

    let emby_ok_before = req_before("emby", "success");
    let emby_ok_hist_before = hist_before("emby", "success");
    let rclone_4xx_before = req_before("rclone", "http_4xx");
    let rclone_4xx_hist_before = hist_before("rclone", "http_4xx");
    let alist_5xx_before = req_before("alist", "http_5xx");
    let alist_5xx_hist_before = hist_before("alist", "http_5xx");
    let webhook_ok_before = req_before("webhook", "success");
    let webhook_blocked_before = req_before("webhook", "policy_blocked");
    let tg_ok_before = req_before("telegram", "success");
    let custom_ok_before = req_before("custom_notify", "success");
    let custom_timeout_before = req_before("custom_notify", "timeout");
    let custom_timeout_hist_before = hist_before("custom_notify", "timeout");
    let wechat_app_err_before = req_before("wechat", "app_error");
    let wechat_app_err_hist_before = hist_before("wechat", "app_error");

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_telegram_api_base(base_url.clone());

    // Emby success (2 GET calls: System/Info + Library/VirtualFolders)
    let emby_srv: EmbyServerConfig = serde_json::from_value(json!({
        "id": "e1",
        "name": "MockEmby",
        "enabled": true,
        "host": base_url,
        "api_key": "secret"
    }))
    .unwrap();
    dispatcher.test_emby_server(&emby_srv).await.unwrap();

    // Rclone 4xx
    let rc_target: RcloneTarget = serde_json::from_value(json!({
        "id": "r1",
        "name": "MockRclone",
        "enabled": true,
        "host": base_url
    }))
    .unwrap();
    assert!(dispatcher
        .test_or_full_refresh_rclone(&rc_target, false)
        .await
        .is_err());

    // Alist 5xx
    let alist_target: AlistTarget = serde_json::from_value(json!({
        "id": "a1",
        "name": "MockAlist",
        "enabled": true,
        "host": base_url
    }))
    .unwrap();
    assert!(dispatcher.test_alist(&alist_target).await.is_err());

    // Webhook success
    let hook: OutboundWebhookConfig = serde_json::from_value(json!({
        "id": "w1",
        "name": "MockHook",
        "enabled": true,
        "url": format!("{}/webhook", base_url),
        "format": "native_json"
    }))
    .unwrap();
    let evs = vec![DownstreamChangeEvent {
        action: "create".into(),
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: "/Movies/A.mkv".into(),
        local_path: "/strm/Movies/A.strm".into(),
        file_size: 100,
    }];
    let wh_logs = dispatcher
        .notify_outbound_webhooks(std::slice::from_ref(&hook), "t1", "d1", &evs, &[])
        .await;
    assert_eq!(wh_logs.len(), 1);

    // Policy blocked (private outbound blocked)
    let strict_dispatcher = IntegrationDispatcher::new_with_policy(true, &[]).unwrap();
    let blocked_logs = strict_dispatcher
        .notify_outbound_webhooks(&[hook], "t1", "d1", &evs, &[])
        .await;
    assert!(blocked_logs[0].contains("URL 校验失败"));

    // Telegram success
    let tg = TelegramChannelConfig {
        enabled: true,
        bot_token: "TOK".into(),
        chat_id: "123".into(),
        ..Default::default()
    };
    dispatcher
        .send_telegram(&dispatcher.lan_client, &tg, "hello")
        .await
        .unwrap();

    // Custom notify success
    let cm = CustomMessageNotifyConfig {
        enabled: true,
        name: "Custom".into(),
        url: format!("{}/custom", base_url),
        method: "POST".into(),
        body_template: r#"{"title":"{{title}}","content":"{{content}}"}"#.into(),
        ..Default::default()
    };
    dispatcher.send_custom_notify(&cm, "t", "c").await.unwrap();

    // Timeout via send_measured
    let timeout_req = dispatcher
        .lan_client
        .get(format!("{}/slow", base_url))
        .timeout(Duration::from_millis(250));
    let timeout_err = send_measured(IntegrationTarget::CustomNotify, timeout_req)
        .await
        .unwrap_err();
    assert!(timeout_err.is_timeout());
    slow_release.notify_waiters();

    // WeChat HTTP 200 with errcode != 0 -> app_error (exact non-increment of success is verified in tests/metrics_boundaries.rs)
    let wc = WeChatChannelConfig {
        enabled: true,
        mode: "webhook_bot".into(),
        bot_webhook_key: "bot-key".into(),
        proxy_url: base_url.clone(),
        ..Default::default()
    };
    assert!(dispatcher.send_wechat(&wc, "hello").await.is_err());

    let snap_after = handle.render();
    assert!(snap_after.contains("# TYPE strmflow_integration_requests_total counter"));
    assert!(snap_after.contains("# TYPE strmflow_integration_request_duration_seconds histogram"));

    let req_after = |target: &str, outcome: &str| {
        parse_metric_value(
            &snap_after,
            "strmflow_integration_requests_total",
            &[("target", target), ("outcome", outcome)],
        )
    };
    let hist_after = |target: &str, outcome: &str| {
        parse_metric_value(
            &snap_after,
            "strmflow_integration_request_duration_seconds_count",
            &[("target", target), ("outcome", outcome)],
        )
    };

    assert!(req_after("emby", "success") - emby_ok_before >= 2.0);
    assert!(hist_after("emby", "success") - emby_ok_hist_before >= 2.0);

    assert!(req_after("rclone", "http_4xx") - rclone_4xx_before >= 1.0);
    assert!(hist_after("rclone", "http_4xx") - rclone_4xx_hist_before >= 1.0);

    assert!(req_after("alist", "http_5xx") - alist_5xx_before >= 1.0);
    assert!(hist_after("alist", "http_5xx") - alist_5xx_hist_before >= 1.0);

    assert!(req_after("webhook", "success") - webhook_ok_before >= 1.0);
    assert!(req_after("webhook", "policy_blocked") - webhook_blocked_before >= 1.0);

    assert!(req_after("telegram", "success") - tg_ok_before >= 1.0);
    assert!(req_after("custom_notify", "success") - custom_ok_before >= 1.0);

    assert!(req_after("custom_notify", "timeout") - custom_timeout_before >= 1.0);
    assert!(hist_after("custom_notify", "timeout") - custom_timeout_hist_before >= 1.0);

    assert!(req_after("wechat", "app_error") - wechat_app_err_before >= 1.0);
    assert!(hist_after("wechat", "app_error") - wechat_app_err_hist_before >= 1.0);
}

#[tokio::test]
async fn test_tmdb_cover_and_cached_image_record_tmdb_metrics() {
    use axum::http::header;

    let handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");

    let app = Router::new()
        .route(
            "/3/movie/42",
            get(|| async { Json(json!({ "backdrop_path": "/demo.jpg" })) }),
        )
        .route(
            "/3/movie/500",
            get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
        )
        .route(
            "/t/p/w1280/demo.jpg",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "image/jpeg")],
                    vec![0xFFu8, 0xD8, 0xFF],
                )
            }),
        )
        .route(
            "/direct.png",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "image/png")],
                    vec![0x89u8, 0x50, 0x4E, 0x47],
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
    let tmdb_ok_before = parse_metric_value(
        &snap_before,
        "strmflow_integration_requests_total",
        &[("target", "tmdb"), ("outcome", "success")],
    );
    let tmdb_ok_hist_before = parse_metric_value(
        &snap_before,
        "strmflow_integration_request_duration_seconds_count",
        &[("target", "tmdb"), ("outcome", "success")],
    );
    let tmdb_5xx_before = parse_metric_value(
        &snap_before,
        "strmflow_integration_requests_total",
        &[("target", "tmdb"), ("outcome", "http_5xx")],
    );

    let emby_ok_before = parse_metric_value(
        &snap_before,
        "strmflow_integration_requests_total",
        &[("target", "emby"), ("outcome", "success")],
    );

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_tmdb_bases(base_url.clone(), base_url.clone());

    let cover = emby::fetch_tmdb_cover_bytes(
        &dispatcher,
        &dispatcher.lan_client,
        "test-api-key",
        "movie",
        "42",
        true,
    )
    .await;
    assert!(cover.is_some());

    let direct = emby_dashboard::fetch_cached_image_url(
        &dispatcher,
        &dispatcher.lan_client,
        IntegrationTarget::Tmdb,
        "tmdb_direct_test",
        &format!("{}/direct.png", base_url),
    )
    .await;
    assert!(direct.is_ok());

    let emby_direct = emby_dashboard::fetch_cached_image_url(
        &dispatcher,
        &dispatcher.lan_client,
        IntegrationTarget::Emby,
        "emby_direct_test",
        &format!("{}/direct.png", base_url),
    )
    .await;
    assert!(emby_direct.is_ok());

    let failed = emby::fetch_tmdb_cover_bytes(
        &dispatcher,
        &dispatcher.lan_client,
        "test-api-key",
        "movie",
        "500",
        true,
    )
    .await;
    assert!(failed.is_none());

    let snap_after = handle.render();
    let tmdb_ok_after = parse_metric_value(
        &snap_after,
        "strmflow_integration_requests_total",
        &[("target", "tmdb"), ("outcome", "success")],
    );
    let tmdb_ok_hist_after = parse_metric_value(
        &snap_after,
        "strmflow_integration_request_duration_seconds_count",
        &[("target", "tmdb"), ("outcome", "success")],
    );
    let tmdb_5xx_after = parse_metric_value(
        &snap_after,
        "strmflow_integration_requests_total",
        &[("target", "tmdb"), ("outcome", "http_5xx")],
    );
    let emby_ok_after = parse_metric_value(
        &snap_after,
        "strmflow_integration_requests_total",
        &[("target", "emby"), ("outcome", "success")],
    );

    assert!(
        tmdb_ok_after - tmdb_ok_before >= 3.0,
        "expected >= 3 successful tmdb integration requests (metadata + cover + direct image)"
    );
    assert!(tmdb_ok_hist_after - tmdb_ok_hist_before >= 3.0);
    assert!(tmdb_5xx_after - tmdb_5xx_before >= 1.0);
    assert!(
        emby_ok_after - emby_ok_before >= 1.0,
        "expected >= 1 successful emby integration request when target is Emby"
    );
}

#[tokio::test]
async fn test_deferred_subtitle_recheck_exits_immediately_on_shutdown() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let requests = Arc::new(AtomicUsize::new(0));
    let requests_srv = Arc::clone(&requests);
    let app = Router::new().route(
        "/emby/Items",
        get(move || {
            let count = Arc::clone(&requests_srv);
            async move {
                count.fetch_add(1, Ordering::SeqCst);
                Json(json!({ "Items": [] }))
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_shutdown_rx(shutdown_rx);

    let srv: EmbyServerConfig = serde_json::from_value(json!({
        "id": "e-sub",
        "name": "MockEmby",
        "enabled": true,
        "host": format!("http://{}", addr),
        "api_key": "secret"
    }))
    .unwrap();

    let spawned = emby::spawn_deferred_subtitle_recheck(
        &dispatcher,
        srv,
        vec![(
            "/media/Show/S01E01.strm".to_string(),
            vec![("/media/Show/S01E01.zh.ass".to_string(), false)],
        )],
        Duration::from_secs(30),
    );
    assert!(spawned);

    let started = std::time::Instant::now();
    shutdown_tx.send(true).unwrap();
    let drained = dispatcher.shutdown_drain(Duration::from_secs(2)).await;
    let elapsed = started.elapsed();

    assert!(drained);
    assert!(
        elapsed < Duration::from_secs(2),
        "deferred subtitle recheck should cancel 30s sleep immediately on shutdown, took {:?}",
        elapsed
    );
    assert_eq!(
        requests.load(Ordering::SeqCst),
        0,
        "cancelled deferred subtitle recheck must not query Emby after shutdown"
    );
}

#[test]
fn test_integration_target_as_str_includes_new_variants() {
    assert_eq!(IntegrationTarget::MoviePilot.as_str(), "moviepilot");
    assert_eq!(IntegrationTarget::WorkflowHttp.as_str(), "workflow_http");
    assert_eq!(IntegrationTarget::MountProbe.as_str(), "mount_probe");
}

#[tokio::test]
async fn test_moviepilot_rename_recognize_and_cover_metrics() {
    use axum::http::header;

    let handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");

    let app = Router::new()
        .route(
            "/ok/api/v1/system/env",
            get(|| async {
                Json(json!({
                    "success": true,
                    "data": { "MOVIE_RENAME_FORMAT": "{{title}}{{fileExt}}" }
                }))
            }),
        )
        .route(
            "/auth/api/v1/system/env",
            get(|| async { StatusCode::UNAUTHORIZED }),
        )
        .route(
            "/err/api/v1/system/env",
            get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
        )
        .route(
            "/false/api/v1/system/env",
            get(|| async { Json(json!({ "success": false, "message": "rejected" })) }),
        )
        .route(
            "/badjson/api/v1/system/env",
            get(|| async { (StatusCode::OK, "not-json") }),
        )
        .route(
            "/ok/api/v1/media/recognize",
            get(|| async {
                Json(json!({
                    "meta_info": { "resource_pix": "1080p" },
                    "media_info": { "tmdb_id": 12345 }
                }))
            }),
        )
        .route(
            "/err/api/v1/media/recognize",
            get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
        )
        .route(
            "/badjson/api/v1/media/recognize",
            get(|| async { (StatusCode::OK, "not-json") }),
        )
        .route(
            "/cover-ok.jpg",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "image/jpeg")],
                    vec![0xFFu8, 0xD8, 0xFF],
                )
            }),
        )
        .route(
            "/cover-bad-type",
            get(|| async { ([(header::CONTENT_TYPE, "text/html")], "<html>nope</html>") }),
        )
        .route(
            "/cover-empty.jpg",
            get(|| async { ([(header::CONTENT_TYPE, "image/jpeg")], Vec::<u8>::new()) }),
        )
        .route(
            "/slow",
            get(|| async {
                tokio::time::sleep(Duration::from_secs(5)).await;
                StatusCode::OK
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    let base_url = format!("http://{}", addr);

    let snap_before = handle.render();
    let req_before = |outcome: &str| {
        parse_metric_value(
            &snap_before,
            "strmflow_integration_requests_total",
            &[("target", "moviepilot"), ("outcome", outcome)],
        )
    };
    let hist_before = |outcome: &str| {
        parse_metric_value(
            &snap_before,
            "strmflow_integration_request_duration_seconds_count",
            &[("target", "moviepilot"), ("outcome", outcome)],
        )
    };

    let ok_before = req_before("success");
    let ok_hist_before = hist_before("success");
    let c4xx_before = req_before("http_4xx");
    let c5xx_before = req_before("http_5xx");
    let app_err_before = req_before("app_error");
    let blocked_before = req_before("policy_blocked");
    let timeout_before = req_before("timeout");

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let strict_dispatcher = IntegrationDispatcher::new_with_policy(true, &[]).unwrap();

    let mp_cfg = |prefix: &str| MoviePilotConfig {
        enabled: true,
        host: format!("{}{}", base_url, prefix),
        api_key: "secret-mp-key".into(),
        enable_recognize_fallback: true,
        timeout_seconds: 5,
        ..Default::default()
    };

    dispatcher
        .test_moviepilot_connection(&mp_cfg("/ok"))
        .await
        .unwrap();
    assert!(dispatcher
        .test_moviepilot_connection(&mp_cfg("/auth"))
        .await
        .is_err());
    assert!(dispatcher
        .test_moviepilot_connection(&mp_cfg("/err"))
        .await
        .is_err());
    assert!(dispatcher
        .test_moviepilot_connection(&mp_cfg("/false"))
        .await
        .is_err());
    assert!(dispatcher
        .test_moviepilot_connection(&mp_cfg("/badjson"))
        .await
        .is_err());
    assert!(strict_dispatcher
        .test_moviepilot_connection(&mp_cfg("/ok"))
        .await
        .is_err());

    assert!(
        moviepilot::recognize_media_fallback(&dispatcher, &mp_cfg("/ok"), "Movie.2025.mkv")
            .await
            .is_some()
    );
    assert!(
        moviepilot::recognize_media_fallback(&dispatcher, &mp_cfg("/err"), "Movie.Err.mkv")
            .await
            .is_none()
    );
    assert!(moviepilot::recognize_media_fallback(
        &dispatcher,
        &mp_cfg("/badjson"),
        "Movie.Bad.mkv"
    )
    .await
    .is_none());
    assert!(moviepilot::recognize_media_fallback(
        &strict_dispatcher,
        &mp_cfg("/ok"),
        "Movie.Blocked.mkv"
    )
    .await
    .is_none());

    assert!(emby_dashboard::fetch_cached_image_url(
        &dispatcher,
        &dispatcher.lan_client,
        IntegrationTarget::MoviePilot,
        "mp_cover_ok_test",
        &format!("{}/cover-ok.jpg", base_url),
    )
    .await
    .is_ok());
    assert!(emby_dashboard::fetch_cached_image_url(
        &dispatcher,
        &dispatcher.lan_client,
        IntegrationTarget::MoviePilot,
        "mp_cover_bad_type_test",
        &format!("{}/cover-bad-type", base_url),
    )
    .await
    .is_err());
    assert!(emby_dashboard::fetch_cached_image_url(
        &dispatcher,
        &dispatcher.lan_client,
        IntegrationTarget::MoviePilot,
        "mp_cover_empty_test",
        &format!("{}/cover-empty.jpg", base_url),
    )
    .await
    .is_err());

    let timeout_req = dispatcher
        .lan_client
        .get(format!("{}/slow", base_url))
        .timeout(Duration::from_millis(250));
    assert!(
        send_measured_deferred(IntegrationTarget::MoviePilot, timeout_req)
            .await
            .unwrap_err()
            .is_timeout()
    );

    let snap_after = handle.render();
    let req_after = |outcome: &str| {
        parse_metric_value(
            &snap_after,
            "strmflow_integration_requests_total",
            &[("target", "moviepilot"), ("outcome", outcome)],
        )
    };
    let hist_after = |outcome: &str| {
        parse_metric_value(
            &snap_after,
            "strmflow_integration_request_duration_seconds_count",
            &[("target", "moviepilot"), ("outcome", outcome)],
        )
    };

    assert!(req_after("success") - ok_before >= 3.0);
    assert!(hist_after("success") - ok_hist_before >= 3.0);
    assert!(req_after("http_4xx") - c4xx_before >= 1.0);
    assert!(req_after("http_5xx") - c5xx_before >= 2.0);
    assert!(req_after("app_error") - app_err_before >= 5.0);
    assert!(req_after("policy_blocked") - blocked_before >= 2.0);
    assert!(req_after("timeout") - timeout_before >= 1.0);
}

#[tokio::test]
async fn test_workflow_http_and_mount_probe_metrics() {
    let handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");

    let slow_release = Arc::new(tokio::sync::Notify::new());
    let app = Router::new()
        .route("/ok", get(|| async { StatusCode::OK }))
        .route("/redirect", get(|| async { StatusCode::FOUND }))
        .route("/not-found", get(|| async { StatusCode::NOT_FOUND }))
        .route(
            "/server-error",
            get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
        )
        .route(
            "/slow",
            get({
                let release = Arc::clone(&slow_release);
                move || async move {
                    release.notified().await;
                    StatusCode::OK
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    let base_url = format!("http://{}", addr);

    let snap_before = handle.render();
    let req_before = |target: &str, outcome: &str| {
        parse_metric_value(
            &snap_before,
            "strmflow_integration_requests_total",
            &[("target", target), ("outcome", outcome)],
        )
    };
    let hist_before = |target: &str, outcome: &str| {
        parse_metric_value(
            &snap_before,
            "strmflow_integration_request_duration_seconds_count",
            &[("target", target), ("outcome", outcome)],
        )
    };

    let wf_ok_before = req_before("workflow_http", "success");
    let wf_ok_hist_before = hist_before("workflow_http", "success");
    let wf_4xx_before = req_before("workflow_http", "http_4xx");
    let wf_5xx_before = req_before("workflow_http", "http_5xx");
    let wf_timeout_before = req_before("workflow_http", "timeout");
    let wf_blocked_before = req_before("workflow_http", "policy_blocked");

    let mp_ok_before = req_before("mount_probe", "success");
    let mp_ok_hist_before = hist_before("mount_probe", "success");
    let mp_4xx_before = req_before("mount_probe", "http_4xx");
    let mp_5xx_before = req_before("mount_probe", "http_5xx");
    let mp_timeout_before = req_before("mount_probe", "timeout");
    let mp_blocked_before = req_before("mount_probe", "policy_blocked");

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let strict_dispatcher = IntegrationDispatcher::new_with_policy(true, &[]).unwrap();

    assert_eq!(
        dispatcher
            .send_workflow_http_request("GET", &format!("{}/ok", base_url), &[], None)
            .await
            .unwrap()
            .0,
        StatusCode::OK
    );
    assert_eq!(
        dispatcher
            .send_workflow_http_request("GET", &format!("{}/not-found", base_url), &[], None)
            .await
            .unwrap()
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        dispatcher
            .send_workflow_http_request("GET", &format!("{}/server-error", base_url), &[], None)
            .await
            .unwrap()
            .0,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert!(strict_dispatcher
        .send_workflow_http_request("GET", &format!("{}/ok", base_url), &[], None)
        .await
        .is_err());
    let wf_timeout_req = dispatcher
        .lan_client
        .get(format!("{}/slow", base_url))
        .timeout(Duration::from_millis(250));
    assert!(
        send_measured(IntegrationTarget::WorkflowHttp, wf_timeout_req)
            .await
            .unwrap_err()
            .is_timeout()
    );

    let make_rule = |path: &str| CloudStatusRule {
        id: format!("r-{}", path),
        name: format!("Rule-{}", path),
        enabled: true,
        sign_file: String::new(),
        sign_file_url: format!("{}{}", base_url, path),
    };
    dispatcher
        .check_mount_rule(&make_rule("/ok"))
        .await
        .unwrap();
    dispatcher
        .check_mount_rule(&make_rule("/redirect"))
        .await
        .unwrap();
    assert!(dispatcher
        .check_mount_rule(&make_rule("/not-found"))
        .await
        .is_err());
    assert!(dispatcher
        .check_mount_rule(&make_rule("/server-error"))
        .await
        .is_err());
    assert!(strict_dispatcher
        .check_mount_rule(&make_rule("/ok"))
        .await
        .is_err());
    let probe_timeout_req = dispatcher
        .lan_client
        .get(format!("{}/slow", base_url))
        .timeout(Duration::from_millis(250));
    assert!(
        send_measured_deferred(IntegrationTarget::MountProbe, probe_timeout_req)
            .await
            .unwrap_err()
            .is_timeout()
    );
    slow_release.notify_waiters();

    let snap_after = handle.render();
    let req_after = |target: &str, outcome: &str| {
        parse_metric_value(
            &snap_after,
            "strmflow_integration_requests_total",
            &[("target", target), ("outcome", outcome)],
        )
    };
    let hist_after = |target: &str, outcome: &str| {
        parse_metric_value(
            &snap_after,
            "strmflow_integration_request_duration_seconds_count",
            &[("target", target), ("outcome", outcome)],
        )
    };

    assert!(req_after("workflow_http", "success") - wf_ok_before >= 1.0);
    assert!(hist_after("workflow_http", "success") - wf_ok_hist_before >= 1.0);
    assert!(req_after("workflow_http", "http_4xx") - wf_4xx_before >= 1.0);
    assert!(req_after("workflow_http", "http_5xx") - wf_5xx_before >= 1.0);
    assert!(req_after("workflow_http", "timeout") - wf_timeout_before >= 1.0);
    assert!(req_after("workflow_http", "policy_blocked") - wf_blocked_before >= 1.0);

    assert!(req_after("mount_probe", "success") - mp_ok_before >= 2.0);
    assert!(hist_after("mount_probe", "success") - mp_ok_hist_before >= 2.0);
    assert!(req_after("mount_probe", "http_4xx") - mp_4xx_before >= 1.0);
    assert!(req_after("mount_probe", "http_5xx") - mp_5xx_before >= 1.0);
    assert!(req_after("mount_probe", "timeout") - mp_timeout_before >= 1.0);
    assert!(req_after("mount_probe", "policy_blocked") - mp_blocked_before >= 1.0);
}

#[tokio::test]
async fn test_pending_measurement_drop_guard_records_aborted_without_double_counting() {
    assert_eq!(IntegrationOutcome::Aborted.as_str(), "aborted");

    let handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");

    let app = Router::new().route("/ok", get(|| async { StatusCode::OK }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    let base_url = format!("http://{}", addr);

    let snap_before = handle.render();
    let req_before = |target: &str, outcome: &str| {
        parse_metric_value(
            &snap_before,
            "strmflow_integration_requests_total",
            &[("target", target), ("outcome", outcome)],
        )
    };
    let hist_before = |target: &str, outcome: &str| {
        parse_metric_value(
            &snap_before,
            "strmflow_integration_request_duration_seconds_count",
            &[("target", target), ("outcome", outcome)],
        )
    };

    let tmdb_aborted_before = req_before("tmdb", "aborted");
    let tmdb_aborted_hist_before = hist_before("tmdb", "aborted");
    let probe_aborted_before = req_before("mount_probe", "aborted");
    let probe_ok_before = req_before("mount_probe", "success");

    let dispatcher = IntegrationDispatcher::new().unwrap();

    let (_resp_aborted, pending_aborted) = send_measured_deferred(
        IntegrationTarget::Tmdb,
        dispatcher.lan_client.get(format!("{}/ok", base_url)),
    )
    .await
    .unwrap();
    assert!(pending_aborted.is_some());
    drop(pending_aborted);

    let (_resp_ok, pending_ok) = send_measured_deferred(
        IntegrationTarget::MountProbe,
        dispatcher.lan_client.get(format!("{}/ok", base_url)),
    )
    .await
    .unwrap();
    pending_ok
        .expect("2xx response must return a pending measurement")
        .record(IntegrationOutcome::Success);

    let snap_after = handle.render();
    let req_after = |target: &str, outcome: &str| {
        parse_metric_value(
            &snap_after,
            "strmflow_integration_requests_total",
            &[("target", target), ("outcome", outcome)],
        )
    };
    let hist_after = |target: &str, outcome: &str| {
        parse_metric_value(
            &snap_after,
            "strmflow_integration_request_duration_seconds_count",
            &[("target", target), ("outcome", outcome)],
        )
    };

    assert!(req_after("tmdb", "aborted") - tmdb_aborted_before >= 1.0);
    assert!(hist_after("tmdb", "aborted") - tmdb_aborted_hist_before >= 1.0);
    assert_eq!(
        req_after("mount_probe", "aborted"),
        probe_aborted_before,
        "explicitly recorded PendingMeasurement must not emit aborted on drop"
    );
    assert!(req_after("mount_probe", "success") - probe_ok_before >= 1.0);
}

#[tokio::test]
async fn test_emby_and_tmdb_post_2xx_body_failures_record_app_error() {
    use axum::http::header;

    let handle =
        crate::metrics::install_prometheus_recorder().expect("install prometheus recorder");

    let app = Router::new()
        .route(
            "/bad-json/emby/System/Info",
            get(|| async { (StatusCode::OK, "not-valid-json") }),
        )
        .route(
            "/bad-img/emby/Items/1/Images/Primary",
            get(|| async { ([(header::CONTENT_TYPE, "text/html")], "<html>nope</html>") }),
        )
        .route(
            "/empty-img/emby/Items/2/Images/Backdrop/0",
            get(|| async { ([(header::CONTENT_TYPE, "image/jpeg")], Vec::<u8>::new()) }),
        )
        .route(
            "/3/movie/999",
            get(|| async { (StatusCode::OK, "{broken-json") }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = AbortOnDrop(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }));
    let base_url = format!("http://{}", addr);

    let snap_before = handle.render();
    let req_before = |target: &str, outcome: &str| {
        parse_metric_value(
            &snap_before,
            "strmflow_integration_requests_total",
            &[("target", target), ("outcome", outcome)],
        )
    };
    let hist_before = |target: &str, outcome: &str| {
        parse_metric_value(
            &snap_before,
            "strmflow_integration_request_duration_seconds_count",
            &[("target", target), ("outcome", outcome)],
        )
    };

    let emby_app_err_before = req_before("emby", "app_error");
    let emby_app_err_hist_before = hist_before("emby", "app_error");
    let tmdb_app_err_before = req_before("tmdb", "app_error");
    let tmdb_app_err_hist_before = hist_before("tmdb", "app_error");

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_tmdb_bases(base_url.clone(), base_url.clone());

    let make_srv = |id: &str, prefix: &str| -> EmbyServerConfig {
        serde_json::from_value(json!({
            "id": id,
            "name": id,
            "enabled": true,
            "host": format!("{}{}", base_url, prefix),
            "api_key": "secret"
        }))
        .unwrap()
    };

    assert!(dispatcher
        .test_emby_server(&make_srv("e-bad-json", "/bad-json"))
        .await
        .is_err());
    assert!(dispatcher
        .proxy_emby_poster(&make_srv("e-bad-img", "/bad-img"), "1")
        .await
        .is_err());
    assert!(emby_dashboard::proxy_emby_image_variant(
        &dispatcher,
        &make_srv("e-empty-img", "/empty-img"),
        "2",
        "Backdrop/0",
        340,
        85,
    )
    .await
    .is_err());
    assert!(emby::fetch_tmdb_cover_bytes(
        &dispatcher,
        &dispatcher.lan_client,
        "test-api-key",
        "movie",
        "999",
        true,
    )
    .await
    .is_none());

    let snap_after = handle.render();
    let req_after = |target: &str, outcome: &str| {
        parse_metric_value(
            &snap_after,
            "strmflow_integration_requests_total",
            &[("target", target), ("outcome", outcome)],
        )
    };
    let hist_after = |target: &str, outcome: &str| {
        parse_metric_value(
            &snap_after,
            "strmflow_integration_request_duration_seconds_count",
            &[("target", target), ("outcome", outcome)],
        )
    };

    assert!(req_after("emby", "app_error") - emby_app_err_before >= 3.0);
    assert!(hist_after("emby", "app_error") - emby_app_err_hist_before >= 3.0);
    assert!(req_after("tmdb", "app_error") - tmdb_app_err_before >= 1.0);
    assert!(hist_after("tmdb", "app_error") - tmdb_app_err_hist_before >= 1.0);
}
