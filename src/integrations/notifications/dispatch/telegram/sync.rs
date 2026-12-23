use super::super::routing::telegram_format_mode;
use super::delivery::{
    format_telegram_error, has_custom_rich_template, select_telegram_client,
    try_send_rich_document, RichDeliveryOutcome,
};
use crate::integrations::telegram_client::{
    send_telegram_rich_message, TelegramRichDocumentPayload,
};
use crate::integrations::telegram_fmt::{
    build_sync_event_inline_keyboard_with_mp, downgrade_rich_html_to_legacy_html,
    render_sync_telegram_html_with_mp, render_sync_telegram_markdown_v2_with_mp,
    render_sync_telegram_rich_html_with_mp, render_sync_telegram_rich_markdown_with_mp,
    MpNamingTemplates, TelegramFormatMode,
};
use crate::integrations::IntegrationDispatcher;
use crate::models::{AppConfig, DownstreamChangeEvent, SyncExecutionStats};
use reqwest::Client;

pub(in super::super) async fn dispatch_telegram_sync_notification(
    dispatcher: &IntegrationDispatcher,
    cfg: &AppConfig,
    proxy_client: &Client,
    category: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
    plain_full: &str,
) -> String {
    let tg = &cfg.telegram;
    let cli = select_telegram_client(dispatcher, proxy_client, tg);
    let mode = telegram_format_mode(tg);
    let mp = MpNamingTemplates::from_config(&cfg.moviepilot);
    let reply_markup = build_sync_event_inline_keyboard_with_mp(tg, category, stats, events, mp);
    if mode.is_rich() {
        let rich_body = if mode == TelegramFormatMode::RichMarkdown {
            render_sync_telegram_rich_markdown_with_mp(tg, category, stats, events, mp)
        } else {
            render_sync_telegram_rich_html_with_mp(tg, category, stats, events, mp)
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
            "Telegram sendRichMessage failed for sync event, falling back to standard HTML",
        )
        .await
        {
            RichDeliveryOutcome::Sent(m) | RichDeliveryOutcome::Fatal(m) => return m,
            RichDeliveryOutcome::Fallback => {
                if mode == TelegramFormatMode::RichHtml && has_custom_rich_template(tg, category) {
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
                    .unwrap_or_else(format_telegram_error);
                }
            }
        }
    }
    let (payload_text, parse_mode) = match mode {
        TelegramFormatMode::MarkdownV2 => (
            render_sync_telegram_markdown_v2_with_mp(tg, category, stats, events, mp),
            Some("MarkdownV2"),
        ),
        TelegramFormatMode::Plain => (plain_full.to_string(), None),
        _ => (
            render_sync_telegram_html_with_mp(tg, category, stats, events, mp),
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
    .unwrap_or_else(format_telegram_error)
}
