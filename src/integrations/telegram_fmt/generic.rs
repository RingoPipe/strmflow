use super::escaping::{
    escape_rich_markdown_inline, escape_telegram_html, escape_telegram_markdown_v2,
    format_tg_time_html, format_tg_time_markdown_v2,
};
use super::presets::{preset_template_for, rich_html_preset_template_for};
use super::sync_details::wrap_markdown_v2_blockquote;
use super::template::{html_to_telegram_markdown_v2, render_template_str};
use super::{preset_display_label, TelegramFormatMode};
use crate::models::TelegramChannelConfig;
use chrono::Local;
use std::collections::{HashMap, HashSet};

/// Parses structured alert content into a compact `<table bordered striped compact>`
/// plus an optional action-hint paragraph.
fn build_alert_rich_table_html(content: &str) -> (String, String, String, String, String) {
    let mut kv_rows: Vec<(String, String)> = Vec::new();
    let mut free_lines: Vec<String> = Vec::new();
    let mut task_name = String::new();
    let mut threshold_summary = String::new();
    let mut status_text = String::new();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let split = line.split_once('：').or_else(|| line.split_once(": "));
        if let Some((k_raw, v_raw)) = split {
            let k = k_raw.trim();
            let v = v_raw.trim();
            if !k.is_empty() && !v.is_empty() && k.chars().count() <= 14 && !k.contains("http") {
                if k.contains("任务") && task_name.is_empty() {
                    task_name = v.to_string();
                } else if (k.contains("阈值") || k.contains("待删")) && threshold_summary.is_empty()
                {
                    threshold_summary = v.to_string();
                } else if k.contains("状态") && status_text.is_empty() {
                    status_text = v.to_string();
                }
                kv_rows.push((k.to_string(), v.to_string()));
                continue;
            }
        }
        free_lines.push(line.to_string());
    }

    let action_hint = free_lines.join("\n");
    if kv_rows.len() < 2 {
        let body = content
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(escape_telegram_html)
            .collect::<Vec<_>>()
            .join("<br>");
        return (
            format!("<p>{}</p>", body),
            task_name,
            threshold_summary,
            status_text,
            action_hint,
        );
    }

    let decorate_alert_key = |k: &str| -> String {
        let (icon, normalized_label) = match k.trim() {
            "任务" => ("📌", "触发任务"),
            "阈值" => ("🛡️", "熔断阈值"),
            "状态" => ("🔒", "处置状态"),
            "原因" => ("⚠️", "异常原因"),
            "模式" => ("⚙️", "运行模式"),
            other => {
                let ic = if other.contains("任务") {
                    "📌"
                } else if other.contains("阈值") || other.contains("上限") || other.contains("待删")
                {
                    "🛡️"
                } else if other.contains("状态") {
                    "🔒"
                } else if other.contains("模式") {
                    "⚙️"
                } else if other.contains("原因") || other.contains("错误") || other.contains("异常")
                {
                    "⚠️"
                } else {
                    "📋"
                };
                (ic, other)
            }
        };
        if normalized_label
            .chars()
            .next()
            .is_some_and(|c| c as u32 > 0x2000 && !c.is_alphanumeric())
        {
            escape_telegram_html(&normalized_label.replace(' ', "\u{00A0}"))
        } else {
            format!("{}\u{00A0}{}", icon, escape_telegram_html(normalized_label))
        }
    };

    let mut table = String::from("<table bordered striped compact>\n");
    for (k, v) in &kv_rows {
        let escaped_v = escape_telegram_html(v);
        if v.chars().count() <= 16 {
            table.push_str(&format!(
                "<tr><td>{}</td><td><b>{}</b></td></tr>\n",
                decorate_alert_key(k),
                escaped_v,
            ));
        } else {
            table.push_str(&format!(
                "<tr><td>{}</td><td>{}</td></tr>\n",
                decorate_alert_key(k),
                escaped_v,
            ));
        }
    }
    table.push_str("</table>");

    if !free_lines.is_empty() {
        let hint_html = free_lines
            .iter()
            .map(|l| escape_telegram_html(l))
            .collect::<Vec<_>>()
            .join("<br>");
        table.push_str(&format!("\n<hr/>\n<p><b>处理指引</b><br>{}</p>", hint_html));
    }

    (
        table,
        task_name,
        threshold_summary,
        status_text,
        action_hint,
    )
}

