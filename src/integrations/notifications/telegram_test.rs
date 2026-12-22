use crate::models::TelegramChannelConfig;
use anyhow::Result;
use reqwest::Client;

use super::super::emby_dashboard::fetch_cached_image_url;
use super::super::http::IntegrationTarget;
use super::super::telegram_client::{
    send_telegram_rich_document, send_telegram_rich_message, send_telegram_rich_photo,
    TelegramPhotoPayload, TelegramRichDocumentPayload,
};
use super::super::telegram_fmt::{
    build_emby_event_inline_keyboard, build_generic_event_inline_keyboard,
    build_sync_event_inline_keyboard, build_telegram_studio_samples,
    downgrade_rich_html_to_legacy_html, format_tree_summary_plain, render_emby_telegram_html,
    render_emby_telegram_markdown_v2, render_emby_telegram_rich_html, render_generic_telegram_html,
    render_generic_telegram_markdown_v2, render_generic_telegram_rich_html,
    render_sync_telegram_html, render_sync_telegram_markdown_v2, render_sync_telegram_rich_html,
    render_test_telegram_message, TelegramFormatMode, TelegramStudioSample,
};
use super::super::IntegrationDispatcher;
use super::dispatch::telegram_format_mode;
use super::formatting::format_emby_plain_content;

pub(crate) async fn send_telegram(
    dispatcher: &IntegrationDispatcher,
    client: &Client,
    tg: &TelegramChannelConfig,
    text: &str,
) -> Result<String> {
    send_telegram_rich_message(dispatcher, client, tg, "test", text, None, None).await
}

pub(crate) async fn send_telegram_test(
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

fn studio_sample_cover_spec(is_movie: bool, is_poster_style: bool) -> (&'static str, &'static str) {
    match (is_movie, is_poster_style) {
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
    }
}

struct StudioEmbyDelivery<'a> {
    eff_event: &'a str,
    sample_label: &'a str,
    caption: &'a str,
    parse_mode: Option<&'static str>,
    reply_markup: Option<&'a serde_json::Value>,
    inline_photo: Option<(&'a [u8], &'static str)>,
    photo_suffix: &'static str,
    text_suffix: &'static str,
    photo_warn_msg: &'static str,
}

async fn send_studio_emby_photo_or_message(
    dispatcher: &IntegrationDispatcher,
    client: &Client,
    eff_tg: &TelegramChannelConfig,
    delivery: StudioEmbyDelivery<'_>,
) -> Result<String> {
    if let Some((photo_bytes, photo_ctype)) = delivery.inline_photo {
        match send_telegram_rich_photo(
            dispatcher,
            client,
            eff_tg,
            delivery.eff_event,
            &TelegramPhotoPayload {
                caption: delivery.caption,
                parse_mode: delivery.parse_mode,
                reply_markup: delivery.reply_markup,
                photo_bytes,
                photo_content_type: photo_ctype,
            },
        )
        .await
        {
            Ok(m) => {
                return Ok(format!(
                    "{}（{} · {}）",
                    m, delivery.sample_label, delivery.photo_suffix
                ))
            }
            Err(err) if !err.allows_format_fallback() => return Err(err.into_anyhow()),
            Err(err) => {
                tracing::warn!(
                    error = %err.into_anyhow(),
                    "{}",
                    delivery.photo_warn_msg
                );
            }
        }
    }
    let m = send_telegram_rich_message(
        dispatcher,
        client,
        eff_tg,
        delivery.eff_event,
        delivery.caption,
        delivery.parse_mode,
        delivery.reply_markup,
    )
    .await?;
    Ok(format!(
        "{}（{} · {}）",
        m, delivery.sample_label, delivery.text_suffix
    ))
}

async fn send_telegram_studio_sync_test(
    dispatcher: &IntegrationDispatcher,
    client: &Client,
    eff_tg: &TelegramChannelConfig,
    eff_event: &str,
    sample: &TelegramStudioSample,
    mode: TelegramFormatMode,
) -> Result<String> {
    let stats = sample
        .sync_stats
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("同步测试样例缺少统计数据"))?;
    let reply_markup =
        build_sync_event_inline_keyboard(eff_tg, eff_event, stats, &sample.sync_events);
    if mode.is_rich() {
        let rich_body =
            render_sync_telegram_rich_html(eff_tg, eff_event, stats, &sample.sync_events);
        let doc = TelegramRichDocumentPayload {
            is_markdown: false,
            content: &rich_body,
            reply_markup: reply_markup.as_ref(),
            inline_photo: None,
        };
        match send_telegram_rich_document(dispatcher, client, eff_tg, eff_event, &doc).await {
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
                    eff_tg,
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
            render_sync_telegram_markdown_v2(eff_tg, eff_event, stats, &sample.sync_events),
            Some("MarkdownV2"),
        ),
        _ => (
            render_sync_telegram_html(eff_tg, eff_event, stats, &sample.sync_events),
            Some("HTML"),
        ),
    };
    let m = send_telegram_rich_message(
        dispatcher,
        client,
        eff_tg,
        eff_event,
        &payload,
        pm,
        reply_markup.as_ref(),
    )
    .await?;
    Ok(format!("{}（{} · 普通消息）", m, sample.label))
}

