use super::super::IntegrationDispatcher;
use super::*;
use crate::models::AppConfig;
use axum::{routing::post, Json, Router};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[tokio::test]
async fn test_broadcast_emby_filter_words_ignore_html_tags_and_match_visible_text() {
    let tg_hits = Arc::new(AtomicUsize::new(0));
    let app = Router::new().route(
        "/botTEST_TOKEN/sendMessage",
        post({
            let hits = Arc::clone(&tg_hits);
            move || async move {
                hits.fetch_add(1, Ordering::SeqCst);
                Json(json!({ "ok": true }))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_telegram_api_base(format!("http://{}", addr));

    let mut cfg = AppConfig::default();
    cfg.telegram.enabled = true;
    cfg.telegram.notify_emby_event = true;
    cfg.telegram.bot_token = "TEST_TOKEN".to_string();
    cfg.telegram.chat_id = "12345".to_string();
    cfg.telegram.parse_mode = "html".to_string();
    cfg.telegram.use_google_proxy = false;
    cfg.telegram.filter_words = "code,href".to_string();

    let card = EmbyMediaNotifyCard {
        media_kind: "movie".to_string(),
        title: "Spirited Away".to_string(),
        library_name: "Movies".to_string(),
        tmdb_id: "129".to_string(),
        public_link: "https://emby.example.com".to_string(),
        item_id: "99".to_string(),
        ..Default::default()
    };

    let results =
        broadcast_emby_media_notification(&dispatcher, &cfg, &dispatcher.lan_client, &card).await;
    assert_eq!(tg_hits.load(Ordering::SeqCst), 1);
    assert_eq!(results.len(), 1);

    cfg.telegram.filter_words = "Spirited".to_string();
    let filtered_results =
        broadcast_emby_media_notification(&dispatcher, &cfg, &dispatcher.lan_client, &card).await;
    assert_eq!(tg_hits.load(Ordering::SeqCst), 1);
    assert!(filtered_results.is_empty());

    server_handle.abort();
}

#[tokio::test]
async fn test_custom_notify_json_escaping_and_shutdown_cancellation() {
    use super::custom::escape_json_template_value;
    use crate::models::CustomMessageNotifyConfig;
    use parking_lot::Mutex;

    let raw_title = "Line1\n\"Quote\"\\Backslash\tTab\r\u{0008}";
    let escaped = escape_json_template_value(raw_title);
    let json_doc = format!(r#"{{"title":"{}","content":"ok"}}"#, escaped);
    let parsed: serde_json::Value =
        serde_json::from_str(&json_doc).expect("escaped template must produce valid JSON");
    assert_eq!(parsed["title"], raw_title);

    let captured = Arc::new(Mutex::new(String::new()));
    let captured_srv = Arc::clone(&captured);
    let app = Router::new().route(
        "/hook",
        post(move |body: String| {
            let captured = Arc::clone(&captured_srv);
            async move {
                *captured.lock() = body;
                axum::http::StatusCode::OK
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let cm = CustomMessageNotifyConfig {
        enabled: true,
        name: "TestHook".into(),
        url: format!("http://{}/hook", addr),
        method: "POST".into(),
        body_template: r#"{"title":"{{title}}","content":"{{content}}"}"#.into(),
        ..Default::default()
    };
    send_custom_notify(&dispatcher, &cm, raw_title, "C:\\path\\to\\file\r\n\"ok\"")
        .await
        .expect("custom notify should succeed");
    let body_json: serde_json::Value =
        serde_json::from_str(&captured.lock()).expect("posted body must be valid JSON");
    assert_eq!(body_json["title"], raw_title);
    assert_eq!(body_json["content"], "C:\\path\\to\\file\r\n\"ok\"");

    let (_tx, rx) = tokio::sync::watch::channel(true);
    let cancelled_dispatcher = IntegrationDispatcher::new().unwrap().with_shutdown_rx(rx);
    let err = send_custom_notify(&cancelled_dispatcher, &cm, "t", "c")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("已取消"));

    server.abort();
}
