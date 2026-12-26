use super::super::error::{handle_telegram_response, redact_bot_token, TelegramSendError};
use super::super::routing::ResolvedTelegramTarget;
use super::payload::{
    build_rich_message_json, build_rich_message_multipart, TelegramRichDocumentPayload,
};
use crate::integrations::http::{send_measured_deferred, CancelSignal, IntegrationTarget};
use reqwest::Client;
use serde_json::json;
use std::time::Duration;
use uuid::Uuid;

pub(super) async fn post_telegram_rich_document_once(
    client: &Client,
    url: &str,
    token: &str,
    target: &ResolvedTelegramTarget,
    doc: &TelegramRichDocumentPayload<'_>,
    cancel: &mut CancelSignal<'_>,
) -> std::result::Result<(), TelegramSendError> {
    if cancel.is_cancelled() {
        return Err(TelegramSendError::Cancelled);
    }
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

    let send_res = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(TelegramSendError::Cancelled),
        res = send_measured_deferred(IntegrationTarget::Telegram, req) => res,
    };
    let (resp, pending_metric) = send_res.map_err(|e| {
        TelegramSendError::Transient(redact_bot_token(&e.without_url().to_string(), token))
    })?;
    handle_telegram_response("sendRichMessage", resp, pending_metric, token, cancel).await
}
