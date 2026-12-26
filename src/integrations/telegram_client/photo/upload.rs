use super::super::error::{handle_telegram_response, redact_bot_token, TelegramSendError};
use super::super::routing::ResolvedTelegramTarget;
use super::multipart::{build_telegram_photo_multipart, TelegramPhotoPayload};
use crate::integrations::http::{send_measured_deferred, CancelSignal, IntegrationTarget};
use reqwest::Client;
use std::time::Duration;
use uuid::Uuid;

pub(super) async fn post_telegram_photo_once(
    client: &Client,
    url: &str,
    token: &str,
    target: &ResolvedTelegramTarget,
    photo: &TelegramPhotoPayload<'_>,
    cancel: &mut CancelSignal<'_>,
) -> std::result::Result<(), TelegramSendError> {
    if cancel.is_cancelled() {
        return Err(TelegramSendError::Cancelled);
    }
    let boundary = format!("----StrmFlowTg{}", Uuid::new_v4().simple());
    let multipart_body = build_telegram_photo_multipart(&boundary, target, photo);
    let req = client
        .post(url)
        .timeout(Duration::from_secs(25))
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={}", boundary),
        )
        .body(multipart_body);
    let send_res = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(TelegramSendError::Cancelled),
        res = send_measured_deferred(IntegrationTarget::Telegram, req) => res,
    };
    let (resp, pending_metric) = send_res.map_err(|e| {
        let safe_err = redact_bot_token(&e.without_url().to_string(), token);
        tracing::warn!(
            endpoint = "sendPhoto",
            error = %safe_err,
            "Telegram API request failed"
        );
        TelegramSendError::Transient(safe_err)
    })?;
    handle_telegram_response("sendPhoto", resp, pending_metric, token, cancel).await
}
