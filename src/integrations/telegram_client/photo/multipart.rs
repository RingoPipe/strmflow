use super::super::routing::ResolvedTelegramTarget;
use serde_json::Value;

pub(crate) struct TelegramPhotoPayload<'a> {
    pub caption: &'a str,
    pub parse_mode: Option<&'a str>,
    pub reply_markup: Option<&'a Value>,
    pub photo_bytes: &'a [u8],
    pub photo_content_type: &'a str,
}

pub(in super::super) fn safe_photo_content_type(content_type: &str) -> &'static str {
    match content_type.trim() {
        "image/png" => "image/png",
        "image/webp" => "image/webp",
        "image/gif" => "image/gif",
        _ => "image/jpeg",
    }
}

pub(in super::super) fn photo_extension_for_content_type(content_type: &str) -> &'static str {
    match content_type.trim() {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "jpg",
    }
}

pub(in super::super) fn build_telegram_photo_multipart(
    boundary: &str,
    target: &ResolvedTelegramTarget,
    photo: &TelegramPhotoPayload<'_>,
) -> Vec<u8> {
    let ext = photo_extension_for_content_type(photo.photo_content_type);
    let mut body = Vec::with_capacity(photo.photo_bytes.len() + photo.caption.len() + 768);
    let mut fields: Vec<(&str, String)> = vec![
        ("chat_id", target.chat_id.clone()),
        ("caption", photo.caption.to_string()),
    ];
    if let Some(mode) = photo.parse_mode {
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
    if let Some(markup) = photo.reply_markup {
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
    let safe_ctype = safe_photo_content_type(photo.photo_content_type);
    body.extend_from_slice(format!("Content-Type: {}\r\n\r\n", safe_ctype).as_bytes());
    body.extend_from_slice(photo.photo_bytes);
    body.extend_from_slice(b"\r\n");
    body.extend_from_slice(format!("--{}--\r\n", boundary).as_bytes());
    body
}
