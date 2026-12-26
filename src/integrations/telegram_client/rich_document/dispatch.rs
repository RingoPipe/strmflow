use super::super::error::{TelegramSendError, MAX_RETRY_ATTEMPTS};
use super::super::routing::{resolve_target_for_category, resolve_telegram_api_base};
use super::payload::TelegramRichDocumentPayload;
use super::transport::post_telegram_rich_document_once;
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
