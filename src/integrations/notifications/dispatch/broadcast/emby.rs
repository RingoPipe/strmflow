use super::super::super::custom::send_custom_notify;
use super::super::super::formatting::{format_emby_plain_content, EmbyMediaNotifyCard};
use super::super::routing::{
    is_custom_notify_eligible, is_telegram_eligible, is_wechat_eligible, telegram_format_mode,
};
use super::super::telegram::{dispatch_telegram_emby_notification, EmbyTelegramFallback};
use crate::integrations::telegram_fmt::{
    build_emby_event_inline_keyboard_with_mp, render_emby_telegram_html_with_mp,
    render_emby_telegram_markdown_v2_with_mp, strip_telegram_html, strip_telegram_markdown_v2,
    MpNamingTemplates, TelegramFormatMode,
};
use crate::integrations::wechat::{build_wechat_emby_payload_with_mp, send_wechat_payload};
use crate::integrations::IntegrationDispatcher;
use crate::models::AppConfig;
use reqwest::Client;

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
