use super::super::escaping::{
    escape_rich_markdown_inline, escape_telegram_markdown_v2, escape_telegram_markdown_v2_code,
};
use super::grouping::{format_sync_changes_diff_text, group_sync_events};
use super::labels::action_table_label;
use crate::models::DownstreamChangeEvent;

pub(in crate::integrations::telegram_fmt) fn format_sync_details_rich_markdown(
    events: &[DownstreamChangeEvent],
    max_folders: usize,
) -> String {
    let diff = format_sync_changes_diff_text(events, max_folders);
    if diff.is_empty() {
        return String::new();
    }
    format!("```diff\n{}\n```", diff)
}

pub(in crate::integrations::telegram_fmt) fn format_sync_details_rich_table_markdown(
    events: &[DownstreamChangeEvent],
    max_folders: usize,
) -> String {
    let grouped = group_sync_events(events, 60);
    if grouped.is_empty() {
        return String::new();
    }
    let mut sections: Vec<String> = Vec::new();
    let total_folders = grouped.len();
    for (folder, items) in grouped.into_iter().take(max_folders) {
        let mut lines = vec![
            format!("**{}**", escape_rich_markdown_inline(&folder)),
            String::new(),
            "| 操作 | 文件 |".to_string(),
            "| --- | --- |".to_string(),
        ];
        let total_items = items.len();
        for (plain_tag, _, name) in items.into_iter().take(12) {
            lines.push(format!(
                "| {} | `{}` |",
                action_table_label(plain_tag),
                escape_telegram_markdown_v2_code(&name)
            ));
        }
        if total_items > 12 {
            lines.push(format!("| … | *其余 {} 项已省略* |", total_items - 12));
        }
        sections.push(lines.join("\n"));
    }
    if total_folders > max_folders {
        sections.push(format!(
            "*… 其余 {} 个目录已省略*",
            total_folders - max_folders
        ));
    }
    sections.join("\n\n")
}

pub(in crate::integrations::telegram_fmt) fn wrap_markdown_v2_blockquote(
    lines: &[String],
    expandable: bool,
) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for (idx, line) in lines.iter().enumerate() {
        if idx == 0 && expandable {
            out.push(format!("**>{}", line));
        } else {
            out.push(format!(">{}", line));
        }
    }
    let mut joined = out.join("\n");
    if expandable {
        joined.push_str("||");
    }
    joined
}

pub(in crate::integrations::telegram_fmt) fn format_sync_details_markdown_v2(
    events: &[DownstreamChangeEvent],
    max_folders: usize,
) -> String {
    let grouped = group_sync_events(events, 40);
    if grouped.is_empty() {
        return String::new();
    }
    let mut lines: Vec<String> = Vec::new();
    let total_folders = grouped.len();
    for (folder, items) in grouped.into_iter().take(max_folders) {
        lines.push(format!("*{}*", escape_telegram_markdown_v2(&folder)));
        let total_items = items.len();
        for (_, badge, name) in items.into_iter().take(8) {
            lines.push(format!(
                "{}\u{00A0}`{}`",
                escape_telegram_markdown_v2(badge),
                escape_telegram_markdown_v2_code(&name)
            ));
        }
        if total_items > 8 {
            lines.push(format!("_… 其余 {} 项已省略_", total_items - 8));
        }
    }
    if total_folders > max_folders {
        lines.push(format!(
            "_… 其余 {} 个目录已省略_",
            total_folders - max_folders
        ));
    }
    wrap_markdown_v2_blockquote(&lines, lines.len() > 6)
}