pub(super) fn build_generic_vars(
    title: &str,
    content: &str,
) -> (HashMap<&'static str, String>, i64) {
    let trimmed_title = title.trim();
    let trimmed_content = content.trim();
    let dedup_content = if !trimmed_title.is_empty() {
        trimmed_content
            .strip_prefix(trimmed_title)
            .map(str::trim_start)
            .unwrap_or(trimmed_content)
    } else {
        trimmed_content
    };
    let now = Local::now();
    let unix_ts = now.timestamp();
    let ts = now.format("%Y-%m-%d %H:%M:%S").to_string();
    let timestamp_html = format_tg_time_html(unix_ts, &ts);
    let (alert_table_html, task_name, threshold_summary, status_text, action_hint) =
        build_alert_rich_table_html(dedup_content);
    let vars = HashMap::from([
        ("app_name", "StrmFlow".to_string()),
        ("title", trimmed_title.to_string()),
        ("content", dedup_content.to_string()),
        ("task_name", task_name),
        ("threshold_summary", threshold_summary),
        ("status_text", status_text),
        ("action_hint", action_hint),
        ("alert_table_html", alert_table_html),
        ("timestamp", ts),
        ("unix_time", unix_ts.to_string()),
        ("timestamp_html", timestamp_html.clone()),
        ("tg_time", timestamp_html),
    ]);
    (vars, unix_ts)
}

fn generic_raw_html_vars() -> HashSet<&'static str> {
    HashSet::from(["timestamp_html", "tg_time", "alert_table_html"])
}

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

/// Builds a mode-aware connectivity test message.
pub(crate) fn render_test_telegram_message(
    tg: &TelegramChannelConfig,
    title: &str,
    content: &str,
) -> (TelegramFormatMode, String) {
    let mode = TelegramFormatMode::from_config(&tg.parse_mode);
    let mode_label = mode.display_label();
    let preset_label = preset_display_label(&tg.template_preset);
    let now = Local::now();
    let unix_ts = now.timestamp();
    let ts = now.format("%Y-%m-%d %H:%M:%S").to_string();
    let ts_html = format_tg_time_html(unix_ts, &ts);
    let ts_md = format_tg_time_markdown_v2(unix_ts, &ts);

    let body = match mode {
        TelegramFormatMode::RichHtml => format!(
            "<p><b>🔔 {}</b> · 连通正常</p>\n\
             <table bordered striped compact>\n\
             <tr><td>⚙️\u{00A0}模式</td><td><b>{}</b> · 🎨 <b>{}</b></td></tr>\n\
             <tr><td>📋\u{00A0}说明</td><td>{}</td></tr>\n\
             </table>\n\
             <pre><code class=\"language-diff\">📁 示例番剧 (2026) / Season 1\n+ S01E01.strm\n- 旧版样片.strm</code></pre>\n\
             <footer>🕒 {} · StrmFlow</footer>",
            escape_telegram_html(title),
            escape_telegram_html(mode_label),
            escape_telegram_html(preset_label),
            escape_telegram_html(content),
            ts_html
        ),
        TelegramFormatMode::RichMarkdown => format!(
            "**🔔 {}** · 连通正常\n\n\
             模式：{} · 预设：{}\n\n\
             {}\n\n\
             ```diff\n📁 示例番剧 (2026) / Season 1\n+ S01E01.strm\n- 旧版样片.strm\n```\n\n\
             ---\n*🕒 {} · StrmFlow*",
            escape_rich_markdown_inline(title),
            mode_label,
            preset_label,
            content,
            ts
        ),
        TelegramFormatMode::Html => format!(
            "<b>🔔 {}</b>\n\n\
             ⚙️ 模式：{} · 🎨 预设：{}\n\
             {}\n\n\
             <pre><code class=\"language-diff\">📁 示例番剧 (2026) / Season 1\n+ S01E01.strm\n- 旧版样片.strm</code></pre>\n\n\
             <i>🕒 {}</i>",
            escape_telegram_html(title),
            escape_telegram_html(mode_label),
            escape_telegram_html(preset_label),
            escape_telegram_html(content),
            ts_html
        ),
        TelegramFormatMode::MarkdownV2 => {
            let q = vec![
                escape_telegram_markdown_v2(content),
                format!(
                    "*{}*",
                    escape_telegram_markdown_v2("示例番剧 (2026) / Season 1")
                ),
                "\\+\u{00A0}`S01E01.strm`".to_string(),
                "\\-\u{00A0}`旧版样片.strm`".to_string(),
            ];
            format!(
                "*🔔 {}*\n\n模式：{} · 预设：{}\n\n{}\n\n_🕒 {}_",
                escape_telegram_markdown_v2(title),
                escape_telegram_markdown_v2(mode_label),
                escape_telegram_markdown_v2(preset_label),
                wrap_markdown_v2_blockquote(&q, false),
                ts_md
            )
        }
        TelegramFormatMode::Plain => {
            format!(
                "{}\n模式：{} · 预设：{}\n\n{}\n\n{}",
                title, mode_label, preset_label, content, ts
            )
        }
    };
    (mode, body)
}
