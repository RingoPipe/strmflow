use crate::integrations::http::{send_measured_deferred, IntegrationTarget};
use crate::integrations::telegram_fmt::{
    split_telegram_html_chunks, split_telegram_markdown_v2_chunks, TELEGRAM_RICH_SAFE_CHARS,
};
use crate::integrations::IntegrationDispatcher;
use crate::models::TelegramChannelConfig;
use reqwest::Client;
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

use super::error::{
    handle_telegram_response, redact_bot_token, TelegramSendError, MAX_RETRY_ATTEMPTS,
};
use super::photo::photo_extension_for_content_type;
use super::routing::{
    resolve_target_for_category, resolve_telegram_api_base, ResolvedTelegramTarget,
};

pub(crate) struct TelegramRichDocumentPayload<'a> {
    pub is_markdown: bool,
    pub content: &'a str,
    pub reply_markup: Option<&'a Value>,
    pub inline_photo: Option<(&'a [u8], &'a str)>,
}

pub(super) fn build_rich_message_json(payload: &TelegramRichDocumentPayload<'_>) -> Value {
    let content = if payload.content.chars().count() > TELEGRAM_RICH_SAFE_CHARS {
        if payload.is_markdown {
            split_telegram_markdown_v2_chunks(
                payload.content,
                TELEGRAM_RICH_SAFE_CHARS,
                TELEGRAM_RICH_SAFE_CHARS,
            )
            .into_iter()
            .next()
            .unwrap_or_default()
        } else {
            split_telegram_html_chunks(
                payload.content,
                TELEGRAM_RICH_SAFE_CHARS,
                TELEGRAM_RICH_SAFE_CHARS,
            )
            .into_iter()
            .next()
            .unwrap_or_default()
        }
    } else {
        payload.content.to_string()
    };
    let mut rich = if payload.is_markdown {
        json!({ "markdown": content })
    } else {
        json!({ "html": content })
    };
    if payload.inline_photo.is_some() {
        rich["media"] = json!([
            {
                "id": "poster",
                "media": {
                    "type": "photo",
                    "media": "attach://poster"
                }
            }
        ]);
    }
    rich
}

pub(super) fn build_rich_message_multipart(
    boundary: &str,
    target: &ResolvedTelegramTarget,
    rich_json: &str,
    reply_markup: Option<&Value>,
    photo_bytes: &[u8],
    photo_content_type: &str,
) -> Vec<u8> {
    let ext = photo_extension_for_content_type(photo_content_type);
    let mut body = Vec::with_capacity(photo_bytes.len() + rich_json.len() + 768);
    let mut fields: Vec<(&str, String)> = vec![
        ("chat_id", target.chat_id.clone()),
        ("rich_message", rich_json.to_string()),
    ];
    if let Some(tid) = target.message_thread_id {
        fields.push(("message_thread_id", tid.to_string()));
    }
    if target.disable_notification {
        fields.push(("disable_notification", "true".to_string()));
    }
    if target.protect_content {
        fields.push(("protect_content", "true".to_string()));
    }
    if let Some(markup) = reply_markup {
        if let Ok(serialized) = serde_json::to_string(markup) {
            fields.push(("reply_markup", serialized));
        }
    }
    for (name, val) in fields {
        body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{}\"\r\n\r\n", name).as_bytes(),
        );
        body.extend_from_slice(val.as_bytes());
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
    body.extend_from_slice(
        format!(
            "Content-Disposition: form-data; name=\"poster\"; filename=\"poster.{}\"\r\n",
            ext
        )
        .as_bytes(),
    );
    body.extend_from_slice(format!("Content-Type: {}\r\n\r\n", photo_content_type).as_bytes());
    body.extend_from_slice(photo_bytes);
    body.extend_from_slice(b"\r\n");
    body.extend_from_slice(format!("--{}--\r\n", boundary).as_bytes());
    body
}

async fn post_telegram_rich_document_once(
    client: &Client,
    url: &str,
    token: &str,
    target: &ResolvedTelegramTarget,
    doc: &TelegramRichDocumentPayload<'_>,
) -> std::result::Result<(), TelegramSendError> {
    let rich_val = build_rich_message_json(doc);
    let req = if let Some((photo_bytes, photo_ctype)) = doc.inline_photo {
        let rich_str = serde_json::to_string(&rich_val).unwrap_or_default();
        let boundary = format!("----StrmFlowTgRich{}", Uuid::new_v4().simple());
        let multipart_body = build_rich_message_multipart(
            &boundary,
            target,
            &rich_str,
            doc.reply_markup,
            photo_bytes,
            photo_ctype,
        );
        client
            .post(url)
            .timeout(Duration::from_secs(25))
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={}", boundary),
            )
            .body(multipart_body)
    } else {
        let mut payload = json!({
            "chat_id": target.chat_id,
            "rich_message": rich_val,
        });
        if let Some(tid) = target.message_thread_id {
            payload["message_thread_id"] = json!(tid);
        }
        if target.disable_notification {
            payload["disable_notification"] = json!(true);
        }
        if target.protect_content {
            payload["protect_content"] = json!(true);
        }
        if let Some(markup) = doc.reply_markup {
            payload["reply_markup"] = markup.clone();
        }
        client
            .post(url)
            .timeout(Duration::from_secs(20))
            .json(&payload)
    };

    let (resp, pending_metric) = send_measured_deferred(IntegrationTarget::Telegram, req)
        .await
        .map_err(|e| {
            TelegramSendError::Transient(redact_bot_token(&e.without_url().to_string(), token))
        })?;
    handle_telegram_response("sendRichMessage", resp, pending_metric, token).await
}

pub(crate) async fn send_telegram_rich_document(
    dispatcher: &IntegrationDispatcher,
    client: &Client,
    tg: &TelegramChannelConfig,
    category: &str,
    doc: &TelegramRichDocumentPayload<'_>,
) -> std::result::Result<String, TelegramSendError> {
    let api_base = resolve_telegram_api_base(dispatcher, tg)
        .map_err(|e| TelegramSendError::ClientError(400, e.to_string()))?;
    let target = resolve_target_for_category(tg, category);
    if target.chat_id.is_empty() {
        return Err(TelegramSendError::ClientError(
            400,
            "未配置 Telegram Chat ID".to_string(),
        ));
    }
    let token = tg.bot_token.trim();
    let url = format!("{}/bot{}/sendRichMessage", api_base, token);

    let mut attempt = 0usize;
    loop {
        match post_telegram_rich_document_once(client, &url, token, &target, doc).await {
            Ok(()) => {
                return Ok(if doc.inline_photo.is_some() {
                    "Telegram Rich 图文推送成功".to_string()
                } else {
                    "Telegram Rich 消息推送成功".to_string()
                });
            }
            Err(TelegramSendError::RateLimited {
                retry_after_secs,
                detail,
            }) => {
                if attempt >= MAX_RETRY_ATTEMPTS {
                    return Err(TelegramSendError::RateLimited {
                        retry_after_secs,
                        detail,
                    });
                }
                attempt += 1;
                tokio::time::sleep(Duration::from_secs(retry_after_secs)).await;
            }
            Err(TelegramSendError::Transient(detail)) => {
                if attempt >= MAX_RETRY_ATTEMPTS {
                    return Err(TelegramSendError::Transient(detail));
                }
                attempt += 1;
                let backoff_ms = 500u64.saturating_mul(1u64 << (attempt - 1));
                tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
            }
            Err(other) => return Err(other),
        }
    }
}
