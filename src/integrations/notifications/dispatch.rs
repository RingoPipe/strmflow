use crate::models::{AppConfig, DownstreamChangeEvent, SyncExecutionStats, TelegramChannelConfig};
use regex::Regex;
use reqwest::Client;

use super::super::telegram_client::{
    send_telegram_rich_document, send_telegram_rich_message, send_telegram_rich_photo,
    TelegramPhotoPayload, TelegramRichDocumentPayload,
};
use super::super::telegram_fmt::{
    build_emby_event_inline_keyboard_with_mp, build_generic_event_inline_keyboard,
    build_sync_event_inline_keyboard_with_mp, downgrade_rich_html_to_legacy_html,
    format_tree_summary_plain, is_structured_telegram_category, render_emby_telegram_html_with_mp,
    render_emby_telegram_markdown_v2_with_mp, render_emby_telegram_rich_html_with_mp,
    render_emby_telegram_rich_markdown, render_generic_telegram_html,
    render_generic_telegram_markdown_v2, render_generic_telegram_rich_html,
    render_generic_telegram_rich_markdown, render_sync_telegram_html_with_mp,
    render_sync_telegram_markdown_v2_with_mp, render_sync_telegram_rich_html_with_mp,
    render_sync_telegram_rich_markdown_with_mp, strip_telegram_html, strip_telegram_markdown_v2,
    MpNamingTemplates, TelegramFormatMode,
};
use super::super::wechat::{
    build_wechat_emby_payload_with_mp, build_wechat_generic_payload, build_wechat_sync_payload,
    send_wechat_payload,
};
use super::super::{DispatchReport, IntegrationDispatcher};
use super::custom::send_custom_notify;
use super::formatting::{format_emby_plain_content, EmbyMediaNotifyCard};

pub(crate) fn hit_filter_words(text: &str, filter_words: &str) -> bool {
    for token in filter_words
        .split(['\n', ';', '；'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Ok(re) = Regex::new(token) {
            if re.is_match(text) {
                return true;
            }
        } else if text.contains(token) {
            return true;
        }
    }
    false
}

fn should_dispatch_category(
    category: &str,
    enabled: bool,
    notify_realtime_strm: bool,
    notify_sync_task: bool,
    notify_circuit_breaker: bool,
    notify_emby_event: bool,
) -> bool {
    if category == "test" {
        return true;
    }
    enabled
        && match category {
            "realtime_strm" => notify_realtime_strm,
            "sync_task" => notify_sync_task,
            "circuit_breaker" => notify_circuit_breaker,
            "emby_event" => notify_emby_event,
            _ => true,
        }
}

fn telegram_effective_chat_id<'a>(tg: &'a TelegramChannelConfig, category: &str) -> &'a str {
    tg.category_routes
        .get(category)
        .map(|r| r.chat_id.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| tg.chat_id.trim())
}

pub(super) fn telegram_format_mode(tg: &TelegramChannelConfig) -> TelegramFormatMode {
    TelegramFormatMode::from_config(&tg.parse_mode)
}

