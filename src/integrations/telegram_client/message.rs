use crate::integrations::http::{send_measured_deferred, CancelSignal, IntegrationTarget};
use crate::integrations::telegram_fmt::{
    split_telegram_html_chunks, split_telegram_markdown_v2_chunks, strip_telegram_html,
    strip_telegram_markdown_v2, TELEGRAM_MESSAGE_SAFE_CHARS,
};
use crate::integrations::IntegrationDispatcher;
use crate::models::TelegramChannelConfig;
use anyhow::{bail, Result};
use reqwest::Client;
use serde_json::{json, Value};
use std::time::Duration;

use super::error::{
    handle_telegram_response, redact_bot_token, TelegramSendError, MAX_RETRY_ATTEMPTS,
};
use super::routing::{
    resolve_target_for_category, resolve_telegram_api_base, validate_bot_token,
    ResolvedTelegramTarget,
};

pub(super) fn split_telegram_plain_chunks(
    text: &str,
    first_limit: usize,
    next_limit: usize,
) -> Vec<String> {
    let first_limit = first_limit.max(1);
    let next_limit = next_limit.max(1);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return vec![String::new()];
    }
    if trimmed.chars().count() <= first_limit {
        return vec![trimmed.to_string()];
    }
    let mut chunks = Vec::new();
    let mut rest = trimmed;
    while !rest.is_empty() {
        let limit = if chunks.is_empty() {
            first_limit
        } else {
            next_limit
        };
        if rest.chars().count() <= limit {
            chunks.push(rest.to_string());
            break;
        }
        let mut split_at = rest.len();
        let mut last_nl = None;
        for (idx, (b_idx, ch)) in rest.char_indices().enumerate() {
            if idx >= limit {
                split_at = b_idx;
                break;
            }
            if ch == '\n' {
                last_nl = Some(b_idx + 1);
            }
        }
        let cut = last_nl.filter(|&nl| nl >= split_at / 2).unwrap_or(split_at);
        chunks.push(rest[..cut].trim_end().to_string());
        rest = rest[cut..].trim_start_matches('\n');
    }
    chunks
}