async fn send_telegram_studio_emby_test(
    dispatcher: &IntegrationDispatcher,
    client: &Client,
    eff_tg: &TelegramChannelConfig,
    eff_event: &str,
    sample: &TelegramStudioSample,
    mode: TelegramFormatMode,
) -> Result<String> {
    let card = sample
        .emby_card
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("Emby 测试样例缺失"))?;
    let reply_markup = build_emby_event_inline_keyboard(eff_tg, card);
    let is_poster_style = eff_tg
        .emby_poster_style
        .trim()
        .eq_ignore_ascii_case("poster");
    let (sample_cover_key, sample_cover_url) =
        studio_sample_cover_spec(sample.scenario == "movie", is_poster_style);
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
        let rich_body = render_emby_telegram_rich_html(eff_tg, card, inline_photo.is_some());
        let doc = TelegramRichDocumentPayload {
            is_markdown: false,
            content: &rich_body,
            reply_markup: reply_markup.as_ref(),
            inline_photo,
        };
        match send_telegram_rich_document(dispatcher, client, eff_tg, eff_event, &doc).await {
            Ok(m) => return Ok(format!("{}（{} · Rich）", m, sample.label)),
            Err(err) if !err.allows_format_fallback() => return Err(err.into_anyhow()),
            Err(err) => {
                tracing::warn!(
                    error = %err.into_anyhow(),
                    "Studio Rich Emby test failed, falling back to downgraded HTML"
                );
                let fallback = downgrade_rich_html_to_legacy_html(&rich_body);
                return send_studio_emby_photo_or_message(
                    dispatcher,
                    client,
                    eff_tg,
                    StudioEmbyDelivery {
                        eff_event,
                        sample_label: sample.label,
                        caption: &fallback,
                        parse_mode: Some("HTML"),
                        reply_markup: reply_markup.as_ref(),
                        inline_photo,
                        photo_suffix: "已降级图文",
                        text_suffix: "已降级普通消息",
                        photo_warn_msg:
                            "Studio downgraded Emby sendPhoto failed, falling back to sendMessage",
                    },
                )
                .await;
            }
        }
    }
    let (payload, pm) = match mode {
        TelegramFormatMode::Plain => (format_emby_plain_content(card), None),
        TelegramFormatMode::MarkdownV2 => (
            render_emby_telegram_markdown_v2(eff_tg, card),
            Some("MarkdownV2"),
        ),
        _ => (render_emby_telegram_html(eff_tg, card), Some("HTML")),
    };
    send_studio_emby_photo_or_message(
        dispatcher,
        client,
        eff_tg,
        StudioEmbyDelivery {
            eff_event,
            sample_label: sample.label,
            caption: &payload,
            parse_mode: pm,
            reply_markup: reply_markup.as_ref(),
            inline_photo,
            photo_suffix: "普通图文",
            text_suffix: "普通消息",
            photo_warn_msg: "Studio standard Emby sendPhoto failed, falling back to sendMessage",
        },
    )
    .await
}

async fn send_telegram_studio_generic_test(
    dispatcher: &IntegrationDispatcher,
    client: &Client,
    eff_tg: &TelegramChannelConfig,
    eff_event: &str,
    sample: &TelegramStudioSample,
    mode: TelegramFormatMode,
) -> Result<String> {
    let reply_markup = build_generic_event_inline_keyboard(
        eff_tg,
        eff_event,
        &sample.generic_title,
        &sample.generic_content,
    );
    if mode.is_rich() {
        let rich_body = render_generic_telegram_rich_html(
            eff_tg,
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
        match send_telegram_rich_document(dispatcher, client, eff_tg, eff_event, &doc).await {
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
                    eff_tg,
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
                eff_tg,
                eff_event,
                &sample.generic_title,
                &sample.generic_content,
            ),
            Some("MarkdownV2"),
        ),
        _ => (
            render_generic_telegram_html(
                eff_tg,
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
        eff_tg,
        eff_event,
        &payload,
        pm,
        reply_markup.as_ref(),
    )
    .await?;
    Ok(format!("{}（{} · 普通消息）", m, sample.label))
}

/// Sends a live test notification for a specific Studio event + scenario using an unsaved draft template.
pub(crate) async fn send_telegram_studio_test(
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
            send_telegram_studio_sync_test(dispatcher, client, &eff_tg, eff_event, sample, mode)
                .await
        }
        "emby_event" => {
            send_telegram_studio_emby_test(dispatcher, client, &eff_tg, eff_event, sample, mode)
                .await
        }
        _ => {
            send_telegram_studio_generic_test(dispatcher, client, &eff_tg, eff_event, sample, mode)
                .await
        }
    }
}
