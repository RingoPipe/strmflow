use super::super::error::{TelegramSendError, MAX_RETRY_ATTEMPTS};
use super::super::routing::ResolvedTelegramTarget;
use super::multipart::TelegramPhotoPayload;
use super::upload::post_telegram_photo_once;
use crate::integrations::telegram_fmt::{strip_telegram_html, strip_telegram_markdown_v2};
use reqwest::Client;
use std::time::Duration;

pub(super) async fn send_photo_with_retry(
    client: &Client,
    photo_url: &str,
    token: &str,
    target: &ResolvedTelegramTarget,
    photo: &TelegramPhotoPayload<'_>,
) -> std::result::Result<(), TelegramSendError> {
    let mut attempt = 0usize;
    loop {
        match post_telegram_photo_once(client, photo_url, token, target, photo).await {
            Ok(()) => return Ok(()),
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
                if photo.parse_mode.is_some() {
                    let plain_caption =
                        if matches!(photo.parse_mode, Some("MarkdownV2") | Some("Markdown")) {
                            strip_telegram_markdown_v2(photo.caption)
                        } else {
                            strip_telegram_html(photo.caption)
                        };
                    let plain_photo = TelegramPhotoPayload {
                        caption: &plain_caption,
                        parse_mode: None,
                        reply_markup: photo.reply_markup,
                        photo_bytes: photo.photo_bytes,
                        photo_content_type: photo.photo_content_type,
                    };
                    return post_telegram_photo_once(
                        client,
                        photo_url,
                        token,
                        target,
                        &plain_photo,
                    )
                    .await;
                }
                return Err(TelegramSendError::EntityParseFailed(detail));
            }
            Err(other) => return Err(other),
        }
    }
}
