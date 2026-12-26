use super::body::split_utf8_by_bytes;
use super::{
    build_wechat_emby_payload, build_wechat_emby_payload_with_mp, build_wechat_sync_payload,
    WeChatPayload,
};
use crate::integrations::notifications::EmbyMediaNotifyCard;
use crate::models::{SyncExecutionStats, WeChatChannelConfig};

#[test]
fn test_wechat_utf8_byte_chunking_never_splits_multibyte_chars() {
    let s = "中文测试行内容\n".repeat(400);
    let chunks = split_utf8_by_bytes(&s, 300);
    assert!(chunks.len() > 2);
    for c in chunks {
        assert!(c.len() <= 300);
    }
}

#[test]
fn test_wechat_auto_mode_builds_emby_news_and_sync_markdown() {
    let wc = WeChatChannelConfig::default();
    let card = EmbyMediaNotifyCard {
        media_kind: "episode".into(),
        title: "葬送的芙莉莲".into(),
        episode_label: "S01 E09".into(),
        rating: Some(8.9),
        library_name: "动漫番剧".into(),
        public_link: "https://emby.example.com".into(),
        item_id: "100".into(),
        ..Default::default()
    };
    let emby_p = build_wechat_emby_payload(&wc, &card, "plain");
    assert!(matches!(emby_p, WeChatPayload::News { .. }));

    let stats = SyncExecutionStats {
        task_name: "Aniup".into(),
        mode: "RealtimeWebhook".into(),
        duration_ms: 8,
        strm_created: 1,
        ..Default::default()
    };
    let sync_p = build_wechat_sync_payload(&wc, "realtime_strm", &stats, &[], "plain");
    assert!(matches!(sync_p, WeChatPayload::Markdown(_)));
}

#[test]
fn test_wechat_emby_payload_uses_moviepilot_template_for_release_group() {
    let wc = WeChatChannelConfig::default();
    let mp = crate::models::MoviePilotConfig {
        tv_rename_format: "{{title}} ({{year}})/Season {{season}}/{{title}} - {{season_episode}}{% if videoFormat %} - {{videoFormat}}{% endif %}{% if resourceTeam %} [{{resourceTeam}}]{% endif %}{{fileExt}}".into(),
        ..Default::default()
    };
    let card = EmbyMediaNotifyCard {
        media_kind: "episode".into(),
        title: "葬送的芙莉莲".into(),
        episode_label: "S01 E09".into(),
        public_link: "https://emby.example.com".into(),
        item_path:
            "/strm/葬送的芙莉莲 (2023)/Season 1/葬送的芙莉莲 - S01E09 - 1080p [CustomTeam].strm"
                .into(),
        ..Default::default()
    };
    let payload = build_wechat_emby_payload_with_mp(&wc, &card, "plain", Some(&mp));
    match payload {
        WeChatPayload::News { description, .. } => {
            assert!(description.contains("1080p"));
            assert!(description.contains("CustomTeam"));
        }
        _ => panic!("expected News payload"),
    }
}

#[test]
fn test_wechat_emby_payload_honors_suppress_path_spec_fallback() {
    let card = EmbyMediaNotifyCard {
        media_kind: "episode".into(),
        title: "葬送的芙莉莲".into(),
        episode_label: "S01 E01-E02".into(),
        public_link: "https://emby.example.com".into(),
        resolution: "1080p".into(),
        media_source: "WEB-DL".into(),
        release_group: String::new(),
        suppress_path_spec_fallback: true,
        item_path:
            "/strm/葬送的芙莉莲 (2023)/Season 1/葬送的芙莉莲 S01E01 2160p.BDRip.LoliHouse.strm"
                .into(),
        ..Default::default()
    };

    let wc_news = WeChatChannelConfig {
        msg_type: "news".into(),
        ..Default::default()
    };
    match build_wechat_emby_payload(&wc_news, &card, "plain") {
        WeChatPayload::News { description, .. } => {
            assert!(description.contains("1080p"));
            assert!(!description.contains("LoliHouse"));
            assert!(!description.contains("2160p"));
        }
        _ => panic!("expected News payload"),
    }

    let wc_md = WeChatChannelConfig {
        msg_type: "markdown".into(),
        ..Default::default()
    };
    match build_wechat_emby_payload(&wc_md, &card, "plain") {
        WeChatPayload::Markdown(md) => {
            assert!(md.contains("1080p"));
            assert!(!md.contains("LoliHouse"));
            assert!(!md.contains("2160p"));
        }
        _ => panic!("expected Markdown payload"),
    }
}