#[allow(clippy::too_many_arguments)]
async fn post_telegram_message_once(
    client: &Client,
    url: &str,
    token: &str,
    target: &ResolvedTelegramTarget,
    text: &str,
    parse_mode: Option<&str>,
    reply_markup: Option<&Value>,
    cancel: &mut CancelSignal<'_>,
) -> std::result::Result<(), TelegramSendError> {
    if cancel.is_cancelled() {
        return Err(TelegramSendError::Cancelled);
    }
    let mut payload = json!({
        "chat_id": target.chat_id,
        "text": text,
        "link_preview_options": { "is_disabled": true }
    });
    if let Some(mode) = parse_mode {
        payload["parse_mode"] = json!(mode);
    }
    if let Some(tid) = target.message_thread_id {
        payload["message_thread_id"] = json!(tid);
    }
    if target.disable_notification {
        payload["disable_notification"] = json!(true);
    }
    if target.protect_content {
        payload["protect_content"] = json!(true);
    }
    if let Some(markup) = reply_markup {
        payload["reply_markup"] = markup.clone();
    }
    let req = client
        .post(url)
        .timeout(Duration::from_secs(20))
        .json(&payload);
    let send_res = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(TelegramSendError::Cancelled),
        res = send_measured_deferred(IntegrationTarget::Telegram, req) => res,
    };
    let (resp, pending_metric) = send_res.map_err(|e| {
        let safe_err = redact_bot_token(&e.without_url().to_string(), token);
        tracing::warn!(
            endpoint = "sendMessage",
            error = %safe_err,
            "Telegram API request failed"
        );
        TelegramSendError::Transient(safe_err)
    })?;
    handle_telegram_response("sendMessage", resp, pending_metric, token, cancel).await
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn send_message_with_retry(
    client: &Client,
    url: &str,
    token: &str,
    target: &ResolvedTelegramTarget,
    text: &str,
    parse_mode: Option<&str>,
    reply_markup: Option<&Value>,
    cancel: &mut CancelSignal<'_>,
) -> std::result::Result<(), TelegramSendError> {
    let mut attempt = 0usize;
    loop {
        match post_telegram_message_once(
            client,
            url,
            token,
            target,
            text,
            parse_mode,
            reply_markup,
            cancel,
        )
        .await
        {
            Ok(()) => return Ok(()),
            Err(TelegramSendError::RateLimited {
                retry_after_secs,
                detail,
            }) => {
                if attempt >= MAX_RETRY_ATTEMPTS {
                    tracing::warn!(
                        endpoint = "sendMessage",
                        attempts = attempt + 1,
                        retry_after_secs,
                        detail = %redact_bot_token(&detail, token),
                        "Telegram sendMessage exhausted retries after rate limiting"
                    );
                    return Err(TelegramSendError::RateLimited {
                        retry_after_secs,
                        detail,
                    });
                }
                attempt += 1;
                if !cancel
                    .sleep_cancellable(Duration::from_secs(retry_after_secs))
                    .await
                {
                    return Err(TelegramSendError::Cancelled);
                }
            }
            Err(TelegramSendError::Transient(detail)) => {
                if attempt >= MAX_RETRY_ATTEMPTS {
                    tracing::warn!(
                        endpoint = "sendMessage",
                        attempts = attempt + 1,
                        detail = %redact_bot_token(&detail, token),
                        "Telegram sendMessage exhausted retries after transient errors"
                    );
                    return Err(TelegramSendError::Transient(detail));
                }
                attempt += 1;
                let backoff_ms = 500u64.saturating_mul(1u64 << (attempt - 1));
                if !cancel
                    .sleep_cancellable(Duration::from_millis(backoff_ms))
                    .await
                {
                    return Err(TelegramSendError::Cancelled);
                }
            }
            Err(TelegramSendError::EntityParseFailed(_)) if parse_mode.is_some() => {
                // Single plain-text fallback when custom HTML/Markdown fails entity parsing.
                let plain = if matches!(parse_mode, Some("MarkdownV2") | Some("Markdown")) {
                    strip_telegram_markdown_v2(text)
                } else {
                    strip_telegram_html(text)
                };
                return post_telegram_message_once(
                    client,
                    url,
                    token,
                    target,
                    &plain,
                    None,
                    reply_markup,
                    cancel,
                )
                .await;
            }
            Err(other) => return Err(other),
        }
    }
}

pub(crate) async fn send_telegram_rich_message(
    dispatcher: &IntegrationDispatcher,
    client: &Client,
    tg: &TelegramChannelConfig,
    category: &str,
    text: &str,
    parse_mode: Option<&str>,
    reply_markup: Option<&Value>,
) -> Result<String> {
    let api_base = resolve_telegram_api_base(dispatcher, tg)?;
    let target = resolve_target_for_category(tg, category);
    if target.chat_id.is_empty() {
        bail!("未配置 Telegram Chat ID");
    }
    let token = validate_bot_token(&tg.bot_token)?;
    let url = format!("{}/bot{}/sendMessage", api_base, token);
    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);

    let chunks = match parse_mode {
        Some("HTML") => split_telegram_html_chunks(
            text,
            TELEGRAM_MESSAGE_SAFE_CHARS,
            TELEGRAM_MESSAGE_SAFE_CHARS,
        ),
        Some("MarkdownV2") => split_telegram_markdown_v2_chunks(
            text,
            TELEGRAM_MESSAGE_SAFE_CHARS,
            TELEGRAM_MESSAGE_SAFE_CHARS,
        ),
        _ => split_telegram_plain_chunks(
            text,
            TELEGRAM_MESSAGE_SAFE_CHARS,
            TELEGRAM_MESSAGE_SAFE_CHARS,
        ),
    };

    let last_idx = chunks.len().saturating_sub(1);
    for (idx, chunk) in chunks.iter().enumerate() {
        let markup = if idx == last_idx { reply_markup } else { None };
        send_message_with_retry(
            client,
            &url,
            token,
            &target,
            chunk,
            parse_mode,
            markup,
            &mut cancel,
        )
        .await
        .map_err(TelegramSendError::into_anyhow)?;
    }
    Ok("Telegram 消息推送成功".to_string())
}
