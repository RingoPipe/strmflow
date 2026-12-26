use super::super::photo::{photo_extension_for_content_type, safe_photo_content_type};
use super::super::routing::ResolvedTelegramTarget;
use crate::integrations::telegram_fmt::{
    split_telegram_html_chunks, split_telegram_markdown_v2_chunks, TELEGRAM_RICH_SAFE_CHARS,
};
use serde_json::{json, Value};

pub(crate) struct TelegramRichDocumentPayload<'a> {
    pub is_markdown: bool,
    pub content: &'a str,
    pub reply_markup: Option<&'a Value>,
    pub inline_photo: Option<(&'a [u8], &'a str)>,
}

pub(in super::super) fn build_rich_message_json(
    payload: &TelegramRichDocumentPayload<'_>,
) -> Value {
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

pub(in super::super) fn build_rich_message_multipart(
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
    let safe_ctype = safe_photo_content_type(photo_content_type);
    body.extend_from_slice(format!("Content-Type: {}\r\n\r\n", safe_ctype).as_bytes());
    body.extend_from_slice(photo_bytes);
    body.extend_from_slice(b"\r\n");
    body.extend_from_slice(format!("--{}--\r\n", boundary).as_bytes());
    body
}
