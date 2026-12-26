use super::error::{classify_telegram_http_failure, parse_retry_after_secs};
use super::message::split_telegram_plain_chunks;
use super::rich_document::{build_rich_message_json, build_rich_message_multipart};
use super::{
    resolve_target_for_category, resolve_telegram_api_base, ResolvedTelegramTarget,
    TelegramRichDocumentPayload, TelegramSendError, DEFAULT_TELEGRAM_API_BASE,
};
use crate::integrations::telegram_fmt::TELEGRAM_RICH_SAFE_CHARS;
use crate::integrations::IntegrationDispatcher;
use crate::models::{TelegramChannelConfig, TelegramTopicRouting};
use reqwest::StatusCode;
use serde_json::json;

#[test]
fn test_resolve_target_for_category_thread_inheritance_rules() {
    let mut tg = TelegramChannelConfig {
        chat_id: "-100100".to_string(),
        message_thread_id: Some(42),
        ..Default::default()
    };

    let unrouted = resolve_target_for_category(&tg, "sync_task");
    assert_eq!(unrouted.chat_id, "-100100");
    assert_eq!(unrouted.message_thread_id, Some(42));

    tg.category_routes.insert(
        "same_chat".to_string(),
        TelegramTopicRouting {
            chat_id: " -100100 ".to_string(),
            message_thread_id: None,
            disable_notification: Some(true),
        },
    );
    let same_chat = resolve_target_for_category(&tg, "same_chat");
    assert_eq!(same_chat.chat_id, "-100100");
    assert_eq!(same_chat.message_thread_id, Some(42));
    assert!(same_chat.disable_notification);

    tg.category_routes.insert(
        "empty_chat".to_string(),
        TelegramTopicRouting {
            chat_id: String::new(),
            message_thread_id: None,
            disable_notification: None,
        },
    );
    let empty_chat = resolve_target_for_category(&tg, "empty_chat");
    assert_eq!(empty_chat.chat_id, "-100100");
    assert_eq!(empty_chat.message_thread_id, Some(42));

    tg.category_routes.insert(
        "emby_event".to_string(),
        TelegramTopicRouting {
            chat_id: "-100999".to_string(),
            message_thread_id: None,
            disable_notification: None,
        },
    );
    let overridden_without_thread = resolve_target_for_category(&tg, "emby_event");
    assert_eq!(overridden_without_thread.chat_id, "-100999");
    assert_eq!(overridden_without_thread.message_thread_id, None);

    tg.category_routes.insert(
        "circuit_breaker".to_string(),
        TelegramTopicRouting {
            chat_id: "-100999".to_string(),
            message_thread_id: Some(99),
            disable_notification: None,
        },
    );
    let overridden_with_thread = resolve_target_for_category(&tg, "circuit_breaker");
    assert_eq!(overridden_with_thread.chat_id, "-100999");
    assert_eq!(overridden_with_thread.message_thread_id, Some(99));
}

