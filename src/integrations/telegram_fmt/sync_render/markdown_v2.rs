use super::super::escaping::{
    escape_telegram_markdown_v2, escape_telegram_markdown_v2_code, format_tg_time_markdown_v2,
};
use super::super::sync_details::{
    format_compact_stats, format_duration_compact, format_sync_details_markdown_v2,
    friendly_sync_mode_label,
};
use super::super::template::{html_to_telegram_markdown_v2, render_template_with_escaper};
use super::super::MpNamingTemplates;
use super::context::{build_sync_common_vars, first_event_filename, sync_max_folders};
use super::html::render_sync_telegram_html_with_mp;
use crate::models::{DownstreamChangeEvent, SyncExecutionStats, TelegramChannelConfig};
use chrono::Local;
use std::collections::HashSet;

pub(crate) fn render_sync_telegram_markdown_v2(
    tg: &TelegramChannelConfig,
    category: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
) -> String {
    render_sync_telegram_markdown_v2_with_mp(
        tg,
        category,
        stats,
        events,
        MpNamingTemplates::default(),
    )
}

pub(crate) fn render_sync_telegram_markdown_v2_with_mp(
    tg: &TelegramChannelConfig,
    category: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
    mp: MpNamingTemplates<'_>,
) -> String {
    if let Some(custom) = tg
        .custom_templates
        .get(category)
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if custom.contains('<') && custom.contains('>') {
            let rendered_html = render_sync_telegram_html_with_mp(tg, category, stats, events, mp);
            return html_to_telegram_markdown_v2(&rendered_html);
        }
        let (mut vars, unix_ts) = build_sync_common_vars(tg, category, stats, events, mp);
        let max_folders = sync_max_folders(tg);
        let details_md = format_sync_details_markdown_v2(events, max_folders);
        let ts_display = vars.get("timestamp").cloned().unwrap_or_default();
        vars.insert("details_html", details_md.clone());
        vars.insert("details_rich_html", details_md.clone());
        vars.insert("changes_diff_html", details_md);
        let tg_time_md = format_tg_time_markdown_v2(unix_ts, &ts_display);
        vars.insert("timestamp_html", tg_time_md.clone());
        vars.insert("tg_time", tg_time_md);
        let raw_vars = HashSet::from([
            "details_html",
            "details_rich_html",
            "changes_diff_html",
            "timestamp_html",
            "tg_time",
        ]);
        return render_template_with_escaper(custom, &vars, &raw_vars, escape_telegram_markdown_v2);
    }

    let is_realtime = category == "realtime_strm";
    let icon = if is_realtime { "⚡" } else { "📦" };
    let event_label = if is_realtime {
        "实时同步"
    } else {
        "同步完成"
    };
    let mode_cn = friendly_sync_mode_label(&stats.mode);
    let duration = format_duration_compact(stats.duration_ms);
    let stats_compact = format_compact_stats(stats);
    let max_folders = sync_max_folders(tg);
    let details = format_sync_details_markdown_v2(events, max_folders);
    let now = Local::now();
    let ts_str = now.format("%Y-%m-%d %H:%M:%S").to_string();
    let ts_token = format_tg_time_markdown_v2(now.timestamp(), &ts_str);

    match tg.template_preset.trim() {
        "minimal" => {
            let first = first_event_filename(events);
            if first.is_empty() {
                format!(
                    "*⚡ {}* · `{}`",
                    escape_telegram_markdown_v2(&stats.task_name),
                    escape_telegram_markdown_v2_code(&stats_compact)
                )
            } else {
                format!(
                    "*⚡ {}* · `{}` · `{}`",
                    escape_telegram_markdown_v2(&stats.task_name),
                    escape_telegram_markdown_v2_code(&stats_compact),
                    escape_telegram_markdown_v2_code(&first)
                )
            }
        }
        "detailed" => {
            let mut parts = vec![
                format!(
                    "*{} {} · {}*",
                    icon,
                    event_label,
                    escape_telegram_markdown_v2(&stats.task_name)
                ),
                format!(
                    "模式：{} · 耗时：`{}`",
                    escape_telegram_markdown_v2(mode_cn),
                    escape_telegram_markdown_v2_code(&duration)
                ),
                format!(
                    "统计：`{}`",
                    escape_telegram_markdown_v2_code(&stats_compact)
                ),
            ];
            if !details.is_empty() {
                parts.push(String::new());
                parts.push(details);
            }
            parts.push(String::new());
            parts.push(format!("_🕒 {}_", ts_token));
            parts.join("\n")
        }
        _ => {
            let mut parts = vec![
                format!(
                    "*{} {} · {}*",
                    icon,
                    event_label,
                    escape_telegram_markdown_v2(&stats.task_name)
                ),
                format!(
                    "`{}` · {} · `{}`",
                    escape_telegram_markdown_v2_code(&stats_compact),
                    escape_telegram_markdown_v2(mode_cn),
                    escape_telegram_markdown_v2_code(&duration)
                ),
            ];
            if !details.is_empty() {
                parts.push(String::new());
                parts.push(details);
            }
            parts.push(String::new());
            parts.push(format!("_🕒 {}_", ts_token));
            parts.join("\n")
        }
    }
}
