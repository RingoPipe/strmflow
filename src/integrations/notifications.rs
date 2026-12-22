use crate::models::{
    AppConfig, CustomMessageNotifyConfig, DownstreamChangeEvent, SyncExecutionStats,
    TelegramChannelConfig,
};
use crate::outbound::truncate_body_for_log;
use anyhow::{bail, Result};
#[cfg(test)]
use chrono::Local;
use regex::Regex;
use reqwest::Client;
use std::time::Duration;

use super::emby_dashboard::fetch_cached_image_url;
use super::http::{
    attach_custom_headers, drain_and_discard, read_bounded_text, send_measured,
    validate_target_url, IntegrationTarget, MAX_CONTROL_RESPONSE_BYTES, MAX_DRAIN_BYTES,
};
use super::telegram_client::{
    send_telegram_rich_document, send_telegram_rich_message, send_telegram_rich_photo,
    TelegramPhotoPayload, TelegramRichDocumentPayload,
};
use super::telegram_fmt::{
    build_emby_event_inline_keyboard, build_emby_event_inline_keyboard_with_mp,
    build_generic_event_inline_keyboard, build_sync_event_inline_keyboard,
    build_sync_event_inline_keyboard_with_mp, build_telegram_studio_samples,
    downgrade_rich_html_to_legacy_html, format_tree_summary_plain, is_structured_telegram_category,
    render_emby_telegram_html, render_emby_telegram_html_with_mp, render_emby_telegram_markdown_v2,
    render_emby_telegram_markdown_v2_with_mp, render_emby_telegram_rich_html,
    render_emby_telegram_rich_html_with_mp, render_emby_telegram_rich_markdown,
    render_generic_telegram_html, render_generic_telegram_markdown_v2,
    render_generic_telegram_rich_html, render_generic_telegram_rich_markdown,
    render_sync_telegram_html, render_sync_telegram_html_with_mp, render_sync_telegram_markdown_v2,
    render_sync_telegram_markdown_v2_with_mp, render_sync_telegram_rich_html,
    render_sync_telegram_rich_html_with_mp, render_sync_telegram_rich_markdown_with_mp,
    render_test_telegram_message, strip_telegram_html, strip_telegram_markdown_v2,
    MpNamingTemplates, TelegramFormatMode,
};
use super::wechat::{
    build_wechat_emby_payload_with_mp, build_wechat_generic_payload, build_wechat_sync_payload,
    send_wechat_payload,
};
use super::{DispatchReport, IntegrationDispatcher};

#[cfg(test)]
const TELEGRAM_CAPTION_MAX_CHARS: usize = 1024;
const TELEGRAM_OVERVIEW_MAX_CHARS: usize = 240;

#[derive(Debug, Clone, Default)]
pub struct EmbyMediaNotifyCard {
    pub media_kind: String, // "movie" | "episode" | "series" | "other"
    pub title: String,
    pub episode_label: String, // e.g. "S01 E09" or "S01 E05-E12"
    pub year: Option<u32>,
    pub rating: Option<f64>,
    pub library_name: String,
    pub tmdb_id: String,
    pub imdb_id: String,
    pub overview: String,
    pub item_path: String,
    pub public_link: String,
    pub timestamp: String,
    pub item_id: String,
    pub series_id: String,
    pub season_number: Option<u32>,
    pub episode_numbers: Vec<u32>,
    pub resolution: String,
    pub media_source: String,
    pub video_codec: String,
    pub hdr_range: String,
    pub bit_depth: String,
    pub audio_codec: String,
    pub release_group: String,
    pub language: String,
    pub suppress_path_spec_fallback: bool,
    pub poster_bytes: Option<Vec<u8>>,
    pub poster_content_type: Option<&'static str>,
}

