mod dispatch;
mod payload;
mod transport;

pub(crate) use dispatch::send_telegram_rich_document;
pub(crate) use payload::TelegramRichDocumentPayload;
#[allow(unused_imports)]
pub(super) use payload::{build_rich_message_json, build_rich_message_multipart};
