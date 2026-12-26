use super::super::*;
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn test_broadcast_notification_concurrent_and_wechat_token_cache() {
    use axum::{
        extract::Query,
        http::StatusCode,
        routing::{get, post},
        Json, Router,
    };
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let tg_hits = Arc::new(AtomicUsize::new(0));
    let last_tg_payload = Arc::new(Mutex::new(serde_json::Value::Null));
    let wc_token_hits = Arc::new(AtomicUsize::new(0));
    let wc_send_hits = Arc::new(AtomicUsize::new(0));
    let cm_hits = Arc::new(AtomicUsize::new(0));
    let expire_next_code = Arc::new(AtomicUsize::new(0)); // 0 = ok, 42001 / 40014 = return that errcode once
    let fail_custom = Arc::new(AtomicBool::new(false));
    let token_seq = Arc::new(AtomicUsize::new(0));
    let short_ttl = Arc::new(AtomicBool::new(false));
    let barrier_active = Arc::new(AtomicBool::new(true));
    let barrier = Arc::new(tokio::sync::Barrier::new(3));

    let app = Router::new()
        .route(
            "/botTEST_TOKEN/sendMessage",
            post({
                let h = tg_hits.clone();
                let payload_out = last_tg_payload.clone();
                let active = barrier_active.clone();
                let b = barrier.clone();
                move |Json(body): Json<serde_json::Value>| async move {
                    if active.load(Ordering::SeqCst) {
                        b.wait().await;
                    }
                    h.fetch_add(1, Ordering::SeqCst);
                    *payload_out.lock() = body;
                    Json(json!({ "ok": true }))
                }
            }),
        )
        .route(
            "/cgi-bin/gettoken",
            get({
                let h = wc_token_hits.clone();
                let seq = token_seq.clone();
                let sttl = short_ttl.clone();
                move || async move {
                    h.fetch_add(1, Ordering::SeqCst);
                    let n = seq.fetch_add(1, Ordering::SeqCst) + 1;
                    let expires_in = if sttl.load(Ordering::SeqCst) {
                        250
                    } else {
                        7200
                    };
                    Json(json!({
                        "errcode": 0,
                        "errmsg": "ok",
                        "access_token": format!("tok-{}", n),
                        "expires_in": expires_in
                    }))
                }
            }),
        )
        .route(
            "/cgi-bin/message/send",
            post({
                let h = wc_send_hits.clone();
                let exp = expire_next_code.clone();
                let active = barrier_active.clone();
                let b = barrier.clone();
                move |Query(_q): Query<HashMap<String, String>>| async move {
                    if active.load(Ordering::SeqCst) {
                        b.wait().await;
                    }
                    h.fetch_add(1, Ordering::SeqCst);
                    let code = exp.swap(0, Ordering::SeqCst);
                    if code != 0 {
                        Json(json!({ "errcode": code, "errmsg": "token expired" }))
                    } else {
                        Json(json!({ "errcode": 0, "errmsg": "ok" }))
                    }
                }
            }),
        )
        .route(
            "/custom-notify",
            post({
                let h = cm_hits.clone();
                let fail = fail_custom.clone();
                let active = barrier_active.clone();
                let b = barrier.clone();
                move || async move {
                    if active.load(Ordering::SeqCst) {
                        b.wait().await;
                    }
                    h.fetch_add(1, Ordering::SeqCst);
                    if fail.load(Ordering::SeqCst) {
                        StatusCode::INTERNAL_SERVER_ERROR
                    } else {
                        StatusCode::OK
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base_url = format!("http://{}", addr);

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_telegram_api_base(base_url.clone());

    let mut cfg = AppConfig::default();
    cfg.telegram.enabled = true;
    cfg.telegram.bot_token = "TEST_TOKEN".into();
    cfg.telegram.chat_id = "12345".into();
    cfg.telegram.use_google_proxy = false;

    cfg.wechat.enabled = true;
    cfg.wechat.mode = "app".into();
    cfg.wechat.corpid = "corp-1".into();
    cfg.wechat.appsecret = "sec-1".into();
    cfg.wechat.agentid = "1000002".into();
    cfg.wechat.proxy_url = base_url.clone();

    cfg.custom_notify.enabled = true;
    cfg.custom_notify.name = "CustomHook".into();
    cfg.custom_notify.url = format!("{}/custom-notify", base_url);

    // All 3 channels must overlap at the barrier and return in [Telegram, WeChat, Custom] order.
    let results = tokio::time::timeout(
        Duration::from_secs(5),
        dispatcher.broadcast_notification(
            &cfg,
            &dispatcher.lan_client,
            "sync_task",
            "Title",
            "Body",
        ),
    )
    .await
    .expect("Telegram + WeChat + Custom must run concurrently");
    barrier_active.store(false, Ordering::SeqCst);
    assert_eq!(tg_hits.load(Ordering::SeqCst), 1);
    let tg_payload = last_tg_payload.lock().clone();
    assert_eq!(tg_payload["parse_mode"], "HTML");
    let tg_text = tg_payload["text"].as_str().unwrap_or_default();
    assert!(
        tg_text.contains("<b>🔔 Title</b>"),
        "expected generic title in Telegram payload, got: {}",
        tg_text
    );
    assert!(
        tg_text.contains("Body"),
        "expected generic body in Telegram payload, got: {}",
        tg_text
    );
    assert_eq!(wc_token_hits.load(Ordering::SeqCst), 1);
    assert_eq!(wc_send_hits.load(Ordering::SeqCst), 1);
    assert_eq!(cm_hits.load(Ordering::SeqCst), 1);
    assert_eq!(
        results,
        vec![
            "Telegram 消息推送成功".to_string(),
            "企业微信应用消息推送成功".to_string(),
            "CustomHook 推送成功".to_string(),
        ]
    );

    // Second WeChat message via cloned dispatcher reuses cached token (0 extra /cgi-bin/gettoken calls)
    let cloned_dispatcher = dispatcher.clone();
    let second_msg = cloned_dispatcher
        .send_wechat(&cfg.wechat, "second message")
        .await
        .unwrap();
    assert_eq!(second_msg, "企业微信应用消息推送成功");
    assert_eq!(
        wc_token_hits.load(Ordering::SeqCst),
        1,
        "second WeChat send must reuse cached access_token without hitting /cgi-bin/gettoken"
    );
    assert_eq!(wc_send_hits.load(Ordering::SeqCst), 2);

    // Expired token errcode 42001 invalidates cache, refreshes once, and retries once
    expire_next_code.store(42001, Ordering::SeqCst);
    let retried_42001 = dispatcher
        .send_wechat(&cfg.wechat, "after 42001")
        .await
        .unwrap();
    assert_eq!(retried_42001, "企业微信应用消息推送成功");
    assert_eq!(wc_token_hits.load(Ordering::SeqCst), 2);
    assert_eq!(wc_send_hits.load(Ordering::SeqCst), 4);

    // Invalid token errcode 40014 also invalidates cache, refreshes once, and retries once
    expire_next_code.store(40014, Ordering::SeqCst);
    let retried_40014 = dispatcher
        .send_wechat(&cfg.wechat, "after 40014")
        .await
        .unwrap();
    assert_eq!(retried_40014, "企业微信应用消息推送成功");
    assert_eq!(wc_token_hits.load(Ordering::SeqCst), 3);
    assert_eq!(wc_send_hits.load(Ordering::SeqCst), 6);

    // Partial failure isolation in broadcast_notification
    fail_custom.store(true, Ordering::SeqCst);
    let iso_results = dispatcher
        .broadcast_notification(&cfg, &dispatcher.lan_client, "sync_task", "Title", "Body")
        .await;
    assert_eq!(iso_results.len(), 3);
    assert_eq!(iso_results[0], "Telegram 消息推送成功");
    assert_eq!(iso_results[1], "企业微信应用消息推送成功");
    assert!(iso_results[2].contains("自定义通知发送失败"));

    // Token with expires_in <= 300s refresh margin is not reused
    short_ttl.store(true, Ordering::SeqCst);
    let mut short_wc = cfg.wechat.clone();
    short_wc.corpid = "corp-short".into();
    dispatcher.send_wechat(&short_wc, "short 1").await.unwrap();
    let hits_after_first = wc_token_hits.load(Ordering::SeqCst);
    dispatcher.send_wechat(&short_wc, "short 2").await.unwrap();
    assert_eq!(
        wc_token_hits.load(Ordering::SeqCst),
        hits_after_first + 1,
        "token with expires_in <= 300s must not be reused from cache"
    );

    server_handle.abort();
}

#[tokio::test]
async fn test_notifications_category_gating_filter_words_wechat_bot_and_custom_get_post() {
    use axum::{
        body::Bytes,
        extract::Query,
        http::{HeaderMap, StatusCode},
        routing::{get, post},
        Json, Router,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    // Unit tests for hit_filter_words (regex, semicolon/newline splitting, invalid-regex fallback)
    assert!(IntegrationDispatcher::hit_filter_words(
        "Episode 01 [Trailer] added",
        "\\[Trailer\\]"
    ));
    assert!(IntegrationDispatcher::hit_filter_words(
        "Sample clip added",
        "Trailer;Sample；Preview"
    ));
    assert!(IntegrationDispatcher::hit_filter_words(
        "Contains [unclosed literal",
        "[unclosed"
    ));
    assert!(!IntegrationDispatcher::hit_filter_words(
        "Normal movie sync",
        "Trailer\nSample;Extras"
    ));

    let tg_hits = Arc::new(AtomicUsize::new(0));
    let bot_hits = Arc::new(AtomicUsize::new(0));
    let last_bot_key = Arc::new(Mutex::new(String::new()));
    let last_get_query = Arc::new(Mutex::new(HashMap::<String, String>::new()));
    let last_post_body = Arc::new(Mutex::new(String::new()));
    let last_custom_header = Arc::new(Mutex::new(String::new()));

    let app = Router::new()
        .route(
            "/botTG_TOK/sendMessage",
            post({
                let h = tg_hits.clone();
                move || async move {
                    h.fetch_add(1, Ordering::SeqCst);
                    Json(json!({ "ok": true }))
                }
            }),
        )
        .route(
            "/cgi-bin/webhook/send",
            post({
                let h = bot_hits.clone();
                let lk = last_bot_key.clone();
                move |Query(q): Query<HashMap<String, String>>,
                      Json(body): Json<serde_json::Value>| async move {
                    h.fetch_add(1, Ordering::SeqCst);
                    *lk.lock() = q.get("key").cloned().unwrap_or_default();
                    assert_eq!(body["msgtype"], "markdown");
                    Json(json!({ "errcode": 0, "errmsg": "ok" }))
                }
            }),
        )
        .route(
            "/custom-get",
            get({
                let lq = last_get_query.clone();
                let lh = last_custom_header.clone();
                move |headers: HeaderMap, Query(q): Query<HashMap<String, String>>| async move {
                    *lq.lock() = q;
                    *lh.lock() = headers
                        .get("x-notify-auth")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or_default()
                        .to_string();
                    StatusCode::OK
                }
            }),
        )
        .route(
            "/custom-post",
            post({
                let lb = last_post_body.clone();
                let lh = last_custom_header.clone();
                move |headers: HeaderMap, body: Bytes| async move {
                    *lb.lock() = String::from_utf8_lossy(&body).to_string();
                    *lh.lock() = headers
                        .get("x-notify-auth")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or_default()
                        .to_string();
                    StatusCode::OK
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{}/", addr);

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_telegram_api_base(base.clone());

    let mut cfg = AppConfig::default();
    cfg.telegram.enabled = true;
    cfg.telegram.bot_token = "TG_TOK".into();
    cfg.telegram.chat_id = "999".into();
    cfg.telegram.notify_realtime_strm = false;
    cfg.telegram.notify_sync_task = true;
    cfg.telegram.filter_words = "IGNORE_ME".into();

    cfg.wechat.enabled = true;
    cfg.wechat.mode = "webhook_bot".into();
    cfg.wechat.proxy_url = base.clone();
    cfg.wechat.bot_webhook_key = "bot-key-xyz".into();
    cfg.wechat.notify_realtime_strm = true;
    cfg.wechat.notify_sync_task = false;
    cfg.wechat.filter_words = "SKIP_WC".into();

    // Category gating: realtime_strm sends to WeChat bot only, not Telegram
    let res_rt = dispatcher
        .broadcast_notification(
            &cfg,
            &dispatcher.lan_client,
            "realtime_strm",
            "Sync",
            "New ep",
        )
        .await;
    assert_eq!(res_rt, vec!["企业微信群机器人推送成功"]);
    assert_eq!(tg_hits.load(Ordering::SeqCst), 0);
    assert_eq!(bot_hits.load(Ordering::SeqCst), 1);
    assert_eq!(last_bot_key.lock().as_str(), "bot-key-xyz");

    // Filter words suppress matching non-test notifications
    let res_filtered = dispatcher
        .broadcast_notification(
            &cfg,
            &dispatcher.lan_client,
            "sync_task",
            "Title",
            "Contains IGNORE_ME token",
        )
        .await;
    assert!(res_filtered.is_empty());
    assert_eq!(tg_hits.load(Ordering::SeqCst), 0);

    // Category "test" bypasses enabled=false and filter_words
    cfg.telegram.enabled = false;
    cfg.wechat.enabled = false;
    let res_test = dispatcher
        .broadcast_notification(
            &cfg,
            &dispatcher.lan_client,
            "test",
            "Test",
            "IGNORE_ME and SKIP_WC",
        )
        .await;
    assert_eq!(
        res_test,
        vec![
            "Telegram 消息推送成功".to_string(),
            "企业微信群机器人推送成功".to_string(),
        ]
    );

    // Empty webhook_bot key returns error
    let mut empty_bot = cfg.wechat.clone();
    empty_bot.bot_webhook_key.clear();
    assert!(dispatcher.send_wechat(&empty_bot, "hi").await.is_err());

    // send_custom_notify GET and POST paths
    let mut hdrs = HashMap::new();
    hdrs.insert("X-Notify-Auth".into(), "secret-hdr".into());
    let custom_get = CustomMessageNotifyConfig {
        enabled: true,
        name: "BarkGet".into(),
        url: format!("{}custom-get?t={{{{title}}}}&c={{{{content}}}}", base),
        method: "GET".into(),
        body_template: String::new(),
        headers: hdrs.clone(),
        ..CustomMessageNotifyConfig::default()
    };
    let get_msg = dispatcher
        .send_custom_notify(&custom_get, "Hello World", "Line 1&2")
        .await
        .unwrap();
    assert_eq!(get_msg, "BarkGet 推送成功");
    assert_eq!(
        last_get_query.lock().get("t").map(String::as_str),
        Some("Hello World")
    );
    assert_eq!(
        last_get_query.lock().get("c").map(String::as_str),
        Some("Line 1&2")
    );
    assert_eq!(last_custom_header.lock().as_str(), "secret-hdr");

    let custom_post = CustomMessageNotifyConfig {
        enabled: true,
        name: "HookPost".into(),
        url: format!("{}custom-post", base),
        method: "POST".into(),
        body_template: r#"{"title":"{{title}}","body":"{{content}}"}"#.into(),
        headers: hdrs,
        ..CustomMessageNotifyConfig::default()
    };
    let post_msg = dispatcher
        .send_custom_notify(&custom_post, "Say \"Hi\"", "Line1\nLine2")
        .await
        .unwrap();
    assert_eq!(post_msg, "HookPost 推送成功");
    let parsed_post: serde_json::Value =
        serde_json::from_str(last_post_body.lock().as_str()).unwrap();
    assert_eq!(parsed_post["title"], "Say \"Hi\"");
    assert_eq!(parsed_post["body"], "Line1\nLine2");

    handle.abort();
}

#[test]
fn test_format_emby_telegram_markdown_movie_episode_and_escaping() {
    use super::super::emby::parse_emby_media_card_from_payload;
    use super::super::notifications::{escape_telegram_markdown, format_emby_telegram_markdown};

    assert_eq!(
        escape_telegram_markdown("foo_bar *bold* [link] `code`"),
        "foo\\_bar \\*bold\\* \\[link] \\`code\\`"
    );

    let grouped_payload = json!({
        "Event": "library.new",
        "Title": "蜂蜜柠檬苏打 - 8 new episodes added",
        "Description": "S01E05 - Ep5\nS01E12 - Ep12",
        "Item": {
            "Type": "Series",
            "Name": "蜂蜜柠檬苏打",
            "CommunityRating": 5.6,
            "ProviderIds": { "Tmdb": "247859", "Imdb": "tt31528958" },
            "Overview": "青春恋爱故事_测试*星号*".repeat(40)
        }
    });
    let (mut card, _, _) = parse_emby_media_card_from_payload(&grouped_payload, "", None);
    card.library_name = "动漫".into();
    card.timestamp = "2026-12-11 20:42:54".into();

    let md = format_emby_telegram_markdown(&card);
    assert!(md.starts_with("*📺 新入库 剧集 蜂蜜柠檬苏打 S01 E05-E12*"));
    assert!(md.contains("⭐ 评分：5.6/10"));
    assert!(md.contains("📚 类型：剧集"));
    assert!(md.contains("📂 媒体库：动漫"));
    assert!(md.contains("🎬 TMDB ID：247859"));
    assert!(md.contains("🎞️ IMDB ID：tt31528958"));
    assert!(md.contains("🕒 时间：2026-12-11 20:42:54"));
    assert!(md.contains("📝 剧情："));
    assert!(md.chars().count() <= 1024);

    let movie_payload = json!({
        "Event": "library.new",
        "Item": {
            "Type": "Movie",
            "Name": "花绿青绽放之日",
            "ProductionYear": 2026,
            "CommunityRating": 7.0,
            "ProviderIds": { "tmdb": "1279865", "imdb": "tt32192760" }
        }
    });
    let (mut mcard, _, _) = parse_emby_media_card_from_payload(&movie_payload, "", None);
    mcard.library_name = "动画电影".into();
    let mmd = format_emby_telegram_markdown(&mcard);
    assert!(mmd.starts_with("*🎬 新入库 电影 花绿青绽放之日 (2026)*"));
    assert!(mmd.contains("⭐ 评分：7/10"));
    assert!(mmd.contains("📚 类型：电影"));
    assert!(mmd.contains("📂 媒体库：动画电影"));
}

#[tokio::test]
async fn test_broadcast_emby_media_notification_send_photo_and_fallback() {
    use axum::{extract::Multipart, http::StatusCode, routing::post, Json, Router};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let fail_photo = Arc::new(AtomicBool::new(false));
    let photo_hits = Arc::new(AtomicUsize::new(0));
    let msg_hits = Arc::new(AtomicUsize::new(0));
    let captured_caption = Arc::new(Mutex::new(String::new()));
    let captured_photo_len = Arc::new(AtomicUsize::new(0));
    let captured_msg = Arc::new(Mutex::new(serde_json::Value::Null));

    let app = Router::new()
        .route(
            "/botPHOTO_TOK/sendPhoto",
            post({
                let fail = fail_photo.clone();
                let hits = photo_hits.clone();
                let cap_out = captured_caption.clone();
                let len_out = captured_photo_len.clone();
                move |mut mp: Multipart| async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    while let Ok(Some(field)) = mp.next_field().await {
                        let name = field.name().unwrap_or_default().to_string();
                        let bytes = field.bytes().await.unwrap_or_default();
                        if name == "caption" {
                            *cap_out.lock() = String::from_utf8_lossy(&bytes).to_string();
                        } else if name == "photo" {
                            len_out.store(bytes.len(), Ordering::SeqCst);
                        }
                    }
                    if fail.load(Ordering::SeqCst) {
                        (StatusCode::BAD_REQUEST, Json(json!({ "ok": false })))
                    } else {
                        (StatusCode::OK, Json(json!({ "ok": true })))
                    }
                }
            }),
        )
        .route(
            "/botPHOTO_TOK/sendMessage",
            post({
                let hits = msg_hits.clone();
                let out = captured_msg.clone();
                move |Json(body): Json<serde_json::Value>| async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    *out.lock() = body;
                    Json(json!({ "ok": true }))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_telegram_api_base(format!("http://{}", addr));

    let mut cfg = AppConfig::default();
    cfg.telegram.enabled = true;
    cfg.telegram.bot_token = "PHOTO_TOK".into();
    cfg.telegram.chat_id = "-1002748948771".into();
    cfg.telegram.use_google_proxy = false;
    cfg.telegram.notify_emby_event = true;

    let card = EmbyMediaNotifyCard {
        media_kind: "episode".into(),
        title: "弹珠汽水瓶里的千岁同学".into(),
        episode_label: "S01 E09".into(),
        rating: Some(7.6),
        library_name: "动漫".into(),
        tmdb_id: "261343".into(),
        imdb_id: "tt35769369".into(),
        overview: "千岁朔就读于藤志高中。".into(),
        public_link: "https://emby.example.com".into(),
        item_id: "9988".into(),
        timestamp: "2026-12-12 03:33:25".into(),
        poster_bytes: Some(vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10]),
        poster_content_type: Some("image/jpeg"),
        ..Default::default()
    };

    let res = dispatcher
        .broadcast_emby_media_notification(&cfg, &dispatcher.lan_client, &card)
        .await;
    assert_eq!(res, vec!["Telegram 图文推送成功".to_string()]);
    assert_eq!(photo_hits.load(Ordering::SeqCst), 1);
    assert_eq!(msg_hits.load(Ordering::SeqCst), 0);
    assert_eq!(captured_photo_len.load(Ordering::SeqCst), 6);
    assert!(captured_caption.lock().contains(
        "<b>📺 <a href=\"https://emby.example.com/web/index.html#!/item?id=9988\">弹珠汽水瓶里的千岁同学 S01 E09</a></b> · 新入库"
    ));

    // When sendPhoto fails (non-429), fallback cleanly to sendMessage with HTML
    fail_photo.store(true, Ordering::SeqCst);
    let res_fallback = dispatcher
        .broadcast_emby_media_notification(&cfg, &dispatcher.lan_client, &card)
        .await;
    assert_eq!(res_fallback, vec!["Telegram 消息推送成功".to_string()]);
    assert_eq!(photo_hits.load(Ordering::SeqCst), 2);
    assert_eq!(msg_hits.load(Ordering::SeqCst), 1);
    assert_eq!(captured_msg.lock()["parse_mode"], "HTML");

    // Markdown parse_mode now upgrades cleanly to native MarkdownV2
    cfg.telegram.parse_mode = "markdown".into();
    let res_md = dispatcher
        .broadcast_emby_media_notification(&cfg, &dispatcher.lan_client, &card)
        .await;
    assert_eq!(res_md, vec!["Telegram 消息推送成功".to_string()]);
    assert_eq!(captured_msg.lock()["parse_mode"], "MarkdownV2");
    assert_eq!(
        captured_msg.lock()["reply_markup"]["inline_keyboard"][0][0]["style"],
        "primary"
    );

    srv_handle.abort();
}

#[tokio::test]
async fn test_telegram_429_does_not_fallback_and_sync_html_presets_work() {
    use axum::{http::StatusCode, routing::post, Json, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let photo_hits = Arc::new(AtomicUsize::new(0));
    let msg_hits = Arc::new(AtomicUsize::new(0));
    let last_msg = Arc::new(Mutex::new(serde_json::Value::Null));

    let app = Router::new()
        .route(
            "/botRATE_TOK/sendPhoto",
            post({
                let hits = photo_hits.clone();
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    (
                        StatusCode::TOO_MANY_REQUESTS,
                        Json(json!({ "ok": false, "parameters": { "retry_after": 1 } })),
                    )
                }
            }),
        )
        .route(
            "/botRATE_TOK/sendMessage",
            post({
                let hits = msg_hits.clone();
                let out = last_msg.clone();
                move |Json(body): Json<serde_json::Value>| async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    *out.lock() = body;
                    Json(json!({ "ok": true }))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_telegram_api_base(format!("http://{}", addr));

    let mut cfg = AppConfig::default();
    cfg.telegram.enabled = true;
    cfg.telegram.bot_token = "RATE_TOK".into();
    cfg.telegram.chat_id = "-100123456".into();
    cfg.telegram.message_thread_id = Some(42);
    cfg.telegram.disable_notification = true;
    cfg.telegram.use_google_proxy = false;

    let card = EmbyMediaNotifyCard {
        media_kind: "movie".into(),
        title: "Test Movie".into(),
        poster_bytes: Some(vec![0xFF, 0xD8, 0xFF, 0xE0]),
        poster_content_type: Some("image/jpeg"),
        ..Default::default()
    };

    // 429 on sendPhoto retries and MUST NOT fall back to sendMessage
    let rate_res = dispatcher
        .broadcast_emby_media_notification(&cfg, &dispatcher.lan_client, &card)
        .await;
    assert_eq!(photo_hits.load(Ordering::SeqCst), 3);
    assert_eq!(msg_hits.load(Ordering::SeqCst), 0);
    assert!(rate_res[0].contains("429"));

    // Sync notification renders compact HTML with 2-level folder context and omits zero stats
    let stats = SyncExecutionStats {
        task_name: "Aniup".into(),
        mode: "RealtimeWebhook".into(),
        duration_ms: 4,
        strm_deleted: 1,
        ..Default::default()
    };
    let events = vec![DownstreamChangeEvent {
        action: "delete".into(),
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: "/Aniup/Frieren/Season 4/ep01.mkv".into(),
        local_path: "/mnt/strm/Aniup/Frieren/Season 4/ep01.strm".into(),
        file_size: 0,
    }];
    let sync_res = dispatcher
        .broadcast_sync_notification(
            &cfg,
            &dispatcher.lan_client,
            "realtime_strm",
            "StrmFlow 实时同步播报",
            &stats,
            &events,
        )
        .await;
    assert_eq!(sync_res, vec!["Telegram 消息推送成功".to_string()]);
    let sent = last_msg.lock().clone();
    assert_eq!(sent["parse_mode"], "HTML");
    assert_eq!(sent["message_thread_id"], 42);
    assert_eq!(sent["disable_notification"], true);
    let sent_text = sent["text"].as_str().unwrap_or_default();
    assert!(sent_text.contains("<b>⚡ 实时同步 · Aniup</b>"));
    assert!(sent_text.contains("-1 STRM"));
    assert!(!sent_text.contains("+0 STRM"));
    assert!(sent_text.contains("Frieren / Season 4"));
    assert!(sent_text.contains("-\u{00A0}<code>ep01.strm</code>"));
    assert!(!sent_text.contains("RealtimeWebhook"));

    // Markdown mode for sync events uses MarkdownV2 instead of falling back to plain text
    cfg.telegram.parse_mode = "markdown".into();
    let md_res = dispatcher
        .broadcast_sync_notification(
            &cfg,
            &dispatcher.lan_client,
            "realtime_strm",
            "StrmFlow 实时同步播报",
            &stats,
            &events,
        )
        .await;
    assert_eq!(md_res, vec!["Telegram 消息推送成功".to_string()]);
    let sent_md = last_msg.lock().clone();
    assert_eq!(sent_md["parse_mode"], "MarkdownV2");
    let md_text = sent_md["text"].as_str().unwrap_or_default();
    assert!(md_text.contains("Aniup"));
    assert!(md_text.contains(">\\-\u{00A0}`ep01.strm`"));

    // Rich HTML falls back cleanly to standard HTML sendMessage when endpoint returns 404
    cfg.telegram.parse_mode = "rich_html".into();
    let rich_fallback_res = dispatcher
        .broadcast_sync_notification(
            &cfg,
            &dispatcher.lan_client,
            "realtime_strm",
            "StrmFlow 实时同步播报",
            &stats,
            &events,
        )
        .await;
    assert_eq!(rich_fallback_res, vec!["Telegram 消息推送成功".to_string()]);
    assert_eq!(last_msg.lock()["parse_mode"], "HTML");

    srv_handle.abort();
}

#[tokio::test]
async fn test_telegram_send_rich_message_html_and_markdown_succeed() {
    use axum::{routing::post, Json, Router};

    let last_rich = Arc::new(Mutex::new(serde_json::Value::Null));
    let app = Router::new().route(
        "/botRICH_TOK/sendRichMessage",
        post({
            let out = last_rich.clone();
            move |Json(body): Json<serde_json::Value>| async move {
                *out.lock() = body;
                Json(json!({ "ok": true }))
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_telegram_api_base(format!("http://{}", addr));

    let mut cfg = AppConfig::default();
    cfg.telegram.enabled = true;
    cfg.telegram.bot_token = "RICH_TOK".into();
    cfg.telegram.chat_id = "-100999".into();
    cfg.telegram.use_google_proxy = false;
    cfg.telegram.parse_mode = "rich_html".into();
    cfg.telegram.template_preset = "detailed".into();

    let stats = SyncExecutionStats {
        task_name: "Aniup".into(),
        mode: "RealtimeWebhook".into(),
        duration_ms: 3,
        strm_created: 1,
        ..Default::default()
    };
    let events = vec![DownstreamChangeEvent {
        action: "create".into(),
        media_kind: "strm".into(),
        is_dir: false,
        cloud_rel_path: "/Show/Season 1/ep01.strm".into(),
        local_path: "/mnt/strm/Show/Season 1/ep01.strm".into(),
        file_size: 100,
    }];
    let res = dispatcher
        .broadcast_sync_notification(
            &cfg,
            &dispatcher.lan_client,
            "realtime_strm",
            "StrmFlow 实时同步播报",
            &stats,
            &events,
        )
        .await;
    assert_eq!(res, vec!["Telegram Rich 消息推送成功".to_string()]);
    let rich_html = last_rich.lock()["rich_message"]["html"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(rich_html.contains("<p><b>⚡ 实时同步 · Aniup</b></p>"));
    assert!(rich_html.contains("<table bordered striped compact>"));
    assert!(rich_html.contains("+1 STRM"));
    assert!(rich_html.contains("class=\"language-diff\""));

    cfg.telegram.parse_mode = "rich_markdown".into();
    let res_rmd = dispatcher
        .broadcast_sync_notification(
            &cfg,
            &dispatcher.lan_client,
            "realtime_strm",
            "StrmFlow 实时同步播报",
            &stats,
            &events,
        )
        .await;
    assert_eq!(res_rmd, vec!["Telegram Rich 消息推送成功".to_string()]);
    let rich_md = last_rich.lock()["rich_message"]["markdown"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(rich_md.contains("**实时同步 · Aniup**"));
    assert!(rich_md.contains("+1 STRM"));

    srv_handle.abort();
}

#[tokio::test]
async fn test_broadcast_notification_sync_task_preserves_title_and_body_across_modes() {
    use crate::models::{TelegramInlineButtonTemplate, TelegramTopicRouting};
    use axum::{http::StatusCode, routing::post, Json, Router};
    use std::sync::atomic::{AtomicBool, Ordering};

    let last_msg = Arc::new(Mutex::new(serde_json::Value::Null));
    let last_rich = Arc::new(Mutex::new(serde_json::Value::Null));
    let fail_rich = Arc::new(AtomicBool::new(false));

    let app = Router::new()
        .route(
            "/botGEN_TOK/sendMessage",
            post({
                let out = last_msg.clone();
                move |Json(body): Json<serde_json::Value>| async move {
                    *out.lock() = body;
                    Json(json!({ "ok": true }))
                }
            }),
        )
        .route(
            "/botGEN_TOK/sendRichMessage",
            post({
                let out = last_rich.clone();
                let fail = fail_rich.clone();
                move |Json(body): Json<serde_json::Value>| async move {
                    if fail.load(Ordering::SeqCst) {
                        return (
                            StatusCode::NOT_FOUND,
                            Json(json!({ "ok": false, "description": "Not Found" })),
                        );
                    }
                    *out.lock() = body;
                    (StatusCode::OK, Json(json!({ "ok": true })))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_telegram_api_base(format!("http://{}", addr));

    let mut cfg = AppConfig::default();
    cfg.telegram.enabled = true;
    cfg.telegram.bot_token = "GEN_TOK".into();
    cfg.telegram.chat_id = "-100100".into();
    cfg.telegram.use_google_proxy = false;
    cfg.telegram.enable_inline_buttons = true;
    cfg.telegram.category_routes.insert(
        "sync_task".into(),
        TelegramTopicRouting {
            chat_id: "-100200".into(),
            message_thread_id: Some(77),
            disable_notification: Some(true),
        },
    );
    // Structured sync_task custom templates and buttons must be ignored by generic delivery.
    cfg.telegram.custom_templates.insert(
        "sync_task".into(),
        "<b>SYNC_CUSTOM {{task_name}}</b>".into(),
    );
    cfg.telegram.custom_rich_templates.insert(
        "sync_task".into(),
        "<p><b>SYNC_RICH_CUSTOM {{task_name}}</b></p>".into(),
    );
    cfg.telegram.custom_inline_buttons.insert(
        "sync_task".into(),
        vec![vec![TelegramInlineButtonTemplate {
            text: "Sync Button".into(),
            url: "https://example.com/sync".into(),
            style: "primary".into(),
        }]],
    );

    let title = "Workflow Alert";
    let body = "Processed 7 items";

    // Html mode
    cfg.telegram.parse_mode = "html".into();
    let res = dispatcher
        .broadcast_notification(&cfg, &dispatcher.lan_client, "sync_task", title, body)
        .await;
    assert_eq!(res, vec!["Telegram 消息推送成功".to_string()]);
    let sent = last_msg.lock().clone();
    assert_eq!(sent["chat_id"], "-100200");
    assert_eq!(sent["message_thread_id"], 77);
    assert_eq!(sent["disable_notification"], true);
    assert_eq!(sent["parse_mode"], "HTML");
    assert!(sent.get("reply_markup").is_none());
    let text = sent["text"].as_str().unwrap_or_default();
    assert!(text.contains(title), "html missing title: {}", text);
    assert!(text.contains(body), "html missing body: {}", text);
    assert!(!text.contains("SYNC_CUSTOM"));

    // RichHtml mode
    cfg.telegram.parse_mode = "rich_html".into();
    let res = dispatcher
        .broadcast_notification(&cfg, &dispatcher.lan_client, "sync_task", title, body)
        .await;
    assert_eq!(res, vec!["Telegram Rich 消息推送成功".to_string()]);
    let sent = last_rich.lock().clone();
    assert_eq!(sent["chat_id"], "-100200");
    assert_eq!(sent["message_thread_id"], 77);
    assert!(sent.get("reply_markup").is_none());
    let rich_html = sent["rich_message"]["html"].as_str().unwrap_or_default();
    assert!(
        rich_html.contains(title),
        "rich_html missing title: {}",
        rich_html
    );
    assert!(
        rich_html.contains(body),
        "rich_html missing body: {}",
        rich_html
    );
    assert!(!rich_html.contains("SYNC_RICH_CUSTOM"));

    // RichHtml fallback when sendRichMessage fails must use generic HTML, not downgrade structured custom rich template.
    fail_rich.store(true, Ordering::SeqCst);
    *last_msg.lock() = serde_json::Value::Null;
    let res = dispatcher
        .broadcast_notification(&cfg, &dispatcher.lan_client, "sync_task", title, body)
        .await;
    assert_eq!(res, vec!["Telegram 消息推送成功".to_string()]);
    let sent = last_msg.lock().clone();
    assert_eq!(sent["parse_mode"], "HTML");
    let fallback_text = sent["text"].as_str().unwrap_or_default();
    assert!(fallback_text.contains("<b>🔔 Workflow Alert</b>"));
    assert!(fallback_text.contains(body));
    assert!(!fallback_text.contains("SYNC_RICH_CUSTOM"));
    fail_rich.store(false, Ordering::SeqCst);

    // MarkdownV2 mode
    cfg.telegram.parse_mode = "markdown".into();
    let res = dispatcher
        .broadcast_notification(&cfg, &dispatcher.lan_client, "sync_task", title, body)
        .await;
    assert_eq!(res, vec!["Telegram 消息推送成功".to_string()]);
    let sent = last_msg.lock().clone();
    assert_eq!(sent["parse_mode"], "MarkdownV2");
    assert!(sent.get("reply_markup").is_none());
    let md_text = sent["text"].as_str().unwrap_or_default();
    assert!(
        md_text.contains(title),
        "markdown_v2 missing title: {}",
        md_text
    );
    assert!(
        md_text.contains(body),
        "markdown_v2 missing body: {}",
        md_text
    );
    assert!(!md_text.contains("SYNC_CUSTOM"));

    // RichMarkdown mode
    cfg.telegram.parse_mode = "rich_markdown".into();
    let res = dispatcher
        .broadcast_notification(&cfg, &dispatcher.lan_client, "sync_task", title, body)
        .await;
    assert_eq!(res, vec!["Telegram Rich 消息推送成功".to_string()]);
    let sent = last_rich.lock().clone();
    let rich_md = sent["rich_message"]["markdown"]
        .as_str()
        .unwrap_or_default();
    assert!(
        rich_md.contains(title),
        "rich_markdown missing title: {}",
        rich_md
    );
    assert!(
        rich_md.contains(body),
        "rich_markdown missing body: {}",
        rich_md
    );

    // Plain mode
    cfg.telegram.parse_mode = "plain".into();
    let res = dispatcher
        .broadcast_notification(&cfg, &dispatcher.lan_client, "sync_task", title, body)
        .await;
    assert_eq!(res, vec!["Telegram 消息推送成功".to_string()]);
    let sent = last_msg.lock().clone();
    assert!(sent.get("parse_mode").is_none());
    let plain_text = sent["text"].as_str().unwrap_or_default();
    assert!(
        plain_text.contains(title),
        "plain missing title: {}",
        plain_text
    );
    assert!(
        plain_text.contains(body),
        "plain missing body: {}",
        plain_text
    );

    // Circuit breaker keeps alert preset and custom template behavior.
    cfg.telegram.parse_mode = "html".into();
    let res = dispatcher
        .broadcast_notification(
            &cfg,
            &dispatcher.lan_client,
            "circuit_breaker",
            "熔断触发",
            "待删 500 项",
        )
        .await;
    assert_eq!(res, vec!["Telegram 消息推送成功".to_string()]);
    let cb_default_text = last_msg.lock()["text"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(cb_default_text.contains("<b>🚨 熔断触发</b>"));
    assert!(cb_default_text.contains("待删 500 项"));

    cfg.telegram.custom_templates.insert(
        "circuit_breaker".into(),
        "<b>ALERT {{title}}</b> | {{content}}".into(),
    );
    let res = dispatcher
        .broadcast_notification(
            &cfg,
            &dispatcher.lan_client,
            "circuit_breaker",
            "熔断触发",
            "待删 500 项",
        )
        .await;
    assert_eq!(res, vec!["Telegram 消息推送成功".to_string()]);
    let cb_custom_text = last_msg.lock()["text"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert_eq!(cb_custom_text, "<b>ALERT 熔断触发</b> | 待删 500 项");

    srv_handle.abort();
}

#[tokio::test]
async fn test_send_telegram_studio_test_events_and_format_modes() {
    use axum::{http::StatusCode, routing::post, Json, Router};
    use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};

    let rich_status = Arc::new(AtomicU16::new(200));
    let rich_hits = Arc::new(AtomicUsize::new(0));
    let msg_hits = Arc::new(AtomicUsize::new(0));
    let last_rich = Arc::new(Mutex::new(serde_json::Value::Null));
    let last_msg = Arc::new(Mutex::new(serde_json::Value::Null));

    let app = Router::new()
        .route(
            "/botSTUDIO_TOK/sendRichMessage",
            post({
                let status = Arc::clone(&rich_status);
                let hits = Arc::clone(&rich_hits);
                let out = Arc::clone(&last_rich);
                move |Json(body): Json<serde_json::Value>| async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    *out.lock() = body;
                    match status.load(Ordering::SeqCst) {
                        400 => (
                            StatusCode::BAD_REQUEST,
                            Json(json!({
                                "ok": false,
                                "description": "Bad Request: can't parse entities"
                            })),
                        ),
                        401 => (
                            StatusCode::UNAUTHORIZED,
                            Json(json!({ "ok": false, "description": "Unauthorized" })),
                        ),
                        502 => (
                            StatusCode::BAD_GATEWAY,
                            Json(json!({ "ok": false, "description": "Bad Gateway" })),
                        ),
                        _ => (StatusCode::OK, Json(json!({ "ok": true }))),
                    }
                }
            }),
        )
        .route(
            "/botSTUDIO_TOK/sendMessage",
            post({
                let hits = Arc::clone(&msg_hits);
                let out = Arc::clone(&last_msg);
                move |Json(body): Json<serde_json::Value>| async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    *out.lock() = body;
                    (StatusCode::OK, Json(json!({ "ok": true })))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_telegram_api_base(format!("http://{}", addr));

    let tg = TelegramChannelConfig {
        enabled: true,
        bot_token: "STUDIO_TOK".into(),
        chat_id: "-100300".into(),
        parse_mode: "rich_html".into(),
        ..Default::default()
    };

    for (event, scenario, expected_label) in [
        ("realtime_strm", "single", "单目录"),
        ("sync_task", "single", "单目录"),
        ("circuit_breaker", "", ""),
        ("unknown_custom_event", "single", "单目录"),
    ] {
        let rich_ok = dispatcher
            .send_telegram_studio_test(
                &dispatcher.lan_client,
                &tg,
                event,
                scenario,
                Some("rich_html"),
            )
            .await
            .unwrap();
        assert!(rich_ok.contains("Rich"), "event {} got {}", event, rich_ok);
        if !expected_label.is_empty() {
            assert!(rich_ok.contains(expected_label));
        }
        assert!(last_rich.lock()["rich_message"]["html"].is_string());

        let html_ok = dispatcher
            .send_telegram_studio_test(&dispatcher.lan_client, &tg, event, scenario, Some("html"))
            .await
            .unwrap();
        assert!(html_ok.contains("普通消息"));
        assert_eq!(last_msg.lock()["parse_mode"], "HTML");

        let md_ok = dispatcher
            .send_telegram_studio_test(
                &dispatcher.lan_client,
                &tg,
                event,
                scenario,
                Some("markdown"),
            )
            .await
            .unwrap();
        assert!(md_ok.contains("普通消息"));
        assert_eq!(last_msg.lock()["parse_mode"], "MarkdownV2");

        let plain_ok = dispatcher
            .send_telegram_studio_test(&dispatcher.lan_client, &tg, event, scenario, Some("plain"))
            .await
            .unwrap();
        assert!(plain_ok.contains("普通消息"));
        assert!(last_msg.lock().get("parse_mode").is_none());
    }

    // Format error on Rich HTML downgrades cleanly to legacy HTML for both sync and generic events.
    rich_status.store(400, Ordering::SeqCst);
    for event in ["realtime_strm", "circuit_breaker"] {
        let degraded = dispatcher
            .send_telegram_studio_test(
                &dispatcher.lan_client,
                &tg,
                event,
                "single",
                Some("rich_html"),
            )
            .await
            .unwrap();
        assert!(
            degraded.contains("已降级普通消息"),
            "expected legacy HTML downgrade for {}, got {}",
            event,
            degraded
        );
        assert_eq!(last_msg.lock()["parse_mode"], "HTML");
    }

    // 401 Unauthorized must not downgrade to sendMessage.
    rich_status.store(401, Ordering::SeqCst);
    let msg_before_401 = msg_hits.load(Ordering::SeqCst);
    let err_401 = dispatcher
        .send_telegram_studio_test(
            &dispatcher.lan_client,
            &tg,
            "sync_task",
            "single",
            Some("rich_html"),
        )
        .await
        .unwrap_err();
    assert!(err_401.to_string().contains("401"));
    assert_eq!(msg_hits.load(Ordering::SeqCst), msg_before_401);

    // 5xx transient error must not downgrade to sendMessage.
    rich_status.store(502, Ordering::SeqCst);
    let msg_before_502 = msg_hits.load(Ordering::SeqCst);
    let err_502 = dispatcher
        .send_telegram_studio_test(
            &dispatcher.lan_client,
            &tg,
            "circuit_breaker",
            "",
            Some("rich_html"),
        )
        .await
        .unwrap_err();
    assert!(err_502.to_string().contains("502"));
    assert_eq!(msg_hits.load(Ordering::SeqCst), msg_before_502);

    assert!(rich_hits.load(Ordering::SeqCst) > 0);
    srv_handle.abort();
}

#[tokio::test]
async fn test_send_telegram_studio_test_emby_event_cover_fallbacks_offline() {
    use axum::{body::Bytes, http::StatusCode, routing::post, Json, Router};
    use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};

    let rich_status = Arc::new(AtomicU16::new(200));
    let photo_status = Arc::new(AtomicU16::new(200));
    let photo_hits = Arc::new(AtomicUsize::new(0));
    let msg_hits = Arc::new(AtomicUsize::new(0));
    let last_rich_raw = Arc::new(Mutex::new(String::new()));
    let last_photo_raw = Arc::new(Mutex::new(String::new()));
    let last_msg = Arc::new(Mutex::new(serde_json::Value::Null));

    let app = Router::new()
        .route(
            "/botEMBY_STUDIO/sendRichMessage",
            post({
                let status = Arc::clone(&rich_status);
                let out = Arc::clone(&last_rich_raw);
                move |body: Bytes| async move {
                    *out.lock() = String::from_utf8_lossy(&body).to_string();
                    match status.load(Ordering::SeqCst) {
                        404 => (
                            StatusCode::NOT_FOUND,
                            Json(json!({ "ok": false, "description": "Not Found" })),
                        ),
                        401 => (
                            StatusCode::UNAUTHORIZED,
                            Json(json!({ "ok": false, "description": "Unauthorized" })),
                        ),
                        _ => (StatusCode::OK, Json(json!({ "ok": true }))),
                    }
                }
            }),
        )
        .route(
            "/botEMBY_STUDIO/sendPhoto",
            post({
                let status = Arc::clone(&photo_status);
                let hits = Arc::clone(&photo_hits);
                let out = Arc::clone(&last_photo_raw);
                move |body: Bytes| async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    *out.lock() = String::from_utf8_lossy(&body).to_string();
                    match status.load(Ordering::SeqCst) {
                        400 => (
                            StatusCode::BAD_REQUEST,
                            Json(json!({ "ok": false, "description": "Bad Request: wrong file" })),
                        ),
                        401 => (
                            StatusCode::UNAUTHORIZED,
                            Json(json!({ "ok": false, "description": "Unauthorized" })),
                        ),
                        _ => (StatusCode::OK, Json(json!({ "ok": true }))),
                    }
                }
            }),
        )
        .route(
            "/botEMBY_STUDIO/sendMessage",
            post({
                let hits = Arc::clone(&msg_hits);
                let out = Arc::clone(&last_msg);
                move |Json(body): Json<serde_json::Value>| async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    *out.lock() = body;
                    (StatusCode::OK, Json(json!({ "ok": true })))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new()
        .unwrap()
        .with_telegram_api_base(format!("http://{}", addr));

    // Pre-seed all four Studio sample cover keys so emby_event tests stay 100% offline.
    let fake_jpg = vec![0xFFu8, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
    {
        let mut cache = dispatcher.poster_cache.lock();
        for key in [
            "studio_sample|suzume|poster",
            "studio_sample|suzume|backdrop",
            "studio_sample|frieren|poster",
            "studio_sample|frieren|backdrop",
        ] {
            cache.insert(key.to_string(), fake_jpg.clone(), "image/jpeg");
        }
    }

    let mut tg = TelegramChannelConfig {
        enabled: true,
        bot_token: "EMBY_STUDIO".into(),
        chat_id: "-100400".into(),
        parse_mode: "rich_html".into(),
        emby_poster_style: "poster".into(),
        ..Default::default()
    };

    // Rich HTML with cached inline poster sends multipart sendRichMessage.
    let rich_ok = dispatcher
        .send_telegram_studio_test(
            &dispatcher.lan_client,
            &tg,
            "emby_event",
            "movie",
            Some("rich_html"),
        )
        .await
        .unwrap();
    assert!(rich_ok.contains("Rich"));
    assert!(rich_ok.contains("电影"));
    {
        let raw = last_rich_raw.lock();
        assert!(raw.contains("name=\"poster\"; filename=\"poster.jpg\""));
        assert!(raw.contains("attach://poster"));
    }

    // Rich HTML failure (404) falls back to sendPhoto with cached backdrop.
    tg.emby_poster_style = "backdrop".into();
    rich_status.store(404, Ordering::SeqCst);
    let photo_fallback = dispatcher
        .send_telegram_studio_test(
            &dispatcher.lan_client,
            &tg,
            "emby_event",
            "movie",
            Some("rich_html"),
        )
        .await
        .unwrap();
    assert!(photo_fallback.contains("已降级图文"));
    assert!(last_photo_raw
        .lock()
        .contains("name=\"parse_mode\"\r\n\r\nHTML\r\n"));

    // Rich HTML (404) + sendPhoto (400) falls back to sendMessage.
    tg.emby_poster_style = "poster".into();
    photo_status.store(400, Ordering::SeqCst);
    let msg_fallback = dispatcher
        .send_telegram_studio_test(
            &dispatcher.lan_client,
            &tg,
            "emby_event",
            "episode",
            Some("rich_html"),
        )
        .await
        .unwrap();
    assert!(msg_fallback.contains("已降级普通消息"));
    assert!(msg_fallback.contains("剧集"));
    assert_eq!(last_msg.lock()["parse_mode"], "HTML");

    // Standard modes send sendPhoto when available and fall back to sendMessage on 400.
    tg.emby_poster_style = "backdrop".into();
    photo_status.store(200, Ordering::SeqCst);
    for (mode, expected_pm) in [
        ("html", Some("HTML")),
        ("markdown", Some("MarkdownV2")),
        ("plain", None),
    ] {
        let ok_photo = dispatcher
            .send_telegram_studio_test(
                &dispatcher.lan_client,
                &tg,
                "emby_event",
                "episode",
                Some(mode),
            )
            .await
            .unwrap();
        assert!(ok_photo.contains("普通图文"));
        if let Some(pm) = expected_pm {
            assert!(last_photo_raw
                .lock()
                .contains(&format!("name=\"parse_mode\"\r\n\r\n{}\r\n", pm)));
        } else {
            assert!(!last_photo_raw.lock().contains("name=\"parse_mode\""));
        }
    }

    photo_status.store(400, Ordering::SeqCst);
    let std_msg_fallback = dispatcher
        .send_telegram_studio_test(
            &dispatcher.lan_client,
            &tg,
            "emby_event",
            "episode",
            Some("plain"),
        )
        .await
        .unwrap();
    assert!(std_msg_fallback.contains("普通消息"));
    assert!(last_msg.lock().get("parse_mode").is_none());

    // 401 Unauthorized on sendRichMessage must not cascade to sendPhoto or sendMessage.
    rich_status.store(401, Ordering::SeqCst);
    let photo_before = photo_hits.load(Ordering::SeqCst);
    let msg_before = msg_hits.load(Ordering::SeqCst);
    let err_401 = dispatcher
        .send_telegram_studio_test(
            &dispatcher.lan_client,
            &tg,
            "emby_event",
            "movie",
            Some("rich_html"),
        )
        .await
        .unwrap_err();
    assert!(err_401.to_string().contains("401"));
    assert_eq!(photo_hits.load(Ordering::SeqCst), photo_before);
    assert_eq!(msg_hits.load(Ordering::SeqCst), msg_before);

    srv_handle.abort();
}

#[tokio::test]
async fn test_notifications_boundary_inputs_empty_urls_and_unconfigured_channels() {
    // Boundary inputs for hit_filter_words must return false
    for words in ["", "   ", ";；\n\t  "] {
        assert!(
            !IntegrationDispatcher::hit_filter_words("Any notification text", words),
            "expected empty/delimiter-only filter_words {:?} not to match",
            words
        );
    }
    assert!(!IntegrationDispatcher::hit_filter_words(
        "",
        "Trailer;Sample"
    ));

    let dispatcher = IntegrationDispatcher::new().unwrap();

    // Custom notify with blank URL fails before network call
    let blank_custom = CustomMessageNotifyConfig {
        enabled: true,
        name: "BlankCustom".into(),
        url: "   ".into(),
        ..CustomMessageNotifyConfig::default()
    };
    assert!(dispatcher
        .send_custom_notify(&blank_custom, "Title", "Body")
        .await
        .is_err());

    // Telegram with missing bot_token or chat_id fails before network call
    let missing_token = TelegramChannelConfig {
        enabled: true,
        bot_token: String::new(),
        chat_id: "12345".into(),
        ..TelegramChannelConfig::default()
    };
    assert!(dispatcher
        .send_telegram(&dispatcher.lan_client, &missing_token, "hello")
        .await
        .is_err());

    let missing_chat = TelegramChannelConfig {
        enabled: true,
        bot_token: "TOKEN".into(),
        chat_id: String::new(),
        ..TelegramChannelConfig::default()
    };
    assert!(dispatcher
        .send_telegram(&dispatcher.lan_client, &missing_chat, "hello")
        .await
        .is_err());

    // broadcast_notification with all channels disabled produces no results
    let disabled_cfg = AppConfig::default();
    let results = dispatcher
        .broadcast_notification(
            &disabled_cfg,
            &dispatcher.lan_client,
            "sync_task",
            "Title",
            "Body",
        )
        .await;
    assert!(results.is_empty());
}