#[cfg(test)]
pub(crate) fn escape_telegram_markdown(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '*' | '_' | '`' | '[' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn truncate_chars_with_ellipsis(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    let count = trimmed.chars().count();
    if count <= max_chars {
        return trimmed.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let prefix: String = trimmed.chars().take(keep).collect();
    format!("{}...", prefix.trim_end())
}

pub(crate) fn format_emby_rating(rating: f64) -> Option<String> {
    if !rating.is_finite() || rating <= 0.0 {
        return None;
    }
    let rounded = (rating * 10.0).round() / 10.0;
    if (rounded.fract()).abs() < 1e-6 {
        Some(format!("{:.0}/10", rounded))
    } else {
        Some(format!("{:.1}/10", rounded))
    }
}

pub(crate) fn build_emby_header_parts(
    card: &EmbyMediaNotifyCard,
) -> (&'static str, &'static str, String) {
    let title = if card.title.trim().is_empty() {
        "未知媒体"
    } else {
        card.title.trim()
    };
    match card.media_kind.as_str() {
        "movie" => {
            let label = match card.year {
                Some(y) if y > 0 => format!("{} ({})", title, y),
                _ => title.to_string(),
            };
            ("🎬", "电影", label)
        }
        "episode" | "series" => {
            let label = if card.episode_label.trim().is_empty() {
                title.to_string()
            } else {
                format!("{} {}", title, card.episode_label.trim())
            };
            ("📺", "剧集", label)
        }
        _ => ("📺", "媒体", title.to_string()),
    }
}

#[cfg(test)]
pub(crate) fn format_emby_telegram_markdown(card: &EmbyMediaNotifyCard) -> String {
    let (icon, kind_cn, header_name) = build_emby_header_parts(card);
    let ts = if card.timestamp.trim().is_empty() {
        Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
    } else {
        card.timestamp.trim().to_string()
    };
    let mut lines = vec![format!(
        "*{} 新入库 {} {}*",
        icon,
        kind_cn,
        escape_telegram_markdown(&header_name)
    )];
    if let Some(score) = card.rating.and_then(format_emby_rating) {
        lines.push(format!("⭐ 评分：{}", score));
    }
    lines.push(format!("📚 类型：{}", kind_cn));
    if !card.library_name.trim().is_empty() {
        lines.push(format!(
            "📂 媒体库：{}",
            escape_telegram_markdown(card.library_name.trim())
        ));
    }
    if !card.tmdb_id.trim().is_empty() {
        lines.push(format!(
            "🎬 TMDB ID：{}",
            escape_telegram_markdown(card.tmdb_id.trim())
        ));
    }
    if !card.imdb_id.trim().is_empty() {
        lines.push(format!(
            "🎞️ IMDB ID：{}",
            escape_telegram_markdown(card.imdb_id.trim())
        ));
    }
    lines.push(format!("🕒 时间：{}", escape_telegram_markdown(&ts)));
    if !card.public_link.trim().is_empty() {
        lines.push(format!(
            "🔗 播放入口：{}",
            escape_telegram_markdown(card.public_link.trim())
        ));
    }

    let base = lines.join("\n");
    let overview_raw = card.overview.trim();
    if overview_raw.is_empty() {
        return truncate_chars_with_ellipsis(&base, TELEGRAM_CAPTION_MAX_CHARS);
    }
    let overview_prefix = "\n\n📝 剧情：";
    let base_chars = base.chars().count() + overview_prefix.chars().count();
    let remaining = TELEGRAM_CAPTION_MAX_CHARS.saturating_sub(base_chars);
    if remaining < 12 {
        return truncate_chars_with_ellipsis(&base, TELEGRAM_CAPTION_MAX_CHARS);
    }
    let budget = remaining.min(TELEGRAM_OVERVIEW_MAX_CHARS);
    let escaped_overview =
        escape_telegram_markdown(&truncate_chars_with_ellipsis(overview_raw, budget));
    let full = format!("{}{}{}", base, overview_prefix, escaped_overview);
    if full.chars().count() <= TELEGRAM_CAPTION_MAX_CHARS {
        full
    } else {
        let safe_raw = truncate_chars_with_ellipsis(overview_raw, budget / 2);
        format!(
            "{}{}{}",
            base,
            overview_prefix,
            escape_telegram_markdown(&safe_raw)
        )
    }
}

pub(crate) fn format_emby_plain_content(card: &EmbyMediaNotifyCard) -> String {
    let (_, kind_cn, header_name) = build_emby_header_parts(card);
    let mut lines = vec![format!("名称：{}", header_name)];
    if !card.item_path.trim().is_empty() {
        lines.push(format!("路径：{}", card.item_path.trim()));
    }
    lines.push(format!("类型：{}", kind_cn));
    if let Some(score) = card.rating.and_then(format_emby_rating) {
        lines.push(format!("评分：{}", score));
    }
    if !card.library_name.trim().is_empty() {
        lines.push(format!("媒体库：{}", card.library_name.trim()));
    }
    if !card.tmdb_id.trim().is_empty() {
        lines.push(format!("TMDB ID：{}", card.tmdb_id.trim()));
    }
    if !card.imdb_id.trim().is_empty() {
        lines.push(format!("IMDB ID：{}", card.imdb_id.trim()));
    }
    if !card.public_link.trim().is_empty() {
        lines.push(format!("播放入口：{}", card.public_link.trim()));
    }
    if !card.overview.trim().is_empty() {
        lines.push(format!(
            "剧情：{}",
            truncate_chars_with_ellipsis(card.overview.trim(), TELEGRAM_OVERVIEW_MAX_CHARS)
        ));
    }
    lines.join("\n")
}

/// Builds a clean grouped tree summary message for realtime/batch STRM updates.
pub(super) fn format_tree_summary(
    title: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
) -> String {
    format_tree_summary_plain(title, stats, events)
}

pub(super) fn hit_filter_words(text: &str, filter_words: &str) -> bool {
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

fn telegram_format_mode(tg: &TelegramChannelConfig) -> TelegramFormatMode {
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

pub(super) async fn broadcast_notification_report(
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

pub(super) async fn broadcast_notification(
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

pub(super) async fn broadcast_sync_notification(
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
        let cli = if tg.use_google_proxy {
            proxy_client
        } else {
            &dispatcher.lan_client
        };
        let mode = telegram_format_mode(tg);
        let mp = MpNamingTemplates::from_config(&cfg.moviepilot);
        let reply_markup =
            build_sync_event_inline_keyboard_with_mp(tg, category, stats, events, mp);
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
                Ok(m) => return Some(m),
                Err(err) if !err.allows_format_fallback() => {
                    return Some(format!("Telegram 发送失败: {}", err.into_anyhow()));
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
                        return Some(
                            match send_telegram_rich_message(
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
                            },
                        );
                    }
                }
            }
        }
        let (payload_text, parse_mode) = match mode {
            TelegramFormatMode::MarkdownV2 => (
                render_sync_telegram_markdown_v2_with_mp(tg, category, stats, events, mp),
                Some("MarkdownV2"),
            ),
            TelegramFormatMode::Plain => (plain_full.clone(), None),
            _ => (
                render_sync_telegram_html_with_mp(tg, category, stats, events, mp),
                Some("HTML"),
            ),
        };
        Some(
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
            },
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

pub(super) async fn broadcast_emby_media_notification(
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
        let cli = if tg.use_google_proxy {
            proxy_client
        } else {
            &dispatcher.lan_client
        };
        let mut fallback_caption = tg_caption.clone();
        let mut fallback_parse_mode = tg_parse_mode;
        if mode.is_rich() {
            let inline_photo = card
                .poster_bytes
                .as_deref()
                .filter(|b| !b.is_empty())
                .map(|b| (b, card.poster_content_type.unwrap_or("image/jpeg")));
            let rich_body = if mode == TelegramFormatMode::RichMarkdown {
                render_emby_telegram_rich_markdown(tg, card, inline_photo.is_some())
            } else {
                render_emby_telegram_rich_html_with_mp(tg, card, inline_photo.is_some(), mp)
            };
            let doc = TelegramRichDocumentPayload {
                is_markdown: mode == TelegramFormatMode::RichMarkdown,
                content: &rich_body,
                reply_markup: reply_markup.as_ref(),
                inline_photo,
            };
            match send_telegram_rich_document(dispatcher, cli, tg, "emby_event", &doc).await {
                Ok(m) => return Some(m),
                Err(err) if !err.allows_format_fallback() => {
                    return Some(format!("Telegram 发送失败: {}", err.into_anyhow()));
                }
                Err(err) => {
                    tracing::warn!(
                        error = %err.into_anyhow(),
                        "Telegram sendRichMessage failed for Emby card, falling back to sendPhoto/sendMessage"
                    );
                    if mode == TelegramFormatMode::RichHtml
                        && tg
                            .custom_rich_templates
                            .get("emby_event")
                            .map(|s| !s.trim().is_empty())
                            .unwrap_or(false)
                    {
                        let downgraded = downgrade_rich_html_to_legacy_html(&rich_body);
                        if !downgraded.trim().is_empty() {
                            fallback_caption = downgraded;
                            fallback_parse_mode = Some("HTML");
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
                    caption: &fallback_caption,
                    parse_mode: fallback_parse_mode,
                    reply_markup: reply_markup.as_ref(),
                    photo_bytes,
                    photo_content_type: ctype,
                },
            )
            .await
            {
                Ok(m) => return Some(m),
                Err(err) if !err.allows_format_fallback() => {
                    // Never fall back to sendMessage on rate-limiting or transient transport errors.
                    return Some(format!("Telegram 发送失败: {}", err.into_anyhow()));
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
            &fallback_caption,
            fallback_parse_mode,
            reply_markup.as_ref(),
        )
        .await
        {
            Ok(m) => Some(m),
            Err(e) => Some(format!("Telegram 发送失败: {}", e)),
        }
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

pub(super) async fn send_telegram(
    dispatcher: &IntegrationDispatcher,
    client: &Client,
    tg: &TelegramChannelConfig,
    text: &str,
) -> Result<String> {
    send_telegram_rich_message(dispatcher, client, tg, "test", text, None, None).await
}

pub(super) async fn send_telegram_test(
    dispatcher: &IntegrationDispatcher,
    client: &Client,
    tg: &TelegramChannelConfig,
    title: &str,
    content: &str,
) -> Result<String> {
    let (mode, body) = render_test_telegram_message(tg, title, content);
    if mode.is_rich() {
        let doc = TelegramRichDocumentPayload {
            is_markdown: mode == TelegramFormatMode::RichMarkdown,
            content: &body,
            reply_markup: None,
            inline_photo: None,
        };
        match send_telegram_rich_document(dispatcher, client, tg, "test", &doc).await {
            Ok(m) => return Ok(m),
            Err(err) if !err.allows_format_fallback() => return Err(err.into_anyhow()),
            Err(err) => {
                tracing::warn!(
                    error = %err.into_anyhow(),
                    "Telegram sendRichMessage test failed, falling back to standard HTML test"
                );
                let mut fallback_tg = tg.clone();
                fallback_tg.parse_mode = "html".to_string();
                let (_, fallback_body) = render_test_telegram_message(&fallback_tg, title, content);
                return send_telegram_rich_message(
                    dispatcher,
                    client,
                    tg,
                    "test",
                    &fallback_body,
                    Some("HTML"),
                    None,
                )
                .await;
            }
        }
    }
    let parse_mode = match mode {
        TelegramFormatMode::MarkdownV2 => Some("MarkdownV2"),
        TelegramFormatMode::Plain => None,
        _ => Some("HTML"),
    };
    send_telegram_rich_message(dispatcher, client, tg, "test", &body, parse_mode, None).await
}

/// Sends a live test notification for a specific Studio event + scenario using an unsaved draft template.
pub(super) async fn send_telegram_studio_test(
    dispatcher: &IntegrationDispatcher,
    client: &Client,
    tg: &TelegramChannelConfig,
    event: &str,
    scenario: &str,
    mode_override: Option<&str>,
) -> Result<String> {
    let eff_event = match event.trim() {
        "realtime_strm" | "sync_task" | "emby_event" | "circuit_breaker" => event.trim(),
        _ => "realtime_strm",
    };
    let samples = build_telegram_studio_samples(eff_event);
    let sample = samples
        .iter()
        .find(|s| s.scenario == scenario.trim())
        .or_else(|| samples.first())
        .ok_or_else(|| anyhow::anyhow!("未找到对应测试场景样例"))?;

    let mut eff_tg = tg.clone();
    if let Some(m) = mode_override.map(str::trim).filter(|s| !s.is_empty()) {
        eff_tg.parse_mode = m.to_string();
    }
    let mode = telegram_format_mode(&eff_tg);

    match eff_event {
        "realtime_strm" | "sync_task" => {
            let stats = sample
                .sync_stats
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("同步测试样例缺少统计数据"))?;
            let reply_markup =
                build_sync_event_inline_keyboard(&eff_tg, eff_event, stats, &sample.sync_events);
            if mode.is_rich() {
                let rich_body =
                    render_sync_telegram_rich_html(&eff_tg, eff_event, stats, &sample.sync_events);
                let doc = TelegramRichDocumentPayload {
                    is_markdown: false,
                    content: &rich_body,
                    reply_markup: reply_markup.as_ref(),
                    inline_photo: None,
                };
                match send_telegram_rich_document(dispatcher, client, &eff_tg, eff_event, &doc)
                    .await
                {
                    Ok(m) => return Ok(format!("{}（{} · Rich）", m, sample.label)),
                    Err(err) if !err.allows_format_fallback() => return Err(err.into_anyhow()),
                    Err(err) => {
                        tracing::warn!(
                            error = %err.into_anyhow(),
                            "Studio Rich sync test failed, falling back to downgraded HTML"
                        );
                        let fallback = downgrade_rich_html_to_legacy_html(&rich_body);
                        let m = send_telegram_rich_message(
                            dispatcher,
                            client,
                            &eff_tg,
                            eff_event,
                            &fallback,
                            Some("HTML"),
                            reply_markup.as_ref(),
                        )
                        .await?;
                        return Ok(format!("{}（{} · 已降级普通消息）", m, sample.label));
                    }
                }
            }
            let (payload, pm) = match mode {
                TelegramFormatMode::Plain => (
                    format_tree_summary_plain("", stats, &sample.sync_events),
                    None,
                ),
                TelegramFormatMode::MarkdownV2 => (
                    render_sync_telegram_markdown_v2(
                        &eff_tg,
                        eff_event,
                        stats,
                        &sample.sync_events,
                    ),
                    Some("MarkdownV2"),
                ),
                _ => (
                    render_sync_telegram_html(&eff_tg, eff_event, stats, &sample.sync_events),
                    Some("HTML"),
                ),
            };
            let m = send_telegram_rich_message(
                dispatcher,
                client,
                &eff_tg,
                eff_event,
                &payload,
                pm,
                reply_markup.as_ref(),
            )
            .await?;
            Ok(format!("{}（{} · 普通消息）", m, sample.label))
        }
        "emby_event" => {
            let card = sample
                .emby_card
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("Emby 测试样例缺失"))?;
            let reply_markup = build_emby_event_inline_keyboard(&eff_tg, card);
            let is_poster_style = eff_tg
                .emby_poster_style
                .trim()
                .eq_ignore_ascii_case("poster");
            let is_movie = sample.scenario == "movie";
            let (sample_cover_key, sample_cover_url) = match (is_movie, is_poster_style) {
                (true, true) => (
                    "studio_sample|suzume|poster",
                    "https://image.tmdb.org/t/p/w780/vIeu8WysZrTSFb2uhPViKjX9EcC.jpg",
                ),
                (true, false) => (
                    "studio_sample|suzume|backdrop",
                    "https://image.tmdb.org/t/p/w1280/4tdV5AeojEdbvn6VpeQrbuDlmzs.jpg",
                ),
                (false, true) => (
                    "studio_sample|frieren|poster",
                    "https://image.tmdb.org/t/p/w780/dqZENchTd7lp5zht7BdlqM7RBhD.jpg",
                ),
                (false, false) => (
                    "studio_sample|frieren|backdrop",
                    "https://image.tmdb.org/t/p/w1280/rBOnrVlck7BIlGeWVlzYiZeg4l2.jpg",
                ),
            };
            let fetched_sample_photo = fetch_cached_image_url(
                dispatcher,
                client,
                IntegrationTarget::Tmdb,
                sample_cover_key,
                sample_cover_url,
            )
            .await
            .ok();
            let inline_photo = fetched_sample_photo
                .as_ref()
                .map(|(b, ct)| (b.as_slice(), *ct));

            if mode.is_rich() {
                let rich_body =
                    render_emby_telegram_rich_html(&eff_tg, card, inline_photo.is_some());
                let doc = TelegramRichDocumentPayload {
                    is_markdown: false,
                    content: &rich_body,
                    reply_markup: reply_markup.as_ref(),
                    inline_photo,
                };
                match send_telegram_rich_document(dispatcher, client, &eff_tg, eff_event, &doc)
                    .await
                {
                    Ok(m) => return Ok(format!("{}（{} · Rich）", m, sample.label)),
                    Err(err) if !err.allows_format_fallback() => return Err(err.into_anyhow()),
                    Err(err) => {
                        tracing::warn!(
                            error = %err.into_anyhow(),
                            "Studio Rich Emby test failed, falling back to downgraded HTML"
                        );
                        let fallback = downgrade_rich_html_to_legacy_html(&rich_body);
                        if let Some((photo_bytes, photo_ctype)) = inline_photo {
                            match send_telegram_rich_photo(
                                dispatcher,
                                client,
                                &eff_tg,
                                eff_event,
                                &TelegramPhotoPayload {
                                    caption: &fallback,
                                    parse_mode: Some("HTML"),
                                    reply_markup: reply_markup.as_ref(),
                                    photo_bytes,
                                    photo_content_type: photo_ctype,
                                },
                            )
                            .await
                            {
                                Ok(m) => {
                                    return Ok(format!("{}（{} · 已降级图文）", m, sample.label))
                                }
                                Err(photo_err) if !photo_err.allows_format_fallback() => {
                                    return Err(photo_err.into_anyhow());
                                }
                                Err(photo_err) => {
                                    tracing::warn!(
                                        error = %photo_err.into_anyhow(),
                                        "Studio downgraded Emby sendPhoto failed, falling back to sendMessage"
                                    );
                                }
                            }
                        }
                        let m = send_telegram_rich_message(
                            dispatcher,
                            client,
                            &eff_tg,
                            eff_event,
                            &fallback,
                            Some("HTML"),
                            reply_markup.as_ref(),
                        )
                        .await?;
                        return Ok(format!("{}（{} · 已降级普通消息）", m, sample.label));
                    }
                }
            }
            let (payload, pm) = match mode {
                TelegramFormatMode::Plain => (format_emby_plain_content(card), None),
                TelegramFormatMode::MarkdownV2 => (
                    render_emby_telegram_markdown_v2(&eff_tg, card),
                    Some("MarkdownV2"),
                ),
                _ => (render_emby_telegram_html(&eff_tg, card), Some("HTML")),
            };
            if let Some((photo_bytes, photo_ctype)) = inline_photo {
                match send_telegram_rich_photo(
                    dispatcher,
                    client,
                    &eff_tg,
                    eff_event,
                    &TelegramPhotoPayload {
                        caption: &payload,
                        parse_mode: pm,
                        reply_markup: reply_markup.as_ref(),
                        photo_bytes,
                        photo_content_type: photo_ctype,
                    },
                )
                .await
                {
                    Ok(m) => return Ok(format!("{}（{} · 普通图文）", m, sample.label)),
                    Err(err) if !err.allows_format_fallback() => return Err(err.into_anyhow()),
                    Err(err) => {
                        tracing::warn!(
                            error = %err.into_anyhow(),
                            "Studio standard Emby sendPhoto failed, falling back to sendMessage"
                        );
                    }
                }
            }
            let m = send_telegram_rich_message(
                dispatcher,
                client,
                &eff_tg,
                eff_event,
                &payload,
                pm,
                reply_markup.as_ref(),
            )
            .await?;
            Ok(format!("{}（{} · 普通消息）", m, sample.label))
        }
        _ => {
            let reply_markup = build_generic_event_inline_keyboard(
                &eff_tg,
                eff_event,
                &sample.generic_title,
                &sample.generic_content,
            );
            if mode.is_rich() {
                let rich_body = render_generic_telegram_rich_html(
                    &eff_tg,
                    eff_event,
                    &sample.generic_title,
                    &sample.generic_content,
                );
                let doc = TelegramRichDocumentPayload {
                    is_markdown: false,
                    content: &rich_body,
                    reply_markup: reply_markup.as_ref(),
                    inline_photo: None,
                };
                match send_telegram_rich_document(dispatcher, client, &eff_tg, eff_event, &doc)
                    .await
                {
                    Ok(m) => return Ok(format!("{}（{} · Rich）", m, sample.label)),
                    Err(err) if !err.allows_format_fallback() => return Err(err.into_anyhow()),
                    Err(err) => {
                        tracing::warn!(
                            error = %err.into_anyhow(),
                            "Studio Rich alert test failed, falling back to downgraded HTML"
                        );
                        let fallback = downgrade_rich_html_to_legacy_html(&rich_body);
                        let m = send_telegram_rich_message(
                            dispatcher,
                            client,
                            &eff_tg,
                            eff_event,
                            &fallback,
                            Some("HTML"),
                            reply_markup.as_ref(),
                        )
                        .await?;
                        return Ok(format!("{}（{} · 已降级普通消息）", m, sample.label));
                    }
                }
            }
            let (payload, pm) = match mode {
                TelegramFormatMode::Plain => (
                    format!("{}\n{}", sample.generic_title, sample.generic_content),
                    None,
                ),
                TelegramFormatMode::MarkdownV2 => (
                    render_generic_telegram_markdown_v2(
                        &eff_tg,
                        eff_event,
                        &sample.generic_title,
                        &sample.generic_content,
                    ),
                    Some("MarkdownV2"),
                ),
                _ => (
                    render_generic_telegram_html(
                        &eff_tg,
                        eff_event,
                        &sample.generic_title,
                        &sample.generic_content,
                    ),
                    Some("HTML"),
                ),
            };
            let m = send_telegram_rich_message(
                dispatcher,
                client,
                &eff_tg,
                eff_event,
                &payload,
                pm,
                reply_markup.as_ref(),
            )
            .await?;
            Ok(format!("{}（{} · 普通消息）", m, sample.label))
        }
    }
}

pub(super) async fn send_custom_notify(
    dispatcher: &IntegrationDispatcher,
    cm: &CustomMessageNotifyConfig,
    title: &str,
    content: &str,
) -> Result<String> {
    if cm.url.trim().is_empty() {
        bail!("未填写自定义通知 URL");
    }
    let escaped_url = cm
        .url
        .trim()
        .replace(
            "{{title}}",
            &url::form_urlencoded::byte_serialize(title.as_bytes()).collect::<String>(),
        )
        .replace(
            "{{content}}",
            &url::form_urlencoded::byte_serialize(content.as_bytes()).collect::<String>(),
        );
    if let Err(e) = validate_target_url(dispatcher, IntegrationTarget::CustomNotify, &escaped_url) {
        tracing::warn!(
            channel_name = %cm.name,
            error = %e,
            "Custom notify target URL validation failed"
        );
        return Err(e);
    }

    let req = if cm.method.eq_ignore_ascii_case("GET") {
        dispatcher.lan_client.get(&escaped_url)
    } else {
        let body = cm
            .body_template
            .replace("{{title}}", &title.replace('"', "\\\""))
            .replace(
                "{{content}}",
                &content.replace('\n', "\\n").replace('"', "\\\""),
            );
        dispatcher
            .lan_client
            .post(&escaped_url)
            .header("Content-Type", "application/json")
            .body(body)
    };
    let req = attach_custom_headers(req, &cm.headers).timeout(Duration::from_secs(15));
    let r = send_measured(IntegrationTarget::CustomNotify, req)
        .await
        .map_err(|e| {
            let safe_err = e.without_url();
            tracing::warn!(
                channel_name = %cm.name,
                error = %safe_err,
                "Custom notify request failed"
            );
            safe_err
        })?;
    let status = r.status();
    if !status.is_success() {
        let body = read_bounded_text(r, MAX_CONTROL_RESPONSE_BYTES)
            .await
            .unwrap_or_default();
        tracing::warn!(
            channel_name = %cm.name,
            status = status.as_u16(),
            body_snippet = %truncate_body_for_log(&body, 256),
            "Custom notify returned non-success status"
        );
        bail!(
            "自定义通知「{}」推送失败 (HTTP {})",
            cm.name,
            status.as_u16()
        );
    }
    drain_and_discard(r, MAX_DRAIN_BYTES).await;
    Ok(format!("{} 推送成功", cm.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::post, Json, Router};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[tokio::test]
    async fn test_broadcast_emby_filter_words_ignore_html_tags_and_match_visible_text() {
        let tg_hits = Arc::new(AtomicUsize::new(0));
        let app = Router::new().route(
            "/botTEST_TOKEN/sendMessage",
            post({
                let hits = Arc::clone(&tg_hits);
                move || async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    Json(json!({ "ok": true }))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dispatcher = IntegrationDispatcher::new()
            .unwrap()
            .with_telegram_api_base(format!("http://{}", addr));

        let mut cfg = AppConfig::default();
        cfg.telegram.enabled = true;
        cfg.telegram.notify_emby_event = true;
        cfg.telegram.bot_token = "TEST_TOKEN".to_string();
        cfg.telegram.chat_id = "12345".to_string();
        cfg.telegram.parse_mode = "html".to_string();
        cfg.telegram.use_google_proxy = false;
        cfg.telegram.filter_words = "code,href".to_string();

        let card = EmbyMediaNotifyCard {
            media_kind: "movie".to_string(),
            title: "Spirited Away".to_string(),
            library_name: "Movies".to_string(),
            tmdb_id: "129".to_string(),
            public_link: "https://emby.example.com".to_string(),
            item_id: "99".to_string(),
            ..Default::default()
        };

        let results =
            broadcast_emby_media_notification(&dispatcher, &cfg, &dispatcher.lan_client, &card)
                .await;
        assert_eq!(tg_hits.load(Ordering::SeqCst), 1);
        assert_eq!(results.len(), 1);

        cfg.telegram.filter_words = "Spirited".to_string();
        let filtered_results =
            broadcast_emby_media_notification(&dispatcher, &cfg, &dispatcher.lan_client, &card)
                .await;
        assert_eq!(tg_hits.load(Ordering::SeqCst), 1);
        assert!(filtered_results.is_empty());

        server_handle.abort();
    }
}