#[test]
fn test_split_utf8_by_bytes_boundaries_empty_and_tiny_limit() {
    assert_eq!(split_utf8_by_bytes("   \n\t  ", 10), vec![""]);
    assert_eq!(split_utf8_by_bytes("  hello  ", 5), vec!["hello"]);

    // When max_bytes is smaller than a single multibyte char, each char still makes forward progress.
    let tiny = split_utf8_by_bytes("中😀", 1);
    assert_eq!(tiny, vec!["中", "😀"]);

    // Long single line with 4-byte emoji never panics or splits mid-codepoint.
    let emojis = "🎬".repeat(10);
    let emoji_chunks = split_utf8_by_bytes(&emojis, 10);
    assert!(emoji_chunks.len() >= 4);
    assert_eq!(emoji_chunks.concat(), emojis);
    assert!(emoji_chunks.iter().all(|c| c.len() <= 10));
}

#[test]
fn test_build_wechat_body_chunks_for_bot_and_app_variants() {
    use super::body::build_wechat_body_chunks;

    let bot_text = build_wechat_body_chunks(&WeChatPayload::Text("hi".into()), true, "", 0);
    assert_eq!(bot_text.len(), 1);
    assert_eq!(bot_text[0]["msgtype"], "text");
    assert_eq!(bot_text[0]["text"]["content"], "hi");
    assert!(bot_text[0].get("touser").is_none());

    let app_text = build_wechat_body_chunks(&WeChatPayload::Text("hi".into()), false, "@all", 99);
    assert_eq!(app_text[0]["touser"], "@all");
    assert_eq!(app_text[0]["agentid"], 99);

    // Bot markdown uses 3900-byte chunks while app markdown uses 1950-byte chunks.
    let long_md = "a".repeat(2500);
    let bot_md = build_wechat_body_chunks(&WeChatPayload::Markdown(long_md.clone()), true, "", 0);
    let app_md = build_wechat_body_chunks(&WeChatPayload::Markdown(long_md), false, "u1", 1000002);
    assert_eq!(bot_md.len(), 1);
    assert_eq!(app_md.len(), 2);

    // News payload applies default URL fallback, omits blank picurl, and truncates UTF-8 byte lengths.
    let news = WeChatPayload::News {
        title: "中".repeat(60),
        description: "测".repeat(220),
        url: "   ".into(),
        picurl: "   ".into(),
    };
    let bot_news = build_wechat_body_chunks(&news, true, "", 0);
    let article = &bot_news[0]["news"]["articles"][0];
    assert!(article["title"].as_str().unwrap().len() <= 128);
    assert!(article["title"].as_str().unwrap().ends_with("..."));
    assert!(article["description"].as_str().unwrap().len() <= 512);
    assert!(article["description"].as_str().unwrap().ends_with("..."));
    assert_eq!(article["url"], "https://github.com/RingoPipe/strmflow");
    assert!(article.get("picurl").is_none());

    let news_with_pic = WeChatPayload::News {
        title: "Title".into(),
        description: "Desc".into(),
        url: " https://example.com/item ".into(),
        picurl: " https://example.com/pic.jpg ".into(),
    };
    let app_news = build_wechat_body_chunks(&news_with_pic, false, "alice", 7);
    assert_eq!(app_news[0]["touser"], "alice");
    assert_eq!(app_news[0]["agentid"], 7);
    assert_eq!(
        app_news[0]["news"]["articles"][0]["url"],
        "https://example.com/item"
    );
    assert_eq!(
        app_news[0]["news"]["articles"][0]["picurl"],
        "https://example.com/pic.jpg"
    );
}

