use super::http::{
    classify_reqwest_error, normalize_base_url, read_bounded_text, send_measured_deferred,
    validate_target_url, IntegrationOutcome, IntegrationTarget, PendingMeasurement,
    MAX_CONTROL_RESPONSE_BYTES,
};
use super::telegram_fmt::{
    split_telegram_html_chunks, split_telegram_markdown_v2_chunks, strip_telegram_html,
    strip_telegram_markdown_v2, TELEGRAM_CAPTION_SAFE_CHARS, TELEGRAM_MESSAGE_SAFE_CHARS,
    TELEGRAM_RICH_SAFE_CHARS,
};
use super::IntegrationDispatcher;
use crate::models::TelegramChannelConfig;
use crate::outbound::truncate_body_for_log;
use anyhow::{anyhow, bail, Result};
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

pub(crate) const DEFAULT_TELEGRAM_API_BASE: &str = "https://api.telegram.org";
const MAX_RETRY_ATTEMPTS: usize = 2;

#[derive(Debug, Clone)]
pub(crate) struct ResolvedTelegramTarget {
    pub chat_id: String,
    pub message_thread_id: Option<i64>,
    pub disable_notification: bool,
    pub protect_content: bool,
}

pub(crate) fn resolve_target_for_category(
    tg: &TelegramChannelConfig,
    category: &str,
) -> ResolvedTelegramTarget {
    let default_chat_id = tg.chat_id.trim();
    let route = tg.category_routes.get(category);
    let route_chat_id = route.map(|r| r.chat_id.trim()).filter(|s| !s.is_empty());
    let chat_id = route_chat_id.unwrap_or(default_chat_id).to_string();
    let overrides_chat = route_chat_id.is_some_and(|override_id| override_id != default_chat_id);
    let message_thread_id = if overrides_chat {
        route.and_then(|r| r.message_thread_id)
    } else {
        route
            .and_then(|r| r.message_thread_id)
            .or(tg.message_thread_id)
    };
    let disable_notification = route
        .and_then(|r| r.disable_notification)
        .unwrap_or(tg.disable_notification);
    ResolvedTelegramTarget {
        chat_id,
        message_thread_id,
        disable_notification,
        protect_content: tg.protect_content,
    }
}

pub(crate) fn resolve_telegram_api_base(
    dispatcher: &IntegrationDispatcher,
    tg: &TelegramChannelConfig,
) -> Result<String> {
    #[cfg(test)]
    if let Some(base) = dispatcher.telegram_api_base.as_deref() {
        return Ok(normalize_base_url(base).to_string());
    }

    let custom = tg.api_base_url.trim();
    if custom.is_empty() {
        return Ok(DEFAULT_TELEGRAM_API_BASE.to_string());
    }
    let parsed =
        reqwest::Url::parse(custom).map_err(|_| anyhow::anyhow!("Telegram API 地址格式无效"))?;
    if parsed.query().is_some() || parsed.fragment().is_some() {
        anyhow::bail!("Telegram API 基础地址不允许包含查询参数或锚点");
    }
    let normalized = normalize_base_url(custom);
    validate_target_url(dispatcher, IntegrationTarget::Telegram, normalized)?;
    Ok(normalized.to_string())
}

#[derive(Debug)]
pub(crate) enum TelegramSendError {
    RateLimited {
        retry_after_secs: u64,
        detail: String,
    },
    EntityParseFailed(String),
    ClientError(u16, String),
    Transient(String),
    PartialDelivery(String),
}

impl TelegramSendError {
    pub(crate) fn allows_format_fallback(&self) -> bool {
        match self {
            Self::EntityParseFailed(_) => true,
            Self::ClientError(code, _) => {
                (400..500).contains(code) && !matches!(code, 401 | 403 | 429)
            }
            Self::RateLimited { .. } | Self::Transient(_) | Self::PartialDelivery(_) => false,
        }
    }

    pub(crate) fn into_anyhow(self) -> anyhow::Error {
        match self {
            Self::RateLimited {
                retry_after_secs,
                detail,
            } => anyhow!(
                "Telegram 触发限流 (429，建议等待 {}s): {}",
                retry_after_secs,
                detail
            ),
            Self::EntityParseFailed(d) => anyhow!("Telegram 富文本格式校验失败: {}", d),
            Self::ClientError(code, d) => anyhow!("Telegram 推送失败 (HTTP {}): {}", code, d),
            Self::Transient(d) => anyhow!("Telegram 请求异常: {}", d),
            Self::PartialDelivery(d) => anyhow!("{}", d),
        }
    }
}

fn parse_retry_after_secs(headers: &reqwest::header::HeaderMap, body: &str) -> u64 {
    if let Some(secs) = headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
    {
        return secs.clamp(1, 60);
    }
    if let Ok(v) = serde_json::from_str::<Value>(body) {
        if let Some(secs) = v
            .get("parameters")
            .and_then(|p| p.get("retry_after"))
            .and_then(|n| n.as_u64())
        {
            return secs.clamp(1, 60);
        }
    }
    3
}

fn redact_bot_token(raw: &str, token: &str) -> String {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        raw.to_string()
    } else {
        raw.replace(trimmed, "***")
    }
}

