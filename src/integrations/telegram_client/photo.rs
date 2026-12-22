use crate::integrations::http::{send_measured_deferred, IntegrationTarget};
use crate::integrations::telegram_fmt::{
    split_telegram_html_chunks, split_telegram_markdown_v2_chunks, strip_telegram_html,
    strip_telegram_markdown_v2, TELEGRAM_CAPTION_SAFE_CHARS, TELEGRAM_MESSAGE_SAFE_CHARS,
};
use crate::integrations::IntegrationDispatcher;
use crate::models::TelegramChannelConfig;
use reqwest::Client;
use serde_json::Value;
use std::time::Duration;
use uuid::Uuid;

use super::error::{
    handle_telegram_response, redact_bot_token, TelegramSendError, MAX_RETRY_ATTEMPTS,
};
use super::message::{send_message_with_retry, split_telegram_plain_chunks};
use super::routing::{
    resolve_target_for_category, resolve_telegram_api_base, ResolvedTelegramTarget,
};

pub(super) fn photo_extension_for_content_type(content_type: &str) -> &'static str {
    match content_type {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "jpg",
    }
}

fn build_telegram_photo_multipart(
    boundary: &str,
    target: &ResolvedTelegramTarget,
    caption: &str,
    parse_mode: Option<&str>,
    reply_markup: Option<&Value>,
    photo_bytes: &[u8],
    photo_content_type: &str,
) -> Vec<u8> {
    let ext = photo_extension_for_content_type(photo_content_type);
    let mut body = Vec::with_capacity(photo_bytes.len() + caption.len() + 768);
    let mut fields: Vec<(&str, String)> = vec![
        ("chat_id", target.chat_id.clone()),
        ("caption", caption.to_string()),
    ];
    if let Some(mode) = parse_mode {
        fields.push(("parse_mode", mode.to_string()));
    }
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
            "Content-Disposition: form-data; name=\"photo\"; filename=\"poster.{}\"\r\n",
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

pub(crate) struct TelegramPhotoPayload<'a> {
    pub caption: &'a str,
    pub parse_mode: Option<&'a str>,
    pub reply_markup: Option<&'a Value>,
    pub photo_bytes: &'a [u8],
    pub photo_content_type: &'a str,
}

async fn post_telegram_photo_once(
    client: &Client,
    url: &str,
    token: &str,
    target: &ResolvedTelegramTarget,
    photo: &TelegramPhotoPayload<'_>,
) -> std::result::Result<(), TelegramSendError> {
    let boundary = format!("----StrmFlowTg{}", Uuid::new_v4().simple());
    let multipart_body = build_telegram_photo_multipart(
        &boundary,
        target,
        photo.caption,
        photo.parse_mode,
        photo.reply_markup,
        photo.photo_bytes,
        photo.photo_content_type,
    );
    let req = client
        .post(url)
        .timeout(Duration::from_secs(25))
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={}", boundary),
        )
        .body(multipart_body);
    let (resp, pending_metric) = send_measured_deferred(IntegrationTarget::Telegram, req)
        .await
        .map_err(|e| {
            let safe_err = redact_bot_token(&e.without_url().to_string(), token);
            tracing::warn!(
                endpoint = "sendPhoto",
                error = %safe_err,
                "Telegram API request failed"
            );
            TelegramSendError::Transient(safe_err)
        })?;
    handle_telegram_response("sendPhoto", resp, pending_metric, token).await
}

pub(crate) async fn send_telegram_rich_photo(
    dispatcher: &IntegrationDispatcher,
    client: &Client,
    tg: &TelegramChannelConfig,
    category: &str,
    photo: &TelegramPhotoPayload<'_>,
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
    let photo_url = format!("{}/bot{}/sendPhoto", api_base, token);
    let msg_url = format!("{}/bot{}/sendMessage", api_base, token);

    let chunks = match photo.parse_mode {
        Some("HTML") => split_telegram_html_chunks(
            photo.caption,
            TELEGRAM_CAPTION_SAFE_CHARS,
            TELEGRAM_MESSAGE_SAFE_CHARS,
        ),
        Some("MarkdownV2") => split_telegram_markdown_v2_chunks(
            photo.caption,
            TELEGRAM_CAPTION_SAFE_CHARS,
            TELEGRAM_MESSAGE_SAFE_CHARS,
        ),
        _ => split_telegram_plain_chunks(
            photo.caption,
            TELEGRAM_CAPTION_SAFE_CHARS,
            TELEGRAM_MESSAGE_SAFE_CHARS,
        ),
    };
    let first_caption = chunks.first().map(String::as_str).unwrap_or("");
    let photo_markup = if chunks.len() == 1 {
        photo.reply_markup
    } else {
        None
    };
    let first_photo = TelegramPhotoPayload {
        caption: first_caption,
        parse_mode: photo.parse_mode,
        reply_markup: photo_markup,
        photo_bytes: photo.photo_bytes,
        photo_content_type: photo.photo_content_type,
    };

    let mut attempt = 0usize;
    loop {
        match post_telegram_photo_once(client, &photo_url, token, &target, &first_photo).await {
            Ok(()) => break,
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
            Err(TelegramSendError::EntityParseFailed(detail)) => {
                if first_photo.parse_mode.is_some() {
                    let plain_caption = if matches!(
                        first_photo.parse_mode,
                        Some("MarkdownV2") | Some("Markdown")
                    ) {
                        strip_telegram_markdown_v2(first_photo.caption)
                    } else {
                        strip_telegram_html(first_photo.caption)
                    };
                    let plain_photo = TelegramPhotoPayload {
                        caption: &plain_caption,
                        parse_mode: None,
                        reply_markup: first_photo.reply_markup,
                        photo_bytes: first_photo.photo_bytes,
                        photo_content_type: first_photo.photo_content_type,
                    };
                    post_telegram_photo_once(client, &photo_url, token, &target, &plain_photo)
                        .await?;
                    break;
                }
                return Err(TelegramSendError::EntityParseFailed(detail));
            }
            Err(other) => return Err(other),
        }
    }

    // Send overflow continuation chunks cleanly as follow-up sendMessage calls.
    if chunks.len() > 1 {
        let last_idx = chunks.len() - 1;
        for (idx, chunk) in chunks.iter().enumerate().skip(1) {
            let markup = if idx == last_idx {
                photo.reply_markup
            } else {
                None
            };
            if let Err(err) = send_message_with_retry(
                client,
                &msg_url,
                token,
                &target,
                chunk,
                photo.parse_mode,
                markup,
            )
            .await
            {
                tracing::warn!(
                    chunk_index = idx,
                    total_chunks = chunks.len(),
                    error = ?err,
                    "Telegram sendPhoto overflow continuation chunk failed"
                );
                return Err(TelegramSendError::PartialDelivery(
                    err.into_anyhow().to_string(),
                ));
            }
        }
    }

    Ok("Telegram 图文推送成功".to_string())
}