#[test]
fn test_wechat_generic_sync_and_emby_format_variants() {
    use super::build_wechat_generic_payload;
    use crate::models::DownstreamChangeEvent;

    let text_wc = WeChatChannelConfig {
        msg_type: "  TEXT  ".into(),
        ..Default::default()
    };
    assert!(matches!(
        build_wechat_generic_payload(&text_wc, "alert", "T", "Body", "plain-generic"),
        WeChatPayload::Text(s) if s == "plain-generic"
    ));

    let news_wc = WeChatChannelConfig {
        msg_type: "news".into(),
        default_link_url: "https://example.com/default".into(),
        default_pic_url: "https://example.com/cover.png".into(),
        ..Default::default()
    };
    match build_wechat_generic_payload(&news_wc, "circuit_breaker", "Breaker", "Opened", "p") {
        WeChatPayload::News {
            title,
            description,
            url,
            picurl,
        } => {
            assert!(title.starts_with("🚨"));
            assert_eq!(description, "Opened");
            assert_eq!(url, "https://example.com/default");
            assert_eq!(picurl, "https://example.com/cover.png");
        }
        _ => panic!("expected News payload"),
    }

    let auto_wc = WeChatChannelConfig::default();
    match build_wechat_generic_payload(&auto_wc, "circuit_breaker", "Breaker", "L1\nL2", "p") {
        WeChatPayload::Markdown(md) => {
            assert!(md.contains("color=\"warning\""));
            assert!(md.contains("> L1\n> L2"));
        }
        _ => panic!("expected Markdown payload"),
    }

    let stats = SyncExecutionStats {
        task_name: "Movies".into(),
        mode: "FullSync".into(),
        duration_ms: 1200,
        strm_created: 2,
        ..Default::default()
    };
    assert!(matches!(
        build_wechat_sync_payload(&text_wc, "full_sync", &stats, &[], "plain-sync"),
        WeChatPayload::Text(s) if s == "plain-sync"
    ));
    match build_wechat_sync_payload(&news_wc, "full_sync", &stats, &[], "plain-sync") {
        WeChatPayload::News { title, .. } => assert!(title.contains("📦 同步完成")),
        _ => panic!("expected News sync payload"),
    }

    let events = vec![
        DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "episode".into(),
            is_dir: false,
            cloud_rel_path: "Anime/Show/E01.mkv".into(),
            local_path: r"C:\strm\Anime\Show\E01.strm".into(),
            file_size: 100,
        },
        DownstreamChangeEvent {
            action: "delete".into(),
            media_kind: "episode".into(),
            is_dir: false,
            cloud_rel_path: "Anime/Show/E02.mkv".into(),
            local_path: "/strm/Anime/Show/E02.strm".into(),
            file_size: 100,
        },
        DownstreamChangeEvent {
            action: "update".into(),
            media_kind: "episode".into(),
            is_dir: false,
            cloud_rel_path: "Anime/Show/E03.mkv".into(),
            local_path: "/strm/Anime/Show/E03.strm".into(),
            file_size: 100,
        },
    ];
    match build_wechat_sync_payload(&auto_wc, "full_sync", &stats, &events, "plain") {
        WeChatPayload::Markdown(md) => {
            assert!(md.contains("`E01.strm`"));
            assert!(md.contains("color=\"warning\">-</font> `E02.strm`"));
            assert!(md.contains("`E03.strm`"));
        }
        _ => panic!("expected Markdown sync payload"),
    }

    // Emby auto mode falls back to Markdown when neither link nor default_pic_url is present.
    let minimal_card = EmbyMediaNotifyCard {
        media_kind: "movie".into(),
        title: "Inception".into(),
        timestamp: "2026-01-01 12:00:00".into(),
        language: "English".into(),
        overview: "Dream heist".into(),
        ..Default::default()
    };
    match build_wechat_emby_payload(&auto_wc, &minimal_card, "plain-emby") {
        WeChatPayload::Markdown(md) => {
            assert!(md.contains("分类：**电影**"));
            assert!(md.contains("语言：English"));
            assert!(md.contains("2026-01-01 12:00:00"));
        }
        _ => panic!("expected Markdown fallback when no link or pic"),
    }

    // Link resolution: TMDB movie link and existing #!/item public_link passthrough.
    let tmdb_card = EmbyMediaNotifyCard {
        media_kind: "movie".into(),
        title: "Dune".into(),
        tmdb_id: "438631".into(),
        ..Default::default()
    };
    match build_wechat_emby_payload(&auto_wc, &tmdb_card, "plain") {
        WeChatPayload::News { url, .. } => {
            assert_eq!(url, "https://www.themoviedb.org/movie/438631");
        }
        _ => panic!("expected News payload with TMDB link"),
    }

    let deep_link_card = EmbyMediaNotifyCard {
        media_kind: "episode".into(),
        title: "Show".into(),
        public_link: "https://emby.example.com/web/index.html#!/item?id=555".into(),
        series_id: "999".into(),
        ..Default::default()
    };
    match build_wechat_emby_payload(&auto_wc, &deep_link_card, "plain") {
        WeChatPayload::News { url, .. } => {
            assert_eq!(url, "https://emby.example.com/web/index.html#!/item?id=555");
        }
        _ => panic!("expected News payload preserving existing #!/item link"),
    }

    assert!(matches!(
        build_wechat_emby_payload(&text_wc, &tmdb_card, "plain-emby"),
        WeChatPayload::Text(s) if s == "plain-emby"
    ));
}

