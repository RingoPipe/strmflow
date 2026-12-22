use super::super::escaping::{escape_rich_markdown_inline, escape_telegram_markdown_v2_code};
use super::super::sync_details::{
    format_compact_stats, format_duration_compact, format_sync_details_rich_markdown,
    format_sync_details_rich_table_markdown, friendly_sync_mode_label,
};
use super::super::template::render_template_with_escaper;
use super::super::MpNamingTemplates;
use super::context::{build_sync_common_vars, first_event_filename, sync_max_folders};
use crate::models::{DownstreamChangeEvent, SyncExecutionStats, TelegramChannelConfig};
use chrono::Local;
use std::collections::HashSet;

pub(crate) fn render_sync_telegram_rich_markdown_with_mp(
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
        let (mut vars, _) = build_sync_common_vars(tg, category, stats, events, mp);
        let max_folders = sync_max_folders(tg);
        let details_md = format_sync_details_rich_markdown(events, max_folders);
        vars.insert("details_html", details_md.clone());
        vars.insert("details_rich_html", details_md.clone());
        vars.insert("changes_diff_html", details_md);
        let raw_vars = HashSet::from(["details_html", "details_rich_html", "changes_diff_html"]);
        return render_template_with_escaper(custom, &vars, &raw_vars, escape_rich_markdown_inline);
    }

    let is_realtime = category == "realtime_strm";
    let event_label = if is_realtime {
        "实时同步"
    } else {
        "同步完成"
    };
    let mode_cn = friendly_sync_mode_label(&stats.mode);
    let duration = format_duration_compact(stats.duration_ms);
    let stats_compact = format_compact_stats(stats);
    let max_folders = sync_max_folders(tg);
    let details = format_sync_details_rich_markdown(events, max_folders);
    let ts = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();

    match tg.template_preset.trim() {
        "minimal" => {
            let first = first_event_filename(events);
            if first.is_empty() {
                format!("**{}** · {}", stats.task_name, stats_compact)
            } else {
                format!(
                    "**{}** · {} · `{}`",
                    stats.task_name,
                    stats_compact,
                    escape_telegram_markdown_v2_code(&first)
                )
            }
        }
        "detailed" => {
            let table_details = format_sync_details_rich_table_markdown(events, max_folders);
            let mut parts = vec![
                format!("**{} · {}**", event_label, stats.task_name),
                String::new(),
                format!(
                    "模式：{} · 耗时：`{}` · 统计：{}",
                    mode_cn, duration, stats_compact
                ),
            ];
            if !table_details.is_empty() {
                parts.push(String::new());
                parts.push(table_details);
            }
            parts.push(String::new());
            parts.push("---".to_string());
            parts.push(format!("*{} · StrmFlow*", ts));
            parts.join("\n")
        }
        _ => {
            let mut parts = vec![
                format!("**{} · {}**", event_label, stats.task_name),
                format!("{} · {} · `{}`", stats_compact, mode_cn, duration),
            ];
            if !details.is_empty() {
                parts.push(String::new());
                parts.push(details);
            }
            parts.push(String::new());
            parts.push(format!("*{} · StrmFlow*", ts));
            parts.join("\n")
        }
    }
}
