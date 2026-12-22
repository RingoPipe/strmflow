use super::super::*;
use super::*;
use crate::api::config::redact_config;
use crate::api::test_support::*;
use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use parking_lot::Mutex;
use serde_json::json;
use std::sync::Arc;

#[tokio::test]
async fn test_moviepilot_routes_enforce_auth_and_hydrate_api_key() {
    use axum::body::to_bytes;
    use axum::extract::Request as AxumRequest;
    use tower::ServiceExt;

    let captured_keys: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let cap_clone = Arc::clone(&captured_keys);
    let mock_app = axum::Router::new().route(
        "/api/v1/system/env",
        axum::routing::get(move |req: AxumRequest| {
            let cap = Arc::clone(&cap_clone);
            async move {
                let key = req
                    .headers()
                    .get("x-api-key")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                cap.lock().push(key);
                Json(json!({
                    "success": true,
                    "data": {
                        "MOVIE_RENAME_FORMAT": "{{title}} ({{year}})/{{title}} {{videoFormat}}{{fileExt}}",
                        "TV_RENAME_FORMAT": "{{title}}/Season {{season}}/{{title}} {{season_episode}}{{fileExt}}"
                    }
                }))
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mock_origin = format!("http://{}", addr);
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, mock_app).await;
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = true;
    let api_token = cfg.auth.api_token.clone();
    cfg.server.outbound_allowlist = vec!["127.0.0.1".to_string()];
    cfg.moviepilot.enabled = true;
    cfg.moviepilot.host = mock_origin.clone();
    cfg.moviepilot.api_key = "STORED_MOVIEPILOT_KEY".into();
    cfg.moviepilot.timeout_seconds = 5;

    let state = build_test_api_state(tmp.path(), &cfg);
    let app = build_router(state);

    let send_post = |uri: &str, token: Option<&str>, payload: serde_json::Value| {
        let app = app.clone();
        let uri = uri.to_string();
        let token = token.map(str::to_string);
        async move {
            let mut builder = Request::builder()
                .method("POST")
                .uri(&uri)
                .header(header::CONTENT_TYPE, "application/json");
            if let Some(tok) = token {
                builder = builder.header(header::AUTHORIZATION, format!("Bearer {}", tok));
            }
            let req = builder
                .body(Body::from(serde_json::to_vec(&payload).unwrap()))
                .unwrap();
            let resp = app.oneshot(req).await.unwrap();
            let status = resp.status();
            let bytes = to_bytes(resp.into_body(), 64 * 1024).await.unwrap();
            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or(json!({}));
            (status, body)
        }
    };

    // Unauthenticated requests to all MoviePilot routes must be rejected with 401
    let mp_payload = json!({
        "enabled": true,
        "host": mock_origin,
        "api_key": "",
        "timeout_seconds": 5
    });
    for (uri, payload) in [
        ("/api/moviepilot/test", mp_payload.clone()),
        ("/api/moviepilot/sync-templates", mp_payload.clone()),
        (
            "/api/moviepilot/test-parse",
            json!({
                "sample": "Dune (2021)/Dune 2160p.mkv",
                "media_kind": "movie"
            }),
        ),
    ] {
        let (status, _) = send_post(uri, None, payload).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "unauthenticated POST {} must return 401",
            uri
        );
    }
    assert!(
        captured_keys.lock().is_empty(),
        "unauthenticated requests must not reach upstream MoviePilot"
    );

    // Authenticated test and sync-templates hydrate stored key and return parsed rename formats
    for uri in ["/api/moviepilot/test", "/api/moviepilot/sync-templates"] {
        let (status, body) = send_post(uri, Some(&api_token), mp_payload.clone()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.get("connected").and_then(|v| v.as_bool()), Some(true));
        assert_eq!(
            body.get("movie_rename_format").and_then(|v| v.as_str()),
            Some("{{title}} ({{year}})/{{title}} {{videoFormat}}{{fileExt}}")
        );
        assert_eq!(
            body.get("tv_rename_format").and_then(|v| v.as_str()),
            Some("{{title}}/Season {{season}}/{{title}} {{season_episode}}{{fileExt}}")
        );
    }

    // Whitespace-only api_key falls back to the stored key on matching origin
    let (status, _) = send_post(
        "/api/moviepilot/test",
        Some(&api_token),
        json!({
            "enabled": true,
            "host": format!("{}/", mock_origin),
            "api_key": "   \t  ",
            "timeout_seconds": 5
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Explicit inline api_key overrides the stored key
    let (status, _) = send_post(
        "/api/moviepilot/sync-templates",
        Some(&api_token),
        json!({
            "enabled": true,
            "host": mock_origin,
            "api_key": "INLINE_OVERRIDE_KEY",
            "timeout_seconds": 5
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // clear_api_key=true overrides both stored and inline keys
    let (status, _) = send_post(
        "/api/moviepilot/test",
        Some(&api_token),
        json!({
            "enabled": true,
            "host": mock_origin,
            "api_key": "INLINE_IGNORED_KEY",
            "clear_api_key": true,
            "timeout_seconds": 5
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = send_post(
        "/api/moviepilot/sync-templates",
        Some(&api_token),
        json!({
            "enabled": true,
            "host": mock_origin,
            "api_key": "",
            "clear_api_key": true,
            "timeout_seconds": 5
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    assert_eq!(
        *captured_keys.lock(),
        vec![
            Some("STORED_MOVIEPILOT_KEY".to_string()),
            Some("STORED_MOVIEPILOT_KEY".to_string()),
            Some("STORED_MOVIEPILOT_KEY".to_string()),
            Some("INLINE_OVERRIDE_KEY".to_string()),
            None,
            None,
        ]
    );

    // Authenticated test-parse succeeds with parsed specs and rejects blank input
    let (status, body) = send_post(
        "/api/moviepilot/test-parse",
        Some(&api_token),
        json!({
            "sample": "Dune (2021)/Dune 2160p REMUX.mkv",
            "media_kind": "movie",
            "movie_rename_format": "{{title}} ({{year}})/{{title}} {{videoFormat}} {{resourceType}}{{fileExt}}"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body.pointer("/specs/resolution").and_then(|v| v.as_str()),
        Some("2160p")
    );

    let (status, _) = send_post(
        "/api/moviepilot/test-parse",
        Some(&api_token),
        json!({
            "sample": "   "
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    server.abort();
}

#[tokio::test]
async fn test_notification_titles_emit_plain_text_without_emojis() {
    use tower::ServiceExt;

    let captured: Arc<Mutex<Vec<serde_json::Value>>> = Arc::new(Mutex::new(Vec::new()));
    let cap_clone = Arc::clone(&captured);
    let mock_app = axum::Router::new().route(
        "/notify",
        axum::routing::post(move |Json(payload): Json<serde_json::Value>| {
            let cap = Arc::clone(&cap_clone);
            async move {
                cap.lock().push(payload);
                StatusCode::OK
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, mock_app).await;
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.server.outbound_allowlist = vec!["127.0.0.1".to_string()];
    cfg.emby_webhook.callback_secret = "notify-title-secret".into();
    cfg.emby_webhook.push_library_new_to_notify = true;
    cfg.custom_notify.enabled = true;
    cfg.custom_notify.url = format!("http://{}/notify", addr);
    cfg.custom_notify.method = "POST".into();
    cfg.custom_notify.body_template = r#"{"title":"{{title}}","content":"{{content}}"}"#.into();

    let state = build_test_api_state(tmp.path(), &cfg);

    // Emby library.new notification title must be plain text without emojis
    let status = send_emby_webhook_request(
        state.clone(),
        "/api/webhook/emby?token=notify-title-secret",
        json!({
            "Event": "library.new",
            "Item": { "Name": "Frieren E01", "Path": "/Media/Frieren/E01.strm" }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Test message notify title must be plain text without emojis
    let app = build_router(state);
    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/test/notify")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "channel": "custom",
                        "config": cfg
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let payloads = captured.lock();
    assert_eq!(payloads.len(), 2);

    let emby_title = payloads[0]["title"].as_str().unwrap_or_default();
    assert_eq!(emby_title, "Emby 新媒体入库通知");
    assert!(!emby_title.contains('✨'));

    let test_title = payloads[1]["title"].as_str().unwrap_or_default();
    assert_eq!(test_title, "StrmFlow 通知管道连通性测试");
    assert!(!test_title.contains('🔔'));
}

#[tokio::test]
async fn test_telegram_studio_validate_transpile_and_test_routes() {
    use axum::routing::post as axum_post;
    use tower::ServiceExt;

    let sent_payloads = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
    let tg_mock = axum::Router::new().route(
        "/botSTUDIO_HTTP_TOK/sendMessage",
        axum_post({
            let out = Arc::clone(&sent_payloads);
            move |Json(body): Json<serde_json::Value>| async move {
                out.lock().push(body);
                Json(json!({ "ok": true }))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tg_addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, tg_mock).await;
    });

    let tmp = tempfile::TempDir::new().unwrap();
    let mut cfg = AppConfig::default();
    cfg.auth.enabled = false;
    cfg.server.outbound_allowlist = vec!["127.0.0.1".to_string()];
    cfg.telegram.enabled = true;
    cfg.telegram.api_base_url = format!("http://{}", tg_addr);
    cfg.telegram.bot_token = "STUDIO_HTTP_TOK".into();
    cfg.telegram.chat_id = "-100900".into();
    cfg.telegram.tmdb_api_key = "STORED_TMDB_KEY".into();

    let state = build_test_api_state(tmp.path(), &cfg);
    let db = state.coord.db.clone();
    let app = build_router(state.clone());

    let post_json = |uri: &str, payload: serde_json::Value| {
        let app = app.clone();
        let uri = uri.to_string();
        async move {
            let resp = app
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(&uri)
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(serde_json::to_vec(&payload).unwrap()))
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = resp.status();
            let bytes = axum::body::to_bytes(resp.into_body(), 2 * 1024 * 1024)
                .await
                .unwrap();
            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            (status, body)
        }
    };

    // Validate valid draft
    let (status, valid_res) = post_json(
        "/api/telegram/template/validate",
        json!({
            "event": "realtime_strm",
            "preset": "compact",
            "standard_template": "<b>{{task_name}}</b>\n{{details_html}}",
            "rich_html": "<p><b>{{task_name}}</b></p>"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(valid_res["valid"], true);
    assert!(valid_res["standard_errors"].as_array().unwrap().is_empty());
    assert!(valid_res["rich_errors"].as_array().unwrap().is_empty());
    assert!(!valid_res["previews"].as_array().unwrap().is_empty());

    // Validate invalid draft
    let (status, invalid_res) = post_json(
        "/api/telegram/template/validate",
        json!({
            "event": "realtime_strm",
            "preset": "compact",
            "standard_template": "<script>alert(1)</script>{{#if task_name}}unclosed",
            "rich_html": "<iframe src=\"https://evil.example\"></iframe>{{#if task_name}}"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(invalid_res["valid"], false);
    assert!(!invalid_res["standard_errors"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(!invalid_res["rich_errors"].as_array().unwrap().is_empty());

    // Transpile standard template to rich HTML and empty fallback
    let (status, transpile_res) = post_json(
        "/api/telegram/template/transpile",
        json!({
            "event": "realtime_strm",
            "standard_template": "<b>实时同步 · {{task_name}}</b>\n{{details_html}}\n<i>{{timestamp_html}}</i>"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let rich_html = transpile_res["rich_html"].as_str().unwrap_or_default();
    assert!(rich_html.contains("<p><b>实时同步 · {{task_name}}</b></p>"));
    assert!(rich_html.contains("{{changes_diff_html}}"));
    assert!(rich_html.contains("<footer>"));

    let (status, empty_transpile) = post_json(
        "/api/telegram/template/transpile",
        json!({
            "event": "emby_event",
            "standard_template": ""
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!empty_transpile["rich_html"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .is_empty());

    // Live Studio test dispatch with stored bot_token + tmdb_api_key handling
    let red = redact_config(cfg.clone());
    let (status, test_res) = post_json(
        "/api/telegram/template/test",
        json!({
            "event": "realtime_strm",
            "scenario": "single",
            "mode": "html",
            "telegram": red.telegram
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(test_res["message"]
        .as_str()
        .unwrap_or_default()
        .contains("单目录"));
    assert_eq!(sent_payloads.lock().len(), 1);
    assert_eq!(sent_payloads.lock()[0]["chat_id"], "-100900");
    assert_eq!(sent_payloads.lock()[0]["parse_mode"], "HTML");

    // clear_tmdb_api_key must not mutate persisted config in DB
    let mut cleared_tg = red.telegram.clone();
    cleared_tg.clear_tmdb_api_key = true;
    let (status, _) = post_json(
        "/api/telegram/template/test",
        json!({
            "event": "sync_task",
            "scenario": "single",
            "mode": "plain",
            "telegram": cleared_tg
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(sent_payloads.lock().len(), 2);
    assert!(sent_payloads.lock()[1].get("parse_mode").is_none());
    assert_eq!(
        db.load_config().unwrap().telegram.tmdb_api_key,
        "STORED_TMDB_KEY"
    );

    srv_handle.abort();
    state.coord.shutdown_log_writer().await;
}
