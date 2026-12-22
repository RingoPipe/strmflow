use super::super::formatting::EmbyMediaNotifyCard;
use super::routing::telegram_format_mode;
use crate::integrations::telegram_client::{
    send_telegram_rich_document, send_telegram_rich_message, send_telegram_rich_photo,
    TelegramPhotoPayload, TelegramRichDocumentPayload,
};
use crate::integrations::telegram_fmt::{
    build_generic_event_inline_keyboard, build_sync_event_inline_keyboard_with_mp,
    downgrade_rich_html_to_legacy_html, is_structured_telegram_category,
    render_emby_telegram_rich_html_with_mp, render_emby_telegram_rich_markdown,
    render_generic_telegram_html, render_generic_telegram_markdown_v2,
    render_generic_telegram_rich_html, render_generic_telegram_rich_markdown,
    render_sync_telegram_html_with_mp, render_sync_telegram_markdown_v2_with_mp,
    render_sync_telegram_rich_html_with_mp, render_sync_telegram_rich_markdown_with_mp,
    MpNamingTemplates, TelegramFormatMode,
};
use crate::integrations::IntegrationDispatcher;
use crate::models::{AppConfig, DownstreamChangeEvent, SyncExecutionStats, TelegramChannelConfig};
use reqwest::Client;

pub(super) async fn dispatch_telegram_generic_notification(
    dispatcher: &IntegrationDispatcher,
    proxy_client: &Client,
    tg: &TelegramChannelConfig,
    category: &str,
    title: &str,
    content: &str,
    full_text: &str,
) -> std::result::Result<String, String> {
    let cli = if tg.use_google_proxy {
        proxy_client
    } else {
        &dispatcher.lan_client
    };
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
        match send_telegram_rich_document(dispatcher, cli, tg, category, &doc).await {
            Ok(m) => return Ok(m),
            Err(err) if !err.allows_format_fallback() => {
                return Err(format!("Telegram 发送失败: {}", err.into_anyhow()));
            }
            Err(err) => {
                tracing::warn!(
                    error = %err.into_anyhow(),
                    "Telegram sendRichMessage failed, falling back to downgraded HTML sendMessage"
                );
                if mode == TelegramFormatMode::RichHtml
                    && !is_structured_telegram_category(category)
                    && tg
                        .custom_rich_templates
                        .get(category)
                        .is_some_and(|s| !s.trim().is_empty())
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
                    .map_err(|e| format!("Telegram 发送失败: {}", e));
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
    .map_err(|e| format!("Telegram 发送失败: {}", e))
}

pub(super) async fn dispatch_telegram_sync_notification(
    dispatcher: &IntegrationDispatcher,
    cfg: &AppConfig,
    proxy_client: &Client,
    category: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
    plain_full: &str,
) -> String {
    let tg = &cfg.telegram;
    let cli = if tg.use_google_proxy {
        proxy_client
    } else {
        &dispatcher.lan_client
    };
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
        match send_telegram_rich_document(dispatcher, cli, tg, category, &doc).await {
            Ok(m) => return m,
            Err(err) if !err.allows_format_fallback() => {
                return format!("Telegram 发送失败: {}", err.into_anyhow());
            }
            Err(err) => {
                tracing::warn!(
                    error = %err.into_anyhow(),
                    "Telegram sendRichMessage failed for sync event, falling back to standard HTML"
                );
                if mode == TelegramFormatMode::RichHtml
                    && tg
                        .custom_rich_templates
                        .get(category)
                        .is_some_and(|s| !s.trim().is_empty())
                {
                    let downgraded = downgrade_rich_html_to_legacy_html(&rich_body);
                    return match send_telegram_rich_message(
                        dispatcher,
                        cli,
                        tg,
                        category,
                        &downgraded,
                        Some("HTML"),
                        reply_markup.as_ref(),
                    )
                    .await
                    {
                        Ok(m) => m,
                        Err(e) => format!("Telegram 发送失败: {}", e),
                    };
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
    match send_telegram_rich_message(
        dispatcher,
        cli,
        tg,
        category,
        &payload_text,
        parse_mode,
        reply_markup.as_ref(),
    )
    .await
    {
        Ok(m) => m,
        Err(e) => format!("Telegram 发送失败: {}", e),
    }
}

pub(super) struct EmbyTelegramFallback<'a> {
    pub(super) mode: TelegramFormatMode,
    pub(super) mp: MpNamingTemplates<'a>,
    pub(super) caption: String,
    pub(super) parse_mode: Option<&'static str>,
    pub(super) reply_markup: Option<serde_json::Value>,
}

pub(super) async fn dispatch_telegram_emby_notification(
    dispatcher: &IntegrationDispatcher,
    proxy_client: &Client,
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
    mut fallback: EmbyTelegramFallback<'_>,
) -> String {
    let cli = if tg.use_google_proxy {
        proxy_client
    } else {
        &dispatcher.lan_client
    };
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
        match send_telegram_rich_document(dispatcher, cli, tg, "emby_event", &doc).await {
            Ok(m) => return m,
            Err(err) if !err.allows_format_fallback() => {
                return format!("Telegram 发送失败: {}", err.into_anyhow());
            }
            Err(err) => {
                tracing::warn!(
                    error = %err.into_anyhow(),
                    "Telegram sendRichMessage failed for Emby card, falling back to sendPhoto/sendMessage"
                );
                if fallback.mode == TelegramFormatMode::RichHtml
                    && tg
                        .custom_rich_templates
                        .get("emby_event")
                        .is_some_and(|s| !s.trim().is_empty())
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
                return format!("Telegram 发送失败: {}", err.into_anyhow());
            }
            Err(err) => {
                tracing::warn!(
                    error = %err.into_anyhow(),
                    "Telegram sendPhoto failed, falling back to sendMessage"
                );
            }
        }
    }
    match send_telegram_rich_message(
        dispatcher,
        cli,
        tg,
        "emby_event",
        &fallback.caption,
        fallback.parse_mode,
        fallback.reply_markup.as_ref(),
    )
    .await
    {
        Ok(m) => m,
        Err(e) => format!("Telegram 发送失败: {}", e),
    }
}
