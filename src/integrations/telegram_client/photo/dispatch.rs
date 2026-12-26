use super::super::error::TelegramSendError;
use super::super::message::{send_message_with_retry, split_telegram_plain_chunks};
use super::super::routing::{
    resolve_target_for_category, resolve_telegram_api_base, validate_bot_token,
    ResolvedTelegramTarget,
};
use super::multipart::TelegramPhotoPayload;
use super::retry::send_photo_with_retry;
use crate::integrations::http::CancelSignal;
use crate::integrations::telegram_fmt::{
    split_telegram_html_chunks, split_telegram_markdown_v2_chunks, TELEGRAM_CAPTION_SAFE_CHARS,
    TELEGRAM_MESSAGE_SAFE_CHARS,
};
use crate::integrations::IntegrationDispatcher;
use crate::models::TelegramChannelConfig;
use reqwest::Client;

fn split_photo_caption_chunks(caption: &str, parse_mode: Option<&str>) -> Vec<String> {
    match parse_mode {
        Some("HTML") => split_telegram_html_chunks(
            caption,
            TELEGRAM_CAPTION_SAFE_CHARS,
            TELEGRAM_MESSAGE_SAFE_CHARS,
        ),
        Some("MarkdownV2") => split_telegram_markdown_v2_chunks(
            caption,
            TELEGRAM_CAPTION_SAFE_CHARS,
            TELEGRAM_MESSAGE_SAFE_CHARS,
        ),
        _ => split_telegram_plain_chunks(
            caption,
            TELEGRAM_CAPTION_SAFE_CHARS,
            TELEGRAM_MESSAGE_SAFE_CHARS,
        ),
    }
}

async fn send_overflow_chunks(
    client: &Client,
    msg_url: &str,
    token: &str,
    target: &ResolvedTelegramTarget,
    chunks: &[String],
    photo: &TelegramPhotoPayload<'_>,
    cancel: &mut CancelSignal<'_>,
) -> std::result::Result<(), TelegramSendError> {
    let last_idx = chunks.len().saturating_sub(1);
    for (idx, chunk) in chunks.iter().enumerate().skip(1) {
        let markup = if idx == last_idx {
            photo.reply_markup
        } else {
            None
        };
        if let Err(err) = send_message_with_retry(
            client,
            msg_url,
            token,
            target,
            chunk,
            photo.parse_mode,
            markup,
            cancel,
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
    Ok(())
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
    let token = validate_bot_token(&tg.bot_token)
        .map_err(|e| TelegramSendError::ClientError(400, e.to_string()))?;
    let photo_url = format!("{}/bot{}/sendPhoto", api_base, token);
    let msg_url = format!("{}/bot{}/sendMessage", api_base, token);
    let mut cancel = CancelSignal::from_dispatcher(dispatcher, None);

    let chunks = split_photo_caption_chunks(photo.caption, photo.parse_mode);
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

    send_photo_with_retry(
        client,
        &photo_url,
        token,
        &target,
        &first_photo,
        &mut cancel,
    )
    .await?;

    // Send overflow continuation chunks cleanly as follow-up sendMessage calls.
    if chunks.len() > 1 {
        send_overflow_chunks(
            client,
            &msg_url,
            token,
            &target,
            &chunks,
            photo,
            &mut cancel,
        )
        .await?;
    }

    Ok("Telegram 图文推送成功".to_string())
}