#[tokio::test]
async fn test_wechat_webhook_bot_validation_retries_and_errors() {
    use super::super::http::RetryPolicy;
    use super::super::IntegrationDispatcher;
    use super::send_wechat_payload_with_policy;
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use axum::{routing::post, Json, Router};
    use serde_json::{json, Value};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    let retry_hits = Arc::new(AtomicUsize::new(0));
    let app = Router::new().route(
        "/cgi-bin/webhook/send",
        post({
            let retry_hits = Arc::clone(&retry_hits);
            move |axum::extract::Query(q): axum::extract::Query<
                std::collections::HashMap<String, String>,
            >,
                  Json(_body): Json<Value>| async move {
                match q.get("key").map(String::as_str).unwrap_or_default() {
                    "flaky" => {
                        let n = retry_hits.fetch_add(1, Ordering::SeqCst) + 1;
                        if n == 1 {
                            StatusCode::BAD_GATEWAY.into_response()
                        } else if n == 2 {
                            (StatusCode::OK, Json(json!({ "errcode": 45009 }))).into_response()
                        } else {
                            (StatusCode::OK, Json(json!({ "errcode": 0 }))).into_response()
                        }
                    }
                    "bad-json" => (StatusCode::OK, "not-json").into_response(),
                    "http-400" => (StatusCode::BAD_REQUEST, "bad req").into_response(),
                    _ => (StatusCode::OK, Json(json!({ "errcode": 93000 }))).into_response(),
                }
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let fast_policy = RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::from_millis(5),
        max_delay: Duration::from_millis(20),
        max_retry_after: Duration::from_millis(50),
    };

    let mut wc = WeChatChannelConfig {
        mode: "webhook_bot".into(),
        proxy_url: format!("http://{}", addr),
        bot_webhook_key: "   ".into(),
        ..Default::default()
    };
    let payload = WeChatPayload::Text("hello".into());
    assert!(
        send_wechat_payload_with_policy(&dispatcher, &wc, &payload, fast_policy)
            .await
            .unwrap_err()
            .to_string()
            .contains("Webhook Key")
    );

    wc.bot_webhook_key = "flaky".into();
    let ok = send_wechat_payload_with_policy(&dispatcher, &wc, &payload, fast_policy)
        .await
        .expect("flaky webhook must recover after 502 and errcode 45009");
    assert!(ok.contains("推送成功"));
    assert_eq!(retry_hits.load(Ordering::SeqCst), 3);

    wc.bot_webhook_key = "bad-json".into();
    assert!(
        send_wechat_payload_with_policy(&dispatcher, &wc, &payload, fast_policy)
            .await
            .unwrap_err()
            .to_string()
            .contains("无效响应")
    );

    wc.bot_webhook_key = "http-400".into();
    assert!(
        send_wechat_payload_with_policy(&dispatcher, &wc, &payload, fast_policy)
            .await
            .unwrap_err()
            .to_string()
            .contains("HTTP 400")
    );

    wc.bot_webhook_key = "err-93000".into();
    assert!(
        send_wechat_payload_with_policy(&dispatcher, &wc, &payload, fast_policy)
            .await
            .unwrap_err()
            .to_string()
            .contains("93000")
    );

    server.abort();
}

#[tokio::test]
async fn test_wechat_app_mode_defaults_token_refresh_and_error_paths() {
    use super::super::http::RetryPolicy;
    use super::super::IntegrationDispatcher;
    use super::send_wechat_payload_with_policy;
    use axum::extract::Query;
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use axum::{routing::get, routing::post, Json, Router};
    use serde_json::{json, Value};
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    let token_calls = Arc::new(AtomicUsize::new(0));
    let send_calls = Arc::new(AtomicUsize::new(0));
    let last_payload = Arc::new(parking_lot::Mutex::new(Value::Null));

    let app = Router::new()
        .route(
            "/cgi-bin/gettoken",
            get({
                let token_calls = Arc::clone(&token_calls);
                move |Query(q): Query<HashMap<String, String>>| async move {
                    let n = token_calls.fetch_add(1, Ordering::SeqCst) + 1;
                    if q.get("corpid").map(String::as_str) == Some("rate-token") && n == 1 {
                        return (StatusCode::OK, Json(json!({ "errcode": 45009 }))).into_response();
                    }
                    (
                        StatusCode::OK,
                        Json(json!({
                            "errcode": 0,
                            "access_token": format!("tok-{}", n),
                            "expires_in": 7200
                        })),
                    )
                        .into_response()
                }
            }),
        )
        .route(
            "/cgi-bin/message/send",
            post({
                let send_calls = Arc::clone(&send_calls);
                let last_payload = Arc::clone(&last_payload);
                move |Query(q): Query<HashMap<String, String>>, Json(body): Json<Value>| async move {
                    *last_payload.lock() = body.clone();
                    let n = send_calls.fetch_add(1, Ordering::SeqCst) + 1;
                    let text = body["text"]["content"].as_str().unwrap_or_default();
                    match text {
                        "expire-once" => {
                            if q.get("access_token").map(String::as_str) == Some("tok-1") {
                                (StatusCode::OK, Json(json!({ "errcode": 42001 }))).into_response()
                            } else {
                                (StatusCode::OK, Json(json!({ "errcode": 0 }))).into_response()
                            }
                        }
                        "expire-forever" => {
                            (StatusCode::OK, Json(json!({ "errcode": 40014 }))).into_response()
                        }
                        "rate-once" => {
                            if n == 1 {
                                (StatusCode::OK, Json(json!({ "errcode": 45033 }))).into_response()
                            } else {
                                (StatusCode::OK, Json(json!({ "errcode": 0 }))).into_response()
                            }
                        }
                        "bad-json" => (StatusCode::OK, "invalid-json").into_response(),
                        "http-400" => (StatusCode::BAD_REQUEST, "bad").into_response(),
                        _ => (StatusCode::OK, Json(json!({ "errcode": 0 }))).into_response(),
                    }
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let dispatcher = IntegrationDispatcher::new().unwrap();
    let fast_policy = RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::from_millis(5),
        max_delay: Duration::from_millis(20),
        max_retry_after: Duration::from_millis(50),
    };

    let missing_creds = WeChatChannelConfig {
        mode: "app".into(),
        proxy_url: format!("http://{}", addr),
        corpid: " ".into(),
        appsecret: "sec".into(),
        ..Default::default()
    };
    assert!(send_wechat_payload_with_policy(
        &dispatcher,
        &missing_creds,
        &WeChatPayload::Text("hi".into()),
        fast_policy,
    )
    .await
    .unwrap_err()
    .to_string()
    .contains("CorpID"));

    // Blank agentid/touser must default to 1000002 and @all; 42001 refreshes token once.
    let wc = WeChatChannelConfig {
        mode: "app".into(),
        proxy_url: format!("http://{}", addr),
        corpid: "corp-refresh".into(),
        appsecret: "sec-refresh".into(),
        agentid: "not-a-number".into(),
        touser: "   ".into(),
        ..Default::default()
    };
    let ok = send_wechat_payload_with_policy(
        &dispatcher,
        &wc,
        &WeChatPayload::Text("expire-once".into()),
        fast_policy,
    )
    .await
    .expect("expired token must refresh once and succeed");
    assert!(ok.contains("推送成功"));
    assert_eq!(last_payload.lock()["agentid"], 1000002);
    assert_eq!(last_payload.lock()["touser"], "@all");
    assert_eq!(token_calls.load(Ordering::SeqCst), 2);

    // Persistent 40014 must stop after a single refresh rather than looping forever.
    let err_loop = send_wechat_payload_with_policy(
        &dispatcher,
        &wc,
        &WeChatPayload::Text("expire-forever".into()),
        fast_policy,
    )
    .await
    .unwrap_err();
    assert!(err_loop.to_string().contains("40014"));

    // Rate-limited token fetch + rate-limited message send both retry and recover.
    token_calls.store(0, Ordering::SeqCst);
    send_calls.store(0, Ordering::SeqCst);
    let rate_wc = WeChatChannelConfig {
        mode: "app".into(),
        proxy_url: format!("http://{}", addr),
        corpid: "rate-token".into(),
        appsecret: "sec-rate".into(),
        ..Default::default()
    };
    assert!(send_wechat_payload_with_policy(
        &dispatcher,
        &rate_wc,
        &WeChatPayload::Text("rate-once".into()),
        fast_policy,
    )
    .await
    .is_ok());

    assert!(send_wechat_payload_with_policy(
        &dispatcher,
        &rate_wc,
        &WeChatPayload::Text("bad-json".into()),
        fast_policy,
    )
    .await
    .unwrap_err()
    .to_string()
    .contains("HTTP 200"));

    assert!(send_wechat_payload_with_policy(
        &dispatcher,
        &rate_wc,
        &WeChatPayload::Text("http-400".into()),
        fast_policy,
    )
    .await
    .unwrap_err()
    .to_string()
    .contains("HTTP 400"));

    server.abort();
}
