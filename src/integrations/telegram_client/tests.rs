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
