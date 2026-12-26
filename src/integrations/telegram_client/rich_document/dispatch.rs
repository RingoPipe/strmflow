use super::super::error::{TelegramSendError, MAX_RETRY_ATTEMPTS};
use super::super::routing::{
    resolve_target_for_category, resolve_telegram_api_base, validate_bot_token,
};
use super::payload::TelegramRichDocumentPayload;
use super::transport::post_telegram_rich_document_once;
use crate::integrations::http::CancelSignal;
use crate::integrations::IntegrationDispatcher;
use crate::models::TelegramChannelConfig;
use reqwest::Client;
use std::time::Duration;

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
    let token = validate_bot_token(&tg.bot_token)
        .map_err(|e| TelegramSendError::ClientError(400, e.to_string()))?;
    let url = format!("{}/bot{}/sendRichMessage", api_base, token);
    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);

    let mut attempt = 0usize;
    loop {
        match post_telegram_rich_document_once(client, &url, token, &target, doc, &mut cancel).await
        {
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
                if !cancel
                    .sleep_cancellable(Duration::from_secs(retry_after_secs))
                    .await
                {
                    return Err(TelegramSendError::Cancelled);
                }
            }
            Err(TelegramSendError::Transient(detail)) => {
                if attempt >= MAX_RETRY_ATTEMPTS {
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
            Err(other) => return Err(other),
        }
    }
}
