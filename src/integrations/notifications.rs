use crate::models::{
    AppConfig, CustomMessageNotifyConfig, DownstreamChangeEvent, SyncExecutionStats,
    TelegramChannelConfig,
};
use crate::outbound::truncate_body_for_log;
use anyhow::{anyhow, bail, Result};
use chrono::Local;
use regex::Regex;
use reqwest::Client;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;
use uuid::Uuid;

#[cfg(test)]
use super::http::normalize_base_url;
use super::http::{attach_custom_headers, send_measured, validate_target_url, IntegrationTarget};
use super::wechat::send_wechat;
use super::IntegrationDispatcher;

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
    pub poster_bytes: Option<Vec<u8>>,
    pub poster_content_type: Option<&'static str>,
}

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

fn format_emby_rating(rating: f64) -> Option<String> {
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

fn build_emby_header_parts(card: &EmbyMediaNotifyCard) -> (&'static str, &'static str, String) {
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

pub(super) async fn broadcast_emby_media_notification(
    dispatcher: &IntegrationDispatcher,
    cfg: &AppConfig,
    proxy_client: &Client,
    card: &EmbyMediaNotifyCard,
) -> Vec<String> {
    let title = "Emby 新媒体入库通知";
    let plain_content = format_emby_plain_content(card);
    let plain_full = format!("{}\n{}", title, plain_content);
    let md_caption = format_emby_telegram_markdown(card);

    let tg = &cfg.telegram;
    let tg_eligible = should_dispatch_category(
        "emby_event",
        tg.enabled,
        tg.notify_realtime_strm,
        tg.notify_sync_task,
        tg.notify_circuit_breaker,
        tg.notify_emby_event,
    ) && !tg.bot_token.trim().is_empty()
        && !tg.chat_id.trim().is_empty()
        && !hit_filter_words(&plain_full, &tg.filter_words)
        && !hit_filter_words(&md_caption, &tg.filter_words);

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
        if let Some(photo_bytes) = card.poster_bytes.as_deref().filter(|b| !b.is_empty()) {
            let ctype = card.poster_content_type.unwrap_or("image/jpeg");
            match send_telegram_photo(dispatcher, cli, tg, &md_caption, photo_bytes, ctype).await {
                Ok(m) => return Some(m),
                Err(err) => {
                    tracing::warn!(
                        error = %err,
                        "Telegram sendPhoto failed, falling back to sendMessage"
                    );
                }
            }
        }
        match send_telegram_with_mode(dispatcher, cli, tg, &md_caption, Some("Markdown")).await {
            Ok(m) => Some(m),
            Err(_) => Some(
                match send_telegram(dispatcher, cli, tg, &plain_full).await {
                    Ok(m) => m,
                    Err(e) => format!("Telegram 发送失败: {}", e),
                },
            ),
        }
    };

    let wc_fut = async {
        if !wc_eligible {
            return None;
        }
        Some(match send_wechat(dispatcher, wc, &plain_full).await {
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

fn resolve_telegram_api_base(dispatcher: &IntegrationDispatcher) -> &str {
    #[cfg(test)]
    {
        normalize_base_url(
            dispatcher
                .telegram_api_base
                .as_deref()
                .unwrap_or("https://api.telegram.org"),
        )
    }
    #[cfg(not(test))]
    {
        let _ = dispatcher;
        "https://api.telegram.org"
    }
}

pub(super) async fn send_telegram(
    dispatcher: &IntegrationDispatcher,
    client: &Client,
    tg: &TelegramChannelConfig,
    text: &str,
) -> Result<String> {
    send_telegram_with_mode(dispatcher, client, tg, text, None).await
}

async fn send_telegram_with_mode(
    dispatcher: &IntegrationDispatcher,
    client: &Client,
    tg: &TelegramChannelConfig,
    text: &str,
    parse_mode: Option<&str>,
) -> Result<String> {
    let api_base = resolve_telegram_api_base(dispatcher);
    let url = format!("{}/bot{}/sendMessage", api_base, tg.bot_token.trim());
    let mut payload = json!({
        "chat_id": tg.chat_id.trim(),
        "text": text,
        "disable_web_page_preview": true
    });
    if let Some(mode) = parse_mode {
        payload["parse_mode"] = json!(mode);
    }
    let req = client
        .post(&url)
        .timeout(Duration::from_secs(20))
        .json(&payload);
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

fn photo_extension_for_content_type(content_type: &str) -> &'static str {
    match content_type {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "jpg",
    }
}

fn build_telegram_photo_multipart(
    boundary: &str,
    chat_id: &str,
    caption: &str,
    photo_bytes: &[u8],
    photo_content_type: &str,
) -> Vec<u8> {
    let ext = photo_extension_for_content_type(photo_content_type);
    let mut body = Vec::with_capacity(photo_bytes.len() + caption.len() + 512);
    let fields = [
        ("chat_id", chat_id),
        ("caption", caption),
        ("parse_mode", "Markdown"),
    ];
    for (name, val) in fields {
        body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{}\"\r\n\r\n", name).as_bytes(),
        );
        body.extend_from_slice(val.as_bytes());
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
    body.extend_from_slice(
        format!(
            "Content-Disposition: form-data; name=\"photo\"; filename=\"poster.{}\"\r\n",
            ext
        )
        .as_bytes(),
    );
    body.extend_from_slice(format!("Content-Type: {}\r\n\r\n", photo_content_type).as_bytes());
    body.extend_from_slice(photo_bytes);
    body.extend_from_slice(b"\r\n");
    body.extend_from_slice(format!("--{}--\r\n", boundary).as_bytes());
    body
}

pub(super) async fn send_telegram_photo(
    dispatcher: &IntegrationDispatcher,
    client: &Client,
    tg: &TelegramChannelConfig,
    caption: &str,
    photo_bytes: &[u8],
    photo_content_type: &str,
) -> Result<String> {
    let api_base = resolve_telegram_api_base(dispatcher);
    let url = format!("{}/bot{}/sendPhoto", api_base, tg.bot_token.trim());
    let boundary = format!("----StrmFlowTg{}", Uuid::new_v4().simple());
    let multipart_body = build_telegram_photo_multipart(
        &boundary,
        tg.chat_id.trim(),
        caption,
        photo_bytes,
        photo_content_type,
    );
    let req = client
        .post(&url)
        .timeout(Duration::from_secs(25))
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={}", boundary),
        )
        .body(multipart_body);
    let resp = send_measured(IntegrationTarget::Telegram, req)
        .await
        .map_err(|e| anyhow!("Telegram sendPhoto 请求失败: {}", e.without_url()))?;
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        tracing::warn!(
            status = status.as_u16(),
            body_snippet = %truncate_body_for_log(&body, 256),
            "Telegram sendPhoto returned non-success status"
        );
        bail!("Telegram 图文推送失败 (HTTP {})", status.as_u16());
    }
    Ok("Telegram 图文推送成功".to_string())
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
