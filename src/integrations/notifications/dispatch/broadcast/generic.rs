use super::super::super::custom::send_custom_notify;
use super::super::routing::{is_custom_notify_eligible, is_telegram_eligible, is_wechat_eligible};
use super::super::telegram::dispatch_telegram_generic_notification;
use crate::integrations::wechat::{build_wechat_generic_payload, send_wechat_payload};
use crate::integrations::{DispatchReport, IntegrationDispatcher};
use crate::models::AppConfig;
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
