mod error;
mod message;
mod photo;
mod rich_document;
mod routing;

#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub(crate) use error::TelegramSendError;
pub(crate) use message::send_telegram_rich_message;
pub(crate) use photo::{send_telegram_rich_photo, TelegramPhotoPayload};
pub(crate) use rich_document::{send_telegram_rich_document, TelegramRichDocumentPayload};
#[allow(unused_imports)]
pub(crate) use routing::{
    resolve_target_for_category, resolve_telegram_api_base, ResolvedTelegramTarget,
    DEFAULT_TELEGRAM_API_BASE,
};
