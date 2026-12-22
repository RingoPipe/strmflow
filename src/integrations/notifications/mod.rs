#![warn(clippy::too_many_lines)]

mod custom;
mod dispatch;
mod formatting;
mod telegram_test;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

pub use formatting::EmbyMediaNotifyCard;
pub(crate) use formatting::{
    build_emby_header_parts, format_emby_rating, truncate_chars_with_ellipsis,
};
#[cfg(test)]
pub(crate) use formatting::{escape_telegram_markdown, format_emby_telegram_markdown};

pub(super) use custom::send_custom_notify;
#[allow(unused_imports)]
pub(super) use dispatch::hit_filter_words;
pub(super) use dispatch::{
    broadcast_emby_media_notification, broadcast_notification, broadcast_notification_report,
    broadcast_sync_notification,
};
pub(super) use formatting::format_tree_summary;
pub(super) use telegram_test::{send_telegram, send_telegram_studio_test, send_telegram_test};
