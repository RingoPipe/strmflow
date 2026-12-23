use super::super::escaping::{
    escape_telegram_markdown_v2, escape_telegram_markdown_v2_code, format_tg_time_markdown_v2,
};
use super::super::sync_details::wrap_markdown_v2_blockquote;
use super::super::template::html_to_telegram_markdown_v2;
use super::super::MpNamingTemplates;
use super::context::format_emby_overview;
use super::html::render_emby_telegram_html_with_mp;
use crate::integrations::notifications::{
    build_emby_header_parts, format_emby_rating, EmbyMediaNotifyCard,
};
use crate::models::TelegramChannelConfig;
use chrono::Local;

pub(crate) fn render_emby_telegram_markdown_v2(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
) -> String {
    render_emby_telegram_markdown_v2_with_mp(tg, card, MpNamingTemplates::default())
}

pub(crate) fn render_emby_telegram_markdown_v2_with_mp(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
    mp: MpNamingTemplates<'_>,
) -> String {
    if let Some(custom) = tg
        .custom_templates
        .get("emby_event")
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if custom.contains('<') && custom.contains('>') {
            let rendered_html = render_emby_telegram_html_with_mp(tg, card, mp);
            return html_to_telegram_markdown_v2(&rendered_html);
        }
    }

    let (icon, kind_cn, header_name) = build_emby_header_parts(card);
    let now = Local::now();
    let ts = if card.timestamp.trim().is_empty() {
        now.format("%Y-%m-%d %H:%M:%S").to_string()
    } else {
        card.timestamp.trim().to_string()
    };
    let ts_token = format_tg_time_markdown_v2(now.timestamp(), &ts);
    let rating_str = card.rating.and_then(format_emby_rating).unwrap_or_default();
    let overview = format_emby_overview(card);

    if tg.template_preset.trim() == "minimal" {
        let mut row = format!("*{} {}*", icon, escape_telegram_markdown_v2(&header_name));
        if !card.library_name.trim().is_empty() {
            row.push_str(&format!(
                " · 📂 {}",
                escape_telegram_markdown_v2(card.library_name.trim())
            ));
        }
        if !rating_str.is_empty() {
            row.push_str(&format!(
                " · ⭐ `{}`",
                escape_telegram_markdown_v2_code(&rating_str)
            ));
        }
        return row;
    }

    let mut lines = vec![format!(
        "*{} 新入库 · {}*",
        icon,
        escape_telegram_markdown_v2(&header_name)
    )];
    let mut meta = Vec::new();
    if !rating_str.is_empty() {
        meta.push(format!(
            "⭐ `{}`",
            escape_telegram_markdown_v2_code(&rating_str)
        ));
    }
    meta.push(escape_telegram_markdown_v2(kind_cn));
    if !card.library_name.trim().is_empty() {
        meta.push(format!(
            "📂 {}",
            escape_telegram_markdown_v2(card.library_name.trim())
        ));
    }
    if !card.tmdb_id.trim().is_empty() {
        meta.push(format!(
            "TMDB `{}`",
            escape_telegram_markdown_v2_code(card.tmdb_id.trim())
        ));
    }
    if tg.template_preset.trim() == "detailed" && !card.imdb_id.trim().is_empty() {
        meta.push(format!(
            "IMDb `{}`",
            escape_telegram_markdown_v2_code(card.imdb_id.trim())
        ));
    }
    lines.push(meta.join(" · "));
    if tg.template_preset.trim() == "detailed" && !card.item_path.trim().is_empty() {
        lines.push(format!(
            "📁 `{}`",
            escape_telegram_markdown_v2_code(card.item_path.trim())
        ));
    }
    if !overview.is_empty() {
        lines.push(String::new());
        let ov_lines: Vec<String> = overview.lines().map(escape_telegram_markdown_v2).collect();
        lines.push(wrap_markdown_v2_blockquote(&ov_lines, true));
    }
    lines.push(format!("_🕒 {}_", ts_token));
    lines.join("\n")
}
