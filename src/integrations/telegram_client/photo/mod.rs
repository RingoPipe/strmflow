mod dispatch;
mod multipart;
mod retry;
mod upload;

pub(crate) use dispatch::send_telegram_rich_photo;
#[cfg(test)]
pub(super) use multipart::build_telegram_photo_multipart;
pub(crate) use multipart::TelegramPhotoPayload;
pub(super) use multipart::{photo_extension_for_content_type, safe_photo_content_type};
