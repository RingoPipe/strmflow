use crate::models::{
    AppConfig, CustomMessageNotifyConfig, DownstreamChangeEvent, SyncExecutionStats,
    TelegramChannelConfig,
};
use crate::outbound::truncate_body_for_log;
use anyhow::{anyhow, bail, Result};
use regex::Regex;
use reqwest::Client;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

#[cfg(test)]
use super::http::normalize_base_url;
use super::http::{attach_custom_headers, send_measured, validate_target_url, IntegrationTarget};
use super::wechat::send_wechat;
use super::IntegrationDispatcher;

/// Builds a Symedia-style grouped tree summary message for realtime/batch STRM updates
pub(super) fn format_tree_summary(
    title: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
) -> String {
    let mut lines = vec![
        title.to_string(),
        format!(
            "任务：{}（模式：{}，耗时：{}ms）",
            stats.task_name, stats.mode, stats.duration_ms
        ),
        format!(
            "统计：+{} STRM | -{} STRM | 整目录直删 {} | 元数据 +{} / -{}",
            stats.strm_created,
            stats.strm_deleted,
            stats.folders_fast_deleted,
            stats.meta_downloaded,
            stats.meta_deleted_or_gc
        ),
    ];

    let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for ev in events.iter().take(30) {
        let p = Path::new(&ev.local_path);
        let dir_label = p
            .parent()
            .and_then(|d| d.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "根目录".to_string());
        let item_name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| ev.local_path.clone());
        let tag = match ev.action.as_str() {
            "create" => "[新增]",
            "delete" => "[删除]",
            "wash_upgrade" => "[洗版]",
            _ => "[变更]",
        };
        grouped
            .entry(dir_label)
            .or_default()
            .push(format!("  {} {}", tag, item_name));
    }

    if !grouped.is_empty() {
        lines.push("变更明细：".to_string());
        for (folder, items) in grouped.into_iter().take(8) {
            lines.push(folder);
            for it in items.into_iter().take(6) {
                lines.push(it);
            }
        }
    }
    lines.join("\n")
}

pub(super) fn hit_filter_words(text: &str, filter_words: &str) -> bool {
    for line in filter_words
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Ok(re) = Regex::new(line) {
            if re.is_match(text) {
                return true;
            }
        } else if text.contains(line) {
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

pub(super) async fn broadcast_notification(
    dispatcher: &IntegrationDispatcher,
    cfg: &AppConfig,
    proxy_client: &Client,
    category: &str,
    title: &str,
    content: &str,
) -> Vec<String> {
    let full_text = format!("{}\n{}", title, content);

    let tg = &cfg.telegram;
    let tg_eligible = should_dispatch_category(
        category,
        tg.enabled,
        tg.notify_realtime_strm,
        tg.notify_sync_task,
        tg.notify_circuit_breaker,
        tg.notify_emby_event,
    ) && !tg.bot_token.trim().is_empty()
        && !tg.chat_id.trim().is_empty()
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
        let cli = if tg.use_google_proxy {
            proxy_client
        } else {
            &dispatcher.lan_client
        };
        Some(match send_telegram(dispatcher, cli, tg, &full_text).await {
            Ok(m) => m,
            Err(e) => format!("Telegram 发送失败: {}", e),
        })
    };

    let wc_fut = async {
        if !wc_eligible {
            return None;
        }
        Some(match send_wechat(dispatcher, wc, &full_text).await {
            Ok(m) => m,
            Err(e) => format!("企业微信发送失败: {}", e),
        })
    };

    let cm_fut = async {
        if !cm_eligible {
            return None;
        }
        Some(
            match send_custom_notify(dispatcher, cm, title, content).await {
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
    #[cfg(test)]
    let api_base = normalize_base_url(
        dispatcher
            .telegram_api_base
            .as_deref()
            .unwrap_or("https://api.telegram.org"),
    );
    #[cfg(not(test))]
    let api_base = {
        let _ = dispatcher;
        "https://api.telegram.org"
    };

    let url = format!("{}/bot{}/sendMessage", api_base, tg.bot_token.trim());
    let req = client
        .post(&url)
        .timeout(Duration::from_secs(20))
        .json(&json!({
            "chat_id": tg.chat_id.trim(),
            "text": text,
            "disable_web_page_preview": true
        }));
    let resp = send_measured(IntegrationTarget::Telegram, req)
        .await
        .map_err(|e| anyhow!("Telegram 请求失败: {}", e.without_url()))?;
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        tracing::warn!(
            status = status.as_u16(),
            body_snippet = %truncate_body_for_log(&body, 256),
            "Telegram notification returned non-success status"
        );
        bail!("Telegram 推送失败 (HTTP {})", status.as_u16());
    }
    Ok("Telegram 消息推送成功".to_string())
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
    validate_target_url(dispatcher, IntegrationTarget::CustomNotify, &escaped_url)?;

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
        .map_err(|e| e.without_url())?;
    let status = r.status();
    if !status.is_success() {
        let body = r.text().await.unwrap_or_default();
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
    Ok(format!("{} 推送成功", cm.name))
}