fn classify_telegram_http_failure(
    status: StatusCode,
    headers: &reqwest::header::HeaderMap,
    body: &str,
    token: &str,
) -> TelegramSendError {
    let safe_body = redact_bot_token(&truncate_body_for_log(body, 256), token);
    if status == StatusCode::TOO_MANY_REQUESTS {
        let retry_after_secs = parse_retry_after_secs(headers, body);
        return TelegramSendError::RateLimited {
            retry_after_secs,
            detail: safe_body,
        };
    }
    if status.is_server_error() {
        return TelegramSendError::Transient(format!("HTTP {}: {}", status.as_u16(), safe_body));
    }
    let low = safe_body.to_ascii_lowercase();
    if status == StatusCode::BAD_REQUEST
        && (low.contains("can't parse entities") || low.contains("unsupported start tag"))
    {
        return TelegramSendError::EntityParseFailed(safe_body);
    }
    TelegramSendError::ClientError(status.as_u16(), safe_body)
}

async fn handle_telegram_response(
    endpoint: &str,
    resp: reqwest::Response,
    mut pending_metric: Option<PendingMeasurement>,
    token: &str,
) -> std::result::Result<(), TelegramSendError> {
    let status = resp.status();
    let headers = resp.headers().clone();
    let body = match read_bounded_text(resp, MAX_CONTROL_RESPONSE_BYTES).await {
        Ok(text) => text,
        Err(e) => {
            if let Some(m) = pending_metric.take() {
                m.record(classify_reqwest_error(&e));
            }
            let safe_err = redact_bot_token(&e.without_url().to_string(), token);
            tracing::warn!(
                endpoint,
                status = status.as_u16(),
                error = %safe_err,
                "Failed to read Telegram API response body"
            );
            return Err(TelegramSendError::Transient(safe_err));
        }
    };
    if status.is_success() {
        if let Ok(val) = serde_json::from_str::<Value>(&body) {
            if val.get("ok").and_then(|v| v.as_bool()) == Some(false) {
                if let Some(m) = pending_metric.take() {
                    m.record(IntegrationOutcome::AppError);
                }
                let effective_status = val
                    .get("error_code")
                    .and_then(|v| v.as_u64())
                    .and_then(|c| u16::try_from(c).ok())
                    .and_then(|c| StatusCode::from_u16(c).ok())
                    .unwrap_or(StatusCode::BAD_REQUEST);
                let err = classify_telegram_http_failure(effective_status, &headers, &body, token);
                tracing::warn!(
                    endpoint,
                    http_status = status.as_u16(),
                    error_code = effective_status.as_u16(),
                    body_snippet = %redact_bot_token(&truncate_body_for_log(&body, 256), token),
                    "Telegram API returned ok=false on HTTP 2xx"
                );
                return Err(err);
            }
        }
        if let Some(m) = pending_metric.take() {
            m.record(IntegrationOutcome::Success);
        }
        return Ok(());
    }
    let err = classify_telegram_http_failure(status, &headers, &body, token);
    tracing::warn!(
        endpoint,
        status = status.as_u16(),
        body_snippet = %redact_bot_token(&truncate_body_for_log(&body, 256), token),
        "Telegram API returned non-success status"
    );
    Err(err)
}

async fn post_telegram_message_once(
    client: &Client,
    url: &str,
    token: &str,
    target: &ResolvedTelegramTarget,
    text: &str,
    parse_mode: Option<&str>,
    reply_markup: Option<&Value>,
) -> std::result::Result<(), TelegramSendError> {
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
    let (resp, pending_metric) = send_measured_deferred(IntegrationTarget::Telegram, req)
        .await
        .map_err(|e| {
            let safe_err = redact_bot_token(&e.without_url().to_string(), token);
            tracing::warn!(
                endpoint = "sendMessage",
                error = %safe_err,
                "Telegram API request failed"
            );
            TelegramSendError::Transient(safe_err)
        })?;
    handle_telegram_response("sendMessage", resp, pending_metric, token).await
}

async fn send_message_with_retry(
    client: &Client,
    url: &str,
    token: &str,
    target: &ResolvedTelegramTarget,
    text: &str,
    parse_mode: Option<&str>,
    reply_markup: Option<&Value>,
) -> std::result::Result<(), TelegramSendError> {
    let mut attempt = 0usize;
    loop {
        match post_telegram_message_once(client, url, token, target, text, parse_mode, reply_markup)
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
                tokio::time::sleep(Duration::from_secs(retry_after_secs)).await;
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
                tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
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
    let token = tg.bot_token.trim();
    let url = format!("{}/bot{}/sendMessage", api_base, token);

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
        send_message_with_retry(client, &url, token, &target, chunk, parse_mode, markup)
            .await
            .map_err(TelegramSendError::into_anyhow)?;
    }
    Ok("Telegram 消息推送成功".to_string())
}

fn photo_extension_for_content_type(content_type: &str) -> &'static str {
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

pub(crate) struct TelegramRichDocumentPayload<'a> {
    pub is_markdown: bool,
    pub content: &'a str,
    pub reply_markup: Option<&'a Value>,
    pub inline_photo: Option<(&'a [u8], &'a str)>,
}

fn split_telegram_plain_chunks(text: &str, first_limit: usize, next_limit: usize) -> Vec<String> {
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

fn build_rich_message_json(payload: &TelegramRichDocumentPayload<'_>) -> Value {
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

fn build_rich_message_multipart(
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::TelegramTopicRouting;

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
        assert!(body_lossy.contains(
            "Content-Disposition: form-data; name=\"poster\"; filename=\"poster.png\"\r\n"
        ));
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
}
