use super::super::escaping::{escape_telegram_markdown_v2, format_tg_time_markdown_v2};
use super::super::presets::{preset_template_for, rich_html_preset_template_for};
use super::super::sync_details::wrap_markdown_v2_blockquote;
use super::super::template::{html_to_telegram_markdown_v2, render_template_str};
use super::vars::{build_generic_vars, generic_raw_html_vars};
use crate::models::TelegramChannelConfig;

/// Categories whose preset/custom templates expect structured sync or Emby variables
/// rather than generic `{{title}}` and `{{content}}` fields.
pub(crate) fn is_structured_telegram_category(category: &str) -> bool {
    matches!(
        category.trim(),
        "sync_task" | "realtime_strm" | "emby_event"
    )
}

pub(crate) fn render_generic_telegram_html(
    tg: &TelegramChannelConfig,
    category: &str,
    title: &str,
    content: &str,
) -> String {
    let (vars, _) = build_generic_vars(title, content);
    let raw_html_vars = generic_raw_html_vars();
    let allow_category_template = !is_structured_telegram_category(category);
    let custom = if allow_category_template {
        tg.custom_templates
            .get(category)
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    } else {
        None
    };
    let preset_category = if allow_category_template {
        category
    } else {
        ""
    };
    let tpl = custom.unwrap_or_else(|| preset_template_for(&tg.template_preset, preset_category));
    render_template_str(tpl, &vars, &raw_html_vars)
}

pub(crate) fn render_generic_telegram_rich_html(
    tg: &TelegramChannelConfig,
    category: &str,
    title: &str,
    content: &str,
) -> String {
    let (vars, _) = build_generic_vars(title, content);
    let raw_html_vars = generic_raw_html_vars();
    let allow_category_template = !is_structured_telegram_category(category);
    let custom = if allow_category_template {
        tg.custom_rich_templates
            .get(category)
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                tg.custom_templates
                    .get(category)
                    .map(String::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
    } else {
        None
    };
    let preset_category = if allow_category_template {
        category
    } else {
        ""
    };
    let tpl = custom
        .unwrap_or_else(|| rich_html_preset_template_for(&tg.template_preset, preset_category));
    render_template_str(tpl, &vars, &raw_html_vars)
}

pub(crate) fn render_generic_telegram_rich_markdown(
    category: &str,
    title: &str,
    content: &str,
) -> String {
    let (vars, _) = build_generic_vars(title, content);
    let t = vars.get("title").map(String::as_str).unwrap_or("");
    let c = vars.get("content").map(String::as_str).unwrap_or("");
    let ts = vars.get("timestamp").map(String::as_str).unwrap_or("");
    let icon = if category == "circuit_breaker" {
        "🚨"
    } else {
        "🔔"
    };
    format!("**{} {}**\n\n{}\n\n---\n*🕒 {} · StrmFlow*", icon, t, c, ts)
}

pub(crate) fn render_generic_telegram_markdown_v2(
    tg: &TelegramChannelConfig,
    category: &str,
    title: &str,
    content: &str,
) -> String {
    if !is_structured_telegram_category(category) {
        if let Some(custom) = tg
            .custom_templates
            .get(category)
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if custom.contains('<') && custom.contains('>') {
                let rendered_html = render_generic_telegram_html(tg, category, title, content);
                return html_to_telegram_markdown_v2(&rendered_html);
            }
        }
    }
    let (vars, unix_ts) = build_generic_vars(title, content);
    let t = vars.get("title").map(String::as_str).unwrap_or("");
    let c = vars.get("content").map(String::as_str).unwrap_or("");
    let ts = vars.get("timestamp").map(String::as_str).unwrap_or("");
    let icon = if category == "circuit_breaker" {
        "🚨"
    } else {
        "🔔"
    };
    let q_lines: Vec<String> = c.lines().map(escape_telegram_markdown_v2).collect();
    let quote = wrap_markdown_v2_blockquote(&q_lines, q_lines.len() > 6);
    let ts_token = format_tg_time_markdown_v2(unix_ts, ts);
    format!(
        "*{} {}*\n\n{}\n_🕒 {}_",
        icon,
        escape_telegram_markdown_v2(t),
        quote,
        ts_token
    )
}
