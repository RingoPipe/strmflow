use super::super::super::custom::send_custom_notify;
use super::super::routing::{is_custom_notify_eligible, is_telegram_eligible, is_wechat_eligible};
use super::super::telegram::dispatch_telegram_sync_notification;
use crate::integrations::telegram_fmt::format_tree_summary_plain;
use crate::integrations::wechat::{build_wechat_sync_payload, send_wechat_payload};
use crate::integrations::IntegrationDispatcher;
use crate::models::{AppConfig, DownstreamChangeEvent, SyncExecutionStats};
use reqwest::Client;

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