async fn dispatch_telegram_generic_notification(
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

async fn dispatch_telegram_sync_notification(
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

struct EmbyTelegramFallback<'a> {
    mode: TelegramFormatMode,
    mp: MpNamingTemplates<'a>,
    caption: String,
    parse_mode: Option<&'static str>,
    reply_markup: Option<serde_json::Value>,
}

async fn dispatch_telegram_emby_notification(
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

pub(crate) async fn broadcast_notification_report(
    dispatcher: &IntegrationDispatcher,
    cfg: &AppConfig,
    proxy_client: &Client,
    category: &str,
    title: &str,
    content: &str,
) -> DispatchReport {
    let trimmed_title = title.trim();
    let trimmed_content = content.trim();
    let full_text = if trimmed_title.is_empty() || trimmed_content.starts_with(trimmed_title) {
        trimmed_content.to_string()
    } else {
        format!("{}\n{}", trimmed_title, trimmed_content)
    };

    let tg = &cfg.telegram;
    let tg_eligible = should_dispatch_category(
        category,
        tg.enabled,
        tg.notify_realtime_strm,
        tg.notify_sync_task,
        tg.notify_circuit_breaker,
        tg.notify_emby_event,
    ) && !tg.bot_token.trim().is_empty()
        && !telegram_effective_chat_id(tg, category).is_empty()
        && (category == "test" || !hit_filter_words(&full_text, &tg.filter_words));

    let wc = &cfg.wechat;
    let wc_eligible = should_dispatch_category(
        category,
        wc.enabled,
        wc.notify_realtime_strm,
        wc.notify_sync_task,
        wc.notify_circuit_breaker,
        wc.notify_emby_event,
    ) && (category == "test" || !hit_filter_words(&full_text, &wc.filter_words));

    let cm = &cfg.custom_notify;
    let cm_eligible = (category == "test" || cm.enabled) && !cm.url.trim().is_empty();

    let tg_fut = async {
        if !tg_eligible {
            return None;
        }
        Some(
            dispatch_telegram_generic_notification(
                dispatcher,
                proxy_client,
                tg,
                category,
                title,
                content,
                &full_text,
            )
            .await,
        )
    };

    let wc_fut = async {
        if !wc_eligible {
            return None;
        }
        let payload = build_wechat_generic_payload(wc, category, title, content, &full_text);
        Some(
            send_wechat_payload(dispatcher, wc, &payload)
                .await
                .map_err(|e| format!("企业微信发送失败: {}", e)),
        )
    };

    let cm_fut = async {
        if !cm_eligible {
            return None;
        }
        Some(
            send_custom_notify(dispatcher, cm, title, content)
                .await
                .map_err(|e| format!("自定义通知发送失败: {}", e)),
        )
    };

    let (tg_res, wc_res, cm_res) = tokio::join!(tg_fut, wc_fut, cm_fut);
    let mut report = DispatchReport::default();
    for outcome in [tg_res, wc_res, cm_res].into_iter().flatten() {
        match outcome {
            Ok(msg) => report.record_success(msg),
            Err(err) => report.record_failure(err),
        }
    }
    report
}

pub(crate) async fn broadcast_notification(
    dispatcher: &IntegrationDispatcher,
    cfg: &AppConfig,
    proxy_client: &Client,
    category: &str,
    title: &str,
    content: &str,
) -> Vec<String> {
    broadcast_notification_report(dispatcher, cfg, proxy_client, category, title, content)
        .await
        .into_logs()
}

pub(crate) async fn broadcast_sync_notification(
    dispatcher: &IntegrationDispatcher,
    cfg: &AppConfig,
    proxy_client: &Client,
    category: &str,
    title: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
) -> Vec<String> {
    let plain_body = format_tree_summary_plain("", stats, events);
    let plain_full = if title.trim().is_empty() {
        plain_body.clone()
    } else {
        format!("{}\n{}", title.trim(), plain_body)
    };

    let tg = &cfg.telegram;
    let tg_eligible = should_dispatch_category(
        category,
        tg.enabled,
        tg.notify_realtime_strm,
        tg.notify_sync_task,
        tg.notify_circuit_breaker,
        tg.notify_emby_event,
    ) && !tg.bot_token.trim().is_empty()
        && !telegram_effective_chat_id(tg, category).is_empty()
        && (category == "test" || !hit_filter_words(&plain_full, &tg.filter_words));

    let wc = &cfg.wechat;
    let wc_eligible = should_dispatch_category(
        category,
        wc.enabled,
        wc.notify_realtime_strm,
        wc.notify_sync_task,
        wc.notify_circuit_breaker,
        wc.notify_emby_event,
    ) && (category == "test" || !hit_filter_words(&plain_full, &wc.filter_words));

    let cm = &cfg.custom_notify;
    let cm_eligible = (category == "test" || cm.enabled) && !cm.url.trim().is_empty();

    let tg_fut = async {
        if !tg_eligible {
            return None;
        }
        Some(
            dispatch_telegram_sync_notification(
                dispatcher,
                cfg,
                proxy_client,
                category,
                stats,
                events,
                &plain_full,
            )
            .await,
        )
    };

    let wc_fut = async {
        if !wc_eligible {
            return None;
        }
        let payload = build_wechat_sync_payload(wc, category, stats, events, &plain_full);
        Some(match send_wechat_payload(dispatcher, wc, &payload).await {
            Ok(m) => m,
            Err(e) => format!("企业微信发送失败: {}", e),
        })
    };

    let cm_fut = async {
        if !cm_eligible {
            return None;
        }
        Some(
            match send_custom_notify(dispatcher, cm, title, &plain_body).await {
                Ok(m) => m,
                Err(e) => format!("自定义通知发送失败: {}", e),
            },
        )
    };

    let (tg_res, wc_res, cm_res) = tokio::join!(tg_fut, wc_fut, cm_fut);
    [tg_res, wc_res, cm_res].into_iter().flatten().collect()
}

pub(crate) async fn broadcast_emby_media_notification(
    dispatcher: &IntegrationDispatcher,
    cfg: &AppConfig,
    proxy_client: &Client,
    card: &EmbyMediaNotifyCard,
) -> Vec<String> {
    let title = "Emby 新媒体入库通知";
    let plain_content = format_emby_plain_content(card);
    let plain_full = format!("{}\n{}", title, plain_content);
    let tg = &cfg.telegram;
    let mp = MpNamingTemplates::from_config(&cfg.moviepilot);
    let mode = telegram_format_mode(tg);
    let (tg_caption, tg_parse_mode) = match mode {
        TelegramFormatMode::MarkdownV2 => (
            render_emby_telegram_markdown_v2_with_mp(tg, card, mp),
            Some("MarkdownV2"),
        ),
        TelegramFormatMode::Plain => (plain_full.clone(), None),
        _ => (
            render_emby_telegram_html_with_mp(tg, card, mp),
            Some("HTML"),
        ),
    };
    let tg_visible_caption = match tg_parse_mode {
        Some("HTML") => strip_telegram_html(&tg_caption),
        Some("MarkdownV2") => strip_telegram_markdown_v2(&tg_caption),
        _ => tg_caption.clone(),
    };
    let reply_markup = build_emby_event_inline_keyboard_with_mp(tg, card, mp);

    let tg_eligible = should_dispatch_category(
        "emby_event",
        tg.enabled,
        tg.notify_realtime_strm,
        tg.notify_sync_task,
        tg.notify_circuit_breaker,
        tg.notify_emby_event,
    ) && !tg.bot_token.trim().is_empty()
        && !telegram_effective_chat_id(tg, "emby_event").is_empty()
        && !hit_filter_words(&plain_full, &tg.filter_words)
        && !hit_filter_words(&tg_visible_caption, &tg.filter_words);

    let wc = &cfg.wechat;
    let wc_eligible = should_dispatch_category(
        "emby_event",
        wc.enabled,
        wc.notify_realtime_strm,
        wc.notify_sync_task,
        wc.notify_circuit_breaker,
        wc.notify_emby_event,
    ) && !hit_filter_words(&plain_full, &wc.filter_words);

    let cm = &cfg.custom_notify;
    let cm_eligible = cm.enabled && !cm.url.trim().is_empty();

    let tg_fut = async {
        if !tg_eligible {
            return None;
        }
        Some(
            dispatch_telegram_emby_notification(
                dispatcher,
                proxy_client,
                tg,
                card,
                EmbyTelegramFallback {
                    mode,
                    mp,
                    caption: tg_caption,
                    parse_mode: tg_parse_mode,
                    reply_markup,
                },
            )
            .await,
        )
    };

    let wc_fut = async {
        if !wc_eligible {
            return None;
        }
        let payload =
            build_wechat_emby_payload_with_mp(wc, card, &plain_full, Some(&cfg.moviepilot));
        Some(match send_wechat_payload(dispatcher, wc, &payload).await {
            Ok(m) => m,
            Err(e) => format!("企业微信发送失败: {}", e),
        })
    };

    let cm_fut = async {
        if !cm_eligible {
            return None;
        }
        Some(
            match send_custom_notify(dispatcher, cm, title, &plain_content).await {
                Ok(m) => m,
                Err(e) => format!("自定义通知发送失败: {}", e),
            },
        )
    };

    let (tg_res, wc_res, cm_res) = tokio::join!(tg_fut, wc_fut, cm_fut);
    [tg_res, wc_res, cm_res].into_iter().flatten().collect()
}