#[test]
fn test_parse_retry_after_secs_clamping_and_fallback() {
    let mut headers = reqwest::header::HeaderMap::new();
    assert_eq!(parse_retry_after_secs(&headers, ""), 3);
    assert_eq!(parse_retry_after_secs(&headers, "not-json"), 3);

    headers.insert(
        reqwest::header::RETRY_AFTER,
        reqwest::header::HeaderValue::from_static("0"),
    );
    assert_eq!(parse_retry_after_secs(&headers, ""), 1);

    headers.insert(
        reqwest::header::RETRY_AFTER,
        reqwest::header::HeaderValue::from_static("12"),
    );
    assert_eq!(
        parse_retry_after_secs(&headers, r#"{"parameters":{"retry_after":45}}"#),
        12
    );

    headers.insert(
        reqwest::header::RETRY_AFTER,
        reqwest::header::HeaderValue::from_static("999"),
    );
    assert_eq!(parse_retry_after_secs(&headers, ""), 60);

    headers.insert(
        reqwest::header::RETRY_AFTER,
        reqwest::header::HeaderValue::from_static("invalid"),
    );
    assert_eq!(
        parse_retry_after_secs(&headers, r#"{"parameters":{"retry_after":0}}"#),
        1
    );
    assert_eq!(
        parse_retry_after_secs(&headers, r#"{"parameters":{"retry_after":25}}"#),
        25
    );
    assert_eq!(
        parse_retry_after_secs(&headers, r#"{"parameters":{"retry_after":180}}"#),
        60
    );
    assert_eq!(parse_retry_after_secs(&headers, r#"{"parameters":{}}"#), 3);
}

#[test]
fn test_classify_telegram_http_failure_variants_and_redaction() {
    let mut headers = reqwest::header::HeaderMap::new();

    let err_entities = classify_telegram_http_failure(
        StatusCode::BAD_REQUEST,
        &headers,
        r#"{"ok":false,"description":"Bad Request: can't parse entities for SECRET_TOK"}"#,
        "SECRET_TOK",
    );
    assert!(matches!(
        err_entities,
        TelegramSendError::EntityParseFailed(_)
    ));
    assert!(err_entities.allows_format_fallback());
    let msg = err_entities.into_anyhow().to_string();
    assert!(!msg.contains("SECRET_TOK"));
    assert!(msg.contains("***"));

    let err_tag = classify_telegram_http_failure(
        StatusCode::BAD_REQUEST,
        &headers,
        r#"{"ok":false,"description":"Bad Request: Unsupported start tag \"div\""}"#,
        "SECRET_TOK",
    );
    assert!(matches!(err_tag, TelegramSendError::EntityParseFailed(_)));
    assert!(err_tag.allows_format_fallback());

    let err_401 = classify_telegram_http_failure(
        StatusCode::UNAUTHORIZED,
        &headers,
        r#"{"ok":false,"description":"Unauthorized SECRET_TOK"}"#,
        "SECRET_TOK",
    );
    assert!(matches!(err_401, TelegramSendError::ClientError(401, _)));
    assert!(!err_401.allows_format_fallback());
    assert!(!err_401.into_anyhow().to_string().contains("SECRET_TOK"));

    headers.insert(
        reqwest::header::RETRY_AFTER,
        reqwest::header::HeaderValue::from_static("120"),
    );
    let err_429 = classify_telegram_http_failure(
        StatusCode::TOO_MANY_REQUESTS,
        &headers,
        r#"{"ok":false,"description":"Too Many Requests"}"#,
        "SECRET_TOK",
    );
    assert!(matches!(
        err_429,
        TelegramSendError::RateLimited {
            retry_after_secs: 60,
            ..
        }
    ));
    assert!(!err_429.allows_format_fallback());

    let err_502 = classify_telegram_http_failure(
        StatusCode::BAD_GATEWAY,
        &headers,
        "Bad Gateway SECRET_TOK",
        "SECRET_TOK",
    );
    assert!(matches!(err_502, TelegramSendError::Transient(_)));
    assert!(!err_502.allows_format_fallback());
    assert!(!err_502.into_anyhow().to_string().contains("SECRET_TOK"));
}

#[test]
fn test_build_rich_message_json_truncation_and_inline_photo() {
    let short_html = build_rich_message_json(&TelegramRichDocumentPayload {
        is_markdown: false,
        content: "<p><b>Hello</b></p>",
        reply_markup: None,
        inline_photo: None,
    });
    assert_eq!(short_html["html"], "<p><b>Hello</b></p>");
    assert!(short_html.get("media").is_none());

    let photo = [0xFFu8, 0xD8, 0xFF, 0xE0];
    let short_md = build_rich_message_json(&TelegramRichDocumentPayload {
        is_markdown: true,
        content: "*Hello*",
        reply_markup: None,
        inline_photo: Some((&photo, "image/jpeg")),
    });
    assert_eq!(short_md["markdown"], "*Hello*");
    assert_eq!(short_md["media"][0]["id"], "poster");
    assert_eq!(short_md["media"][0]["media"]["type"], "photo");
    assert_eq!(short_md["media"][0]["media"]["media"], "attach://poster");

    let long_html_src = "<p>item line 0123456789</p>\n".repeat(1500);
    assert!(long_html_src.chars().count() > TELEGRAM_RICH_SAFE_CHARS);
    let long_html = build_rich_message_json(&TelegramRichDocumentPayload {
        is_markdown: false,
        content: &long_html_src,
        reply_markup: None,
        inline_photo: None,
    });
    let truncated_html = long_html["html"].as_str().expect("html field");
    assert!(!truncated_html.is_empty());
    assert!(truncated_html.chars().count() <= TELEGRAM_RICH_SAFE_CHARS);

    let long_md_src = "markdown line 0123456789\n".repeat(1500);
    assert!(long_md_src.chars().count() > TELEGRAM_RICH_SAFE_CHARS);
    let long_md = build_rich_message_json(&TelegramRichDocumentPayload {
        is_markdown: true,
        content: &long_md_src,
        reply_markup: None,
        inline_photo: None,
    });
    let truncated_md = long_md["markdown"].as_str().expect("markdown field");
    assert!(!truncated_md.is_empty());
    assert!(truncated_md.chars().count() <= TELEGRAM_RICH_SAFE_CHARS);
}

#[test]
fn test_build_rich_message_multipart_fields_and_extensions() {
    let target = ResolvedTelegramTarget {
        chat_id: "-100555".to_string(),
        message_thread_id: Some(77),
        disable_notification: true,
        protect_content: true,
    };
    let markup = json!({
        "inline_keyboard": [[{"text": "Open", "url": "https://example.com"}]]
    });
    let photo_bytes = [0x89u8, b'P', b'N', b'G', 0x0D, 0x0A];
    let body = build_rich_message_multipart(
        "TESTBOUNDARY",
        &target,
        r#"{"html":"<p>Hi</p>"}"#,
        Some(&markup),
        &photo_bytes,
        "image/png",
    );
    let body_lossy = String::from_utf8_lossy(&body);
    assert!(body_lossy.contains("--TESTBOUNDARY\r\n"));
    assert!(body_lossy.contains("name=\"chat_id\"\r\n\r\n-100555\r\n"));
    assert!(body_lossy.contains("name=\"rich_message\"\r\n\r\n{\"html\":\"<p>Hi</p>\"}\r\n"));
    assert!(body_lossy.contains("name=\"message_thread_id\"\r\n\r\n77\r\n"));
    assert!(body_lossy.contains("name=\"disable_notification\"\r\n\r\ntrue\r\n"));
    assert!(body_lossy.contains("name=\"protect_content\"\r\n\r\ntrue\r\n"));
    assert!(body_lossy.contains("name=\"reply_markup\"\r\n\r\n"));
    assert!(body_lossy.contains("https://example.com"));
    assert!(body_lossy
        .contains("Content-Disposition: form-data; name=\"poster\"; filename=\"poster.png\"\r\n"));
    assert!(body_lossy.contains("Content-Type: image/png\r\n\r\n"));
    assert!(body_lossy.ends_with("--TESTBOUNDARY--\r\n"));
    assert!(body.windows(photo_bytes.len()).any(|w| w == photo_bytes));

    for (ctype, expected_name) in [
        ("image/webp", "filename=\"poster.webp\""),
        ("image/gif", "filename=\"poster.gif\""),
        ("image/jpeg", "filename=\"poster.jpg\""),
    ] {
        let mp = build_rich_message_multipart(
            "B2",
            &target,
            r#"{"html":"<p>x</p>"}"#,
            None,
            b"IMG",
            ctype,
        );
        let s = String::from_utf8_lossy(&mp);
        assert!(
            s.contains(expected_name),
            "expected {} for {}",
            expected_name,
            ctype
        );
    }
}

#[test]
fn test_split_telegram_plain_chunks_boundaries_and_utf8() {
    assert_eq!(split_telegram_plain_chunks("   \n ", 10, 10), vec![""]);
    assert_eq!(
        split_telegram_plain_chunks("  hello world  ", 20, 10),
        vec!["hello world"]
    );

    let with_nl = "line1234\nline5678\nline9012";
    let nl_chunks = split_telegram_plain_chunks(with_nl, 12, 12);
    assert_eq!(nl_chunks, vec!["line1234", "line5678", "line9012"]);

    let utf8 = "中".repeat(15);
    let utf8_chunks = split_telegram_plain_chunks(&utf8, 4, 6);
    assert_eq!(
        utf8_chunks,
        vec!["中".repeat(4), "中".repeat(6), "中".repeat(5)]
    );
}

#[test]
fn test_resolve_telegram_api_base_defaults_and_rejects_query_or_fragment() {
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let mut tg = TelegramChannelConfig::default();

    assert_eq!(
        resolve_telegram_api_base(&dispatcher, &tg).unwrap(),
        DEFAULT_TELEGRAM_API_BASE
    );

    tg.api_base_url = "https://tg-proxy.example.com/custom/".to_string();
    assert_eq!(
        resolve_telegram_api_base(&dispatcher, &tg).unwrap(),
        "https://tg-proxy.example.com/custom"
    );

    tg.api_base_url = "https://tg-proxy.example.com?token=leak".to_string();
    assert!(resolve_telegram_api_base(&dispatcher, &tg).is_err());

    tg.api_base_url = "https://tg-proxy.example.com#frag".to_string();
    assert!(resolve_telegram_api_base(&dispatcher, &tg).is_err());

    tg.api_base_url = "not-a-valid-url".to_string();
    assert!(resolve_telegram_api_base(&dispatcher, &tg).is_err());
}

#[test]
fn test_error_fallback_rules_redaction_and_into_anyhow_messages() {
    use super::error::redact_bot_token;

    assert_eq!(redact_bot_token("token=abc", ""), "token=abc");
    assert_eq!(redact_bot_token("token=abc", "   "), "token=abc");
    assert_eq!(
        redact_bot_token("bot123:xyz/send", "123:xyz"),
        "bot***/send"
    );

    let client_400 = TelegramSendError::ClientError(400, "bad req".to_string());
    assert!(client_400.allows_format_fallback());
    assert!(client_400.into_anyhow().to_string().contains("HTTP 400"));

    let client_403 = TelegramSendError::ClientError(403, "forbidden".to_string());
    assert!(!client_403.allows_format_fallback());

    let client_429 = TelegramSendError::ClientError(429, "limit".to_string());
    assert!(!client_429.allows_format_fallback());

    let rate_limited = TelegramSendError::RateLimited {
        retry_after_secs: 7,
        detail: "slow down".to_string(),
    };
    let rl_msg = rate_limited.into_anyhow().to_string();
    assert!(rl_msg.contains("7s"));
    assert!(rl_msg.contains("slow down"));

    let partial = TelegramSendError::PartialDelivery("chunk 2 failed".to_string());
    assert!(!partial.allows_format_fallback());
    assert_eq!(partial.into_anyhow().to_string(), "chunk 2 failed");
}

#[test]
fn test_build_telegram_photo_multipart_fields_and_extensions() {
    use super::photo::build_telegram_photo_multipart;
    use super::TelegramPhotoPayload;

    let target = ResolvedTelegramTarget {
        chat_id: "-100777".to_string(),
        message_thread_id: Some(12),
        disable_notification: true,
        protect_content: true,
    };
    let markup = json!({
        "inline_keyboard": [[{"text": "Watch", "url": "https://emby.example.com"}]]
    });
    let payload = TelegramPhotoPayload {
        caption: "<b>Title</b>",
        parse_mode: Some("HTML"),
        reply_markup: Some(&markup),
        photo_bytes: b"PNG_BYTES",
        photo_content_type: "image/png",
    };

    let body = build_telegram_photo_multipart("PHOTO_BOUNDARY", &target, &payload);
    let lossy = String::from_utf8_lossy(&body);
    assert!(lossy.contains("--PHOTO_BOUNDARY\r\n"));
    assert!(lossy.contains("name=\"chat_id\"\r\n\r\n-100777\r\n"));
    assert!(lossy.contains("name=\"caption\"\r\n\r\n<b>Title</b>\r\n"));
    assert!(lossy.contains("name=\"parse_mode\"\r\n\r\nHTML\r\n"));
    assert!(lossy.contains("name=\"message_thread_id\"\r\n\r\n12\r\n"));
    assert!(lossy.contains("name=\"disable_notification\"\r\n\r\ntrue\r\n"));
    assert!(lossy.contains("name=\"protect_content\"\r\n\r\ntrue\r\n"));
    assert!(lossy.contains("name=\"reply_markup\"\r\n\r\n"));
    assert!(lossy.contains("filename=\"poster.png\""));
    assert!(lossy.contains("Content-Type: image/png\r\n\r\n"));
    assert!(lossy.ends_with("--PHOTO_BOUNDARY--\r\n"));

    let unknown_ext = TelegramPhotoPayload {
        caption: "plain",
        parse_mode: None,
        reply_markup: None,
        photo_bytes: b"RAW",
        photo_content_type: "application/octet-stream",
    };
    let body2 = build_telegram_photo_multipart("B", &target, &unknown_ext);
    let lossy2 = String::from_utf8_lossy(&body2);
    assert!(lossy2.contains("filename=\"poster.jpg\""));
    assert!(!lossy2.contains("name=\"parse_mode\""));
    assert!(!lossy2.contains("name=\"reply_markup\""));
}

#[tokio::test]
async fn test_send_telegram_rich_message_entity_fallback_ok_false_and_chunks() {
    use super::send_telegram_rich_message;
    use axum::{
        extract::Request, http::StatusCode, response::IntoResponse, routing::post, Json, Router,
    };
    use parking_lot::Mutex;
    use std::sync::Arc;

    let captured = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
    let mode = Arc::new(Mutex::new("entity_fallback".to_string()));

    let captured_srv = Arc::clone(&captured);
    let mode_srv = Arc::clone(&mode);
    let app = Router::new().route(
        "/botTEST_TOK/sendMessage",
        post(move |req: Request| {
            let captured = Arc::clone(&captured_srv);
            let mode = Arc::clone(&mode_srv);
            async move {
                let bytes = axum::body::to_bytes(req.into_body(), 1024 * 1024)
                    .await
                    .unwrap_or_default();
                let val: serde_json::Value =
                    serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
                let has_parse_mode = val.get("parse_mode").is_some();
                captured.lock().push(val);

                match mode.lock().as_str() {
                    "entity_fallback" if has_parse_mode => (
                        StatusCode::OK,
                        Json(json!({
                            "ok": false,
                            "error_code": 400,
                            "description": "Bad Request: can't parse entities: TEST_TOK"
                        })),
                    )
                        .into_response(),
                    "ok_false_no_code" => (
                        StatusCode::OK,
                        Json(json!({
                            "ok": false,
                            "description": "unexpected failure TEST_TOK"
                        })),
                    )
                        .into_response(),
                    _ => (StatusCode::OK, Json(json!({ "ok": true }))).into_response(),
                }
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut dispatcher = IntegrationDispatcher::new().unwrap();
    dispatcher.telegram_api_base = Some(format!("http://{}", addr));
    let mut tg = TelegramChannelConfig {
        bot_token: "TEST_TOK".to_string(),
        chat_id: String::new(),
        ..Default::default()
    };

    // Empty chat_id fails before making any HTTP request.
    let err_empty = send_telegram_rich_message(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "sync_task",
        "hello",
        Some("HTML"),
        None,
    )
    .await
    .unwrap_err();
    assert!(err_empty.to_string().contains("Chat ID"));
    assert!(captured.lock().is_empty());

    // HTTP 200 with ok=false and entity parse error triggers single plain-text fallback.
    tg.chat_id = "-100123".to_string();
    let ok_msg = send_telegram_rich_message(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "sync_task",
        "<b>Hello</b> <i>World</i>",
        Some("HTML"),
        None,
    )
    .await
    .expect("entity fallback should succeed");
    assert!(ok_msg.contains("推送成功"));
    {
        let reqs = captured.lock();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0]["parse_mode"], "HTML");
        assert!(reqs[1].get("parse_mode").is_none());
        assert_eq!(reqs[1]["text"], "Hello World");
    }

    // HTTP 200 with ok=false and missing error_code defaults to HTTP 400 and redacts token.
    captured.lock().clear();
    *mode.lock() = "ok_false_no_code".to_string();
    let err_ok_false = send_telegram_rich_message(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "sync_task",
        "plain",
        None,
        None,
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(err_ok_false.contains("HTTP 400"));
    assert!(!err_ok_false.contains("TEST_TOK"));

    // Multi-chunk message attaches reply_markup only on the last chunk.
    captured.lock().clear();
    *mode.lock() = "ok".to_string();
    let long_plain = "a".repeat(5000);
    let markup = json!({ "inline_keyboard": [[{"text": "OK", "url": "https://example.com"}]] });
    send_telegram_rich_message(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "sync_task",
        &long_plain,
        None,
        Some(&markup),
    )
    .await
    .expect("multi-chunk send should succeed");
    {
        let reqs = captured.lock();
        assert!(reqs.len() >= 2);
        assert!(reqs[0].get("reply_markup").is_none());
        assert_eq!(reqs.last().unwrap()["reply_markup"], markup);
    }

    handle.abort();
}

#[tokio::test]
async fn test_send_telegram_rich_photo_overflow_partial_delivery_and_fallback() {
    use super::{send_telegram_rich_photo, TelegramPhotoPayload};
    use axum::{
        extract::Request, http::StatusCode, response::IntoResponse, routing::post, Json, Router,
    };
    use parking_lot::Mutex;
    use std::sync::Arc;

    let photo_bodies = Arc::new(Mutex::new(Vec::<String>::new()));
    let msg_bodies = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
    let fail_msg = Arc::new(Mutex::new(false));
    let fail_first_photo_entity = Arc::new(Mutex::new(false));

    let photo_bodies_srv = Arc::clone(&photo_bodies);
    let fail_entity_srv = Arc::clone(&fail_first_photo_entity);
    let msg_bodies_srv = Arc::clone(&msg_bodies);
    let fail_msg_srv = Arc::clone(&fail_msg);

    let app = Router::new()
        .route(
            "/botPHOTO_TOK/sendPhoto",
            post(move |req: Request| {
                let bodies = Arc::clone(&photo_bodies_srv);
                let fail_entity = Arc::clone(&fail_entity_srv);
                async move {
                    let raw = axum::body::to_bytes(req.into_body(), 1024 * 1024)
                        .await
                        .unwrap_or_default();
                    let text = String::from_utf8_lossy(&raw).to_string();
                    let has_parse = text.contains("name=\"parse_mode\"");
                    bodies.lock().push(text);
                    if *fail_entity.lock() && has_parse {
                        return (
                            StatusCode::BAD_REQUEST,
                            Json(json!({
                                "ok": false,
                                "description": "Bad Request: can't parse entities"
                            })),
                        )
                            .into_response();
                    }
                    (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
                }
            }),
        )
        .route(
            "/botPHOTO_TOK/sendMessage",
            post(move |req: Request| {
                let bodies = Arc::clone(&msg_bodies_srv);
                let fail = Arc::clone(&fail_msg_srv);
                async move {
                    let raw = axum::body::to_bytes(req.into_body(), 1024 * 1024)
                        .await
                        .unwrap_or_default();
                    let val: serde_json::Value =
                        serde_json::from_slice(&raw).unwrap_or(serde_json::Value::Null);
                    bodies.lock().push(val);
                    if *fail.lock() {
                        return (
                            StatusCode::FORBIDDEN,
                            Json(json!({ "ok": false, "description": "Forbidden" })),
                        )
                            .into_response();
                    }
                    (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut dispatcher = IntegrationDispatcher::new().unwrap();
    dispatcher.telegram_api_base = Some(format!("http://{}", addr));
    let mut tg = TelegramChannelConfig {
        bot_token: "PHOTO_TOK".to_string(),
        chat_id: String::new(),
        ..Default::default()
    };

    let short_photo = TelegramPhotoPayload {
        caption: "<b>Hi</b>",
        parse_mode: Some("HTML"),
        reply_markup: None,
        photo_bytes: b"IMG",
        photo_content_type: "image/jpeg",
    };
    let err_empty = send_telegram_rich_photo(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "emby_event",
        &short_photo,
    )
    .await
    .unwrap_err();
    assert!(matches!(err_empty, TelegramSendError::ClientError(400, _)));

    // Entity parse error on photo caption falls back to stripped plain text.
    tg.chat_id = "-100200".to_string();
    *fail_first_photo_entity.lock() = true;
    send_telegram_rich_photo(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "emby_event",
        &short_photo,
    )
    .await
    .expect("photo entity fallback should succeed");
    assert_eq!(photo_bodies.lock().len(), 2);
    assert!(!photo_bodies.lock()[1].contains("name=\"parse_mode\""));
    assert!(photo_bodies.lock()[1].contains("name=\"caption\"\r\n\r\nHi\r\n"));

    // Overflow caption sends sendPhoto without markup and sendMessage continuation with markup.
    *fail_first_photo_entity.lock() = false;
    photo_bodies.lock().clear();
    msg_bodies.lock().clear();
    let long_caption = "line0123456789\n".repeat(120);
    let markup = json!({ "inline_keyboard": [[{"text": "More", "url": "https://example.com"}]] });
    let overflow_photo = TelegramPhotoPayload {
        caption: &long_caption,
        parse_mode: None,
        reply_markup: Some(&markup),
        photo_bytes: b"IMG",
        photo_content_type: "image/png",
    };
    let res = send_telegram_rich_photo(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "emby_event",
        &overflow_photo,
    )
    .await
    .expect("overflow photo should succeed");
    assert!(res.contains("图文推送成功"));
    assert_eq!(photo_bodies.lock().len(), 1);
    assert!(!photo_bodies.lock()[0].contains("name=\"reply_markup\""));
    assert!(!msg_bodies.lock().is_empty());
    assert_eq!(msg_bodies.lock().last().unwrap()["reply_markup"], markup);

    // Overflow continuation failure returns PartialDelivery.
    *fail_msg.lock() = true;
    let partial_err = send_telegram_rich_photo(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "emby_event",
        &overflow_photo,
    )
    .await
    .unwrap_err();
    assert!(matches!(partial_err, TelegramSendError::PartialDelivery(_)));

    handle.abort();
}

#[tokio::test]
async fn test_send_telegram_rich_document_json_multipart_and_errors() {
    use super::send_telegram_rich_document;
    use axum::{
        extract::Request,
        http::{header, StatusCode},
        response::IntoResponse,
        routing::post,
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::sync::Arc;

    let seen_ctypes = Arc::new(Mutex::new(Vec::<String>::new()));
    let return_403 = Arc::new(Mutex::new(false));

    let ctypes_srv = Arc::clone(&seen_ctypes);
    let return_403_srv = Arc::clone(&return_403);
    let app = Router::new().route(
        "/botRICH_TOK/sendRichMessage",
        post(move |req: Request| {
            let ctypes = Arc::clone(&ctypes_srv);
            let fail_403 = Arc::clone(&return_403_srv);
            async move {
                let ct = req
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_string();
                ctypes.lock().push(ct);
                if *fail_403.lock() {
                    return (
                        StatusCode::FORBIDDEN,
                        Json(json!({ "ok": false, "description": "Forbidden" })),
                    )
                        .into_response();
                }
                (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let mut dispatcher = IntegrationDispatcher::new().unwrap();
    dispatcher.telegram_api_base = Some(format!("http://{}", addr));
    let mut tg = TelegramChannelConfig {
        bot_token: "RICH_TOK".to_string(),
        chat_id: String::new(),
        message_thread_id: Some(5),
        disable_notification: true,
        protect_content: true,
        ..Default::default()
    };
    let markup = json!({ "inline_keyboard": [[{"text": "Open", "url": "https://example.com"}]] });
    let json_doc = TelegramRichDocumentPayload {
        is_markdown: false,
        content: "<p>Rich</p>",
        reply_markup: Some(&markup),
        inline_photo: None,
    };

    let empty_err = send_telegram_rich_document(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "emby_event",
        &json_doc,
    )
    .await
    .unwrap_err();
    assert!(matches!(empty_err, TelegramSendError::ClientError(400, _)));

    tg.chat_id = "-100300".to_string();
    let json_ok = send_telegram_rich_document(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "emby_event",
        &json_doc,
    )
    .await
    .expect("rich JSON send should succeed");
    assert_eq!(json_ok, "Telegram Rich 消息推送成功");
    assert!(seen_ctypes.lock()[0].starts_with("application/json"));

    let photo_doc = TelegramRichDocumentPayload {
        is_markdown: true,
        content: "*Rich*",
        reply_markup: Some(&markup),
        inline_photo: Some((b"WEBP", "image/webp")),
    };
    let mp_ok = send_telegram_rich_document(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "emby_event",
        &photo_doc,
    )
    .await
    .expect("rich multipart send should succeed");
    assert_eq!(mp_ok, "Telegram Rich 图文推送成功");
    assert!(seen_ctypes.lock()[1].starts_with("multipart/form-data; boundary="));

    *return_403.lock() = true;
    let err_403 = send_telegram_rich_document(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "emby_event",
        &json_doc,
    )
    .await
    .unwrap_err();
    assert!(matches!(err_403, TelegramSendError::ClientError(403, _)));
    assert_eq!(seen_ctypes.lock().len(), 3, "403 must not be retried");

    handle.abort();
}

#[test]
fn test_validate_bot_token_rejects_empty_and_url_injection_chars() {
    use super::routing::validate_bot_token;

    assert_eq!(
        validate_bot_token("  123456:ABC-def_789  ").unwrap(),
        "123456:ABC-def_789"
    );
    for invalid in [
        "",
        "   ",
        "123:abc/sendMessage",
        "123:abc?x=1",
        "123:abc#frag",
        "123:abc\\path",
        "123:abc def",
        "123:abc\r\nX-Injected: 1",
    ] {
        assert!(
            validate_bot_token(invalid).is_err(),
            "expected invalid bot token to be rejected: {invalid:?}"
        );
    }
}

#[test]
fn test_classify_telegram_http_failure_redacts_token_past_boundary_and_encoded_colon() {
    use super::error::redact_bot_token;

    let token = "123456:SECRET_TOKEN_VALUE";
    assert_eq!(
        redact_bot_token("path/bot123456%3ASECRET_TOKEN_VALUE/send", token),
        "path/bot***/send"
    );
    assert_eq!(
        redact_bot_token("path/bot123456%3aSECRET_TOKEN_VALUE/send", token),
        "path/bot***/send"
    );

    let headers = reqwest::header::HeaderMap::new();
    let long_body = format!("{}bot{}/sendMessage", "x".repeat(250), token);
    let err = classify_telegram_http_failure(StatusCode::BAD_GATEWAY, &headers, &long_body, token);
    let msg = err.into_anyhow().to_string();
    assert!(!msg.contains("SECRET_TOKEN_VALUE"));
    assert!(!msg.contains("123456:SECRET"));
}

#[test]
fn test_multipart_builders_canonicalize_content_type_against_crlf_injection() {
    use super::photo::build_telegram_photo_multipart;
    use super::TelegramPhotoPayload;

    let target = ResolvedTelegramTarget {
        chat_id: "-1001".to_string(),
        message_thread_id: None,
        disable_notification: false,
        protect_content: false,
    };
    let injected_ct = "image/jpeg\r\nX-Evil: injected";
    let photo_body = build_telegram_photo_multipart(
        "B1",
        &target,
        &TelegramPhotoPayload {
            caption: "hi",
            parse_mode: None,
            reply_markup: None,
            photo_bytes: b"DATA",
            photo_content_type: injected_ct,
        },
    );
    let photo_str = String::from_utf8_lossy(&photo_body);
    assert!(!photo_str.contains("X-Evil"));
    assert!(photo_str.contains("Content-Type: image/jpeg\r\n\r\n"));

    let rich_body = build_rich_message_multipart(
        "B2",
        &target,
        r#"{"html":"<p>hi</p>"}"#,
        None,
        b"DATA",
        "image/png\r\nX-Evil: injected",
    );
    let rich_str = String::from_utf8_lossy(&rich_body);
    assert!(!rich_str.contains("X-Evil"));
    assert!(rich_str.contains("Content-Type: image/jpeg\r\n\r\n"));
}

#[test]
fn test_split_telegram_plain_chunks_clamps_zero_limits() {
    let chunks = split_telegram_plain_chunks("你好世界", 0, 0);
    assert_eq!(chunks, vec!["你", "好", "世", "界"]);
}

#[tokio::test]
async fn test_send_telegram_rich_message_respects_shutdown_cancellation() {
    use super::send_telegram_rich_message;

    let (_tx, rx) = tokio::sync::watch::channel(true);
    let dispatcher = IntegrationDispatcher::new().unwrap().with_shutdown_rx(rx);
    let tg = TelegramChannelConfig {
        bot_token: "12345:VALID_TOKEN".to_string(),
        chat_id: "-100123".to_string(),
        ..Default::default()
    };
    let err = send_telegram_rich_message(
        &dispatcher,
        &dispatcher.lan_client,
        &tg,
        "sync_task",
        "hello",
        None,
        None,
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("已取消"));
}
