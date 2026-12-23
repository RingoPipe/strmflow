use super::super::routing::telegram_format_mode;
use super::delivery::{
    format_telegram_error, has_custom_rich_template, select_telegram_client,
    try_send_rich_document, RichDeliveryOutcome,
};
use crate::integrations::telegram_client::{
    send_telegram_rich_message, TelegramRichDocumentPayload,
};
use crate::integrations::telegram_fmt::{
    build_generic_event_inline_keyboard, downgrade_rich_html_to_legacy_html,
    is_structured_telegram_category, render_generic_telegram_html,
    render_generic_telegram_markdown_v2, render_generic_telegram_rich_html,
    render_generic_telegram_rich_markdown, TelegramFormatMode,
};
use crate::integrations::IntegrationDispatcher;
use crate::models::TelegramChannelConfig;
use reqwest::Client;

pub(in super::super) async fn dispatch_telegram_generic_notification(
    dispatcher: &IntegrationDispatcher,
    proxy_client: &Client,
    tg: &TelegramChannelConfig,
    category: &str,
    title: &str,
    content: &str,
    full_text: &str,
) -> std::result::Result<String, String> {
    let cli = select_telegram_client(dispatcher, proxy_client, tg);
    let mode = telegram_format_mode(tg);
    let reply_markup = build_generic_event_inline_keyboard(tg, category, title, content);
    if mode.is_rich() {
        let rich_body = if mode == TelegramFormatMode::RichMarkdown {
            render_generic_telegram_rich_markdown(category, title, content)
        } else {
            render_generic_telegram_rich_html(tg, category, title, content)
        };
        let doc = TelegramRichDocumentPayload {
            is_markdown: mode == TelegramFormatMode::RichMarkdown,
            content: &rich_body,
            reply_markup: reply_markup.as_ref(),
            inline_photo: None,
        };
        match try_send_rich_document(
            dispatcher,
            cli,
            tg,
            category,
            &doc,
            "Telegram sendRichMessage failed, falling back to downgraded HTML sendMessage",
        )
        .await
        {
            RichDeliveryOutcome::Sent(m) => return Ok(m),
            RichDeliveryOutcome::Fatal(err) => return Err(err),
            RichDeliveryOutcome::Fallback => {
                if mode == TelegramFormatMode::RichHtml
                    && !is_structured_telegram_category(category)
                    && has_custom_rich_template(tg, category)
                {
                    let downgraded = downgrade_rich_html_to_legacy_html(&rich_body);
                    return send_telegram_rich_message(
                        dispatcher,
                        cli,
                        tg,
                        category,
                        &downgraded,
                        Some("HTML"),
                        reply_markup.as_ref(),
                    )
                    .await
                    .map_err(format_telegram_error);
                }
            }
        }
    }
    let (payload_text, parse_mode) = match mode {
        TelegramFormatMode::MarkdownV2 => (
            render_generic_telegram_markdown_v2(tg, category, title, content),
            Some("MarkdownV2"),
        ),
        TelegramFormatMode::Plain => (full_text.to_string(), None),
        _ => (
            render_generic_telegram_html(tg, category, title, content),
            Some("HTML"),
        ),
    };
    send_telegram_rich_message(
        dispatcher,
        cli,
        tg,
        category,
        &payload_text,
        parse_mode,
        reply_markup.as_ref(),
    )
    .await
    .map_err(format_telegram_error)
}
