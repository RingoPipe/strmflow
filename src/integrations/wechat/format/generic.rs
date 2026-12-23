use crate::models::WeChatChannelConfig;
use chrono::Local;

use super::super::body::WeChatPayload;
use super::wechat_mode_kind;

pub(in crate::integrations) fn build_wechat_generic_payload(
    wc: &WeChatChannelConfig,
    category: &str,
    title: &str,
    content: &str,
    plain_fallback: &str,
) -> WeChatPayload {
    let kind = wechat_mode_kind(wc);
    if kind == "text" {
        return WeChatPayload::Text(plain_fallback.to_string());
    }
    let icon = if category == "circuit_breaker" {
        "🚨"
    } else {
        "🔔"
    };
    let ts = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    if kind == "news" {
        return WeChatPayload::News {
            title: format!("{} {}", icon, title.trim()),
            description: content.trim().to_string(),
            url: wc.default_link_url.trim().to_string(),
            picurl: wc.default_pic_url.trim().to_string(),
        };
    }
    let color = if category == "circuit_breaker" {
        "warning"
    } else {
        "info"
    };
    let quoted = content
        .trim()
        .lines()
        .map(|l| format!("> {}", l.trim()))
        .collect::<Vec<_>>()
        .join("\n");
    let md = format!(
        "### {} <font color=\"{}\">{}</font>\n{}\n\n<font color=\"comment\">🕒 {} · StrmFlow</font>",
        icon,
        color,
        title.trim(),
        quoted,
        ts
    );
    WeChatPayload::Markdown(md)
}
