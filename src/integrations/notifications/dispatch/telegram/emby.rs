use super::super::super::formatting::EmbyMediaNotifyCard;
use super::delivery::{
    format_telegram_error, has_custom_rich_template, select_telegram_client,
    try_send_rich_document, RichDeliveryOutcome,
};
use crate::integrations::telegram_client::{
    send_telegram_rich_message, send_telegram_rich_photo, TelegramPhotoPayload,
    TelegramRichDocumentPayload,
};
use crate::integrations::telegram_fmt::{
    downgrade_rich_html_to_legacy_html, render_emby_telegram_rich_html_with_mp,
    render_emby_telegram_rich_markdown, MpNamingTemplates, TelegramFormatMode,
};
use crate::integrations::IntegrationDispatcher;
use crate::models::TelegramChannelConfig;
use reqwest::Client;

pub(in super::super) struct EmbyTelegramFallback<'a> {
    pub(in super::super) mode: TelegramFormatMode,
    pub(in super::super) mp: MpNamingTemplates<'a>,
    pub(in super::super) caption: String,
    pub(in super::super) parse_mode: Option<&'static str>,
    pub(in super::super) reply_markup: Option<serde_json::Value>,
}

pub(in super::super) async fn dispatch_telegram_emby_notification(
    dispatcher: &IntegrationDispatcher,
    proxy_client: &Client,
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
    mut fallback: EmbyTelegramFallback<'_>,
) -> String {
    let cli = select_telegram_client(dispatcher, proxy_client, tg);
    if fallback.mode.is_rich() {
        let inline_photo = card
            .poster_bytes
            .as_deref()
            .filter(|b| !b.is_empty())
            .map(|b| (b, card.poster_content_type.unwrap_or("image/jpeg")));
        let rich_body = if fallback.mode == TelegramFormatMode::RichMarkdown {
            render_emby_telegram_rich_markdown(tg, card, inline_photo.is_some())
        } else {
            render_emby_telegram_rich_html_with_mp(tg, card, inline_photo.is_some(), fallback.mp)
        };
        let doc = TelegramRichDocumentPayload {
            is_markdown: fallback.mode == TelegramFormatMode::RichMarkdown,
            content: &rich_body,
            reply_markup: fallback.reply_markup.as_ref(),
            inline_photo,
        };
        match try_send_rich_document(
            dispatcher,
            cli,
            tg,
            "emby_event",
            &doc,
            "Telegram sendRichMessage failed for Emby card, falling back to sendPhoto/sendMessage",
        )
        .await
        {
            RichDeliveryOutcome::Sent(m) | RichDeliveryOutcome::Fatal(m) => return m,
            RichDeliveryOutcome::Fallback => {
                if fallback.mode == TelegramFormatMode::RichHtml
                    && has_custom_rich_template(tg, "emby_event")
                {
                    let downgraded = downgrade_rich_html_to_legacy_html(&rich_body);
                    if !downgraded.trim().is_empty() {
                        fallback.caption = downgraded;
                        fallback.parse_mode = Some("HTML");
                    }
                }
            }
        }
    }
    if let Some(photo_bytes) = card.poster_bytes.as_deref().filter(|b| !b.is_empty()) {
        let ctype = card.poster_content_type.unwrap_or("image/jpeg");
        match send_telegram_rich_photo(
            dispatcher,
            cli,
            tg,
            "emby_event",
            &TelegramPhotoPayload {
                caption: &fallback.caption,
                parse_mode: fallback.parse_mode,
                reply_markup: fallback.reply_markup.as_ref(),
                photo_bytes,
                photo_content_type: ctype,
            },
        )
        .await
        {
            Ok(m) => return m,
            Err(err) if !err.allows_format_fallback() => {
                // Never fall back to sendMessage on rate-limiting or transient transport errors.
                return format_telegram_error(err.into_anyhow());
            }
            Err(err) => {
                tracing::warn!(
                    error = %err.into_anyhow(),
                    "Telegram sendPhoto failed, falling back to sendMessage"
                );
            }
        }
    }
    send_telegram_rich_message(
        dispatcher,
        cli,
        tg,
        "emby_event",
        &fallback.caption,
        fallback.parse_mode,
        fallback.reply_markup.as_ref(),
    )
    .await
    .unwrap_or_else(format_telegram_error)
}
