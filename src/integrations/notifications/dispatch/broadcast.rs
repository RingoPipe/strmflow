use super::super::custom::send_custom_notify;
use super::super::formatting::{format_emby_plain_content, EmbyMediaNotifyCard};
use super::routing::{
    is_custom_notify_eligible, is_telegram_eligible, is_wechat_eligible, telegram_format_mode,
};
use super::telegram::{
    dispatch_telegram_emby_notification, dispatch_telegram_generic_notification,
    dispatch_telegram_sync_notification, EmbyTelegramFallback,
};
use crate::integrations::telegram_fmt::{
    build_emby_event_inline_keyboard_with_mp, format_tree_summary_plain,
    render_emby_telegram_html_with_mp, render_emby_telegram_markdown_v2_with_mp,
    strip_telegram_html, strip_telegram_markdown_v2, MpNamingTemplates, TelegramFormatMode,
};
use crate::integrations::wechat::{
    build_wechat_emby_payload_with_mp, build_wechat_generic_payload, build_wechat_sync_payload,
    send_wechat_payload,
};
use crate::integrations::{DispatchReport, IntegrationDispatcher};
use crate::models::{AppConfig, DownstreamChangeEvent, SyncExecutionStats};
use reqwest::Client;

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
    let tg_eligible = is_telegram_eligible(tg, category, &[&full_text]);
    let wc = &cfg.wechat;
    let wc_eligible = is_wechat_eligible(wc, category, &full_text);
    let cm = &cfg.custom_notify;
    let cm_eligible = is_custom_notify_eligible(cm, category);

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
    let tg_eligible = is_telegram_eligible(tg, category, &[&plain_full]);
    let wc = &cfg.wechat;
    let wc_eligible = is_wechat_eligible(wc, category, &plain_full);
    let cm = &cfg.custom_notify;
    let cm_eligible = is_custom_notify_eligible(cm, category);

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

    let tg_eligible = is_telegram_eligible(tg, "emby_event", &[&plain_full, &tg_visible_caption]);
    let wc = &cfg.wechat;
    let wc_eligible = is_wechat_eligible(wc, "emby_event", &plain_full);
    let cm = &cfg.custom_notify;
    let cm_eligible = is_custom_notify_eligible(cm, "emby_event");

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
