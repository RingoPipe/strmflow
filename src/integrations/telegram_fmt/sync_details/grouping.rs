use super::labels::{
    format_compact_stats, format_duration_compact, format_sync_folder_label,
    friendly_sync_mode_label,
};
use crate::models::{DownstreamChangeEvent, SyncExecutionStats};
use std::collections::BTreeMap;
use std::path::Path;

pub(in crate::integrations::telegram_fmt) fn group_sync_events(
    events: &[DownstreamChangeEvent],
    max_events: usize,
) -> BTreeMap<String, Vec<(&'static str, &'static str, String)>> {
    let mut grouped: BTreeMap<String, Vec<(&'static str, &'static str, String)>> = BTreeMap::new();
    for ev in events.iter().take(max_events) {
        let dir_label = format_sync_folder_label(&ev.local_path);
        let normalized = ev.local_path.replace('\\', "/");
        let item_name = Path::new(&normalized)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| ev.local_path.clone());
        let (plain_tag, badge) = match ev.action.as_str() {
            "create" => ("[新增]", "+"),
            "delete" => ("[删除]", "-"),
            "wash_upgrade" => ("[洗版]", "+"),
            _ => ("[变更]", "~"),
        };
        grouped
            .entry(dir_label)
            .or_default()
            .push((plain_tag, badge, item_name));
    }
    grouped
}

/// Plain-text summary used by WeChat, Custom Webhooks, and plain fallback (no duplicated title).
pub(crate) fn format_tree_summary_plain(
    title: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
) -> String {
    let mode_cn = friendly_sync_mode_label(&stats.mode);
    let dur = format_duration_compact(stats.duration_ms);
    let stats_line = format_compact_stats(stats);
    let mut lines = Vec::new();
    if !title.trim().is_empty() {
        lines.push(title.trim().to_string());
    }
    lines.push(format!(
        "任务：{}（{} · {}）",
        stats.task_name, mode_cn, dur
    ));
    lines.push(format!("变更：{}", stats_line));

    let grouped = group_sync_events(events, 30);
    if !grouped.is_empty() {
        lines.push("明细：".to_string());
        for (folder, items) in grouped.into_iter().take(8) {
            lines.push(folder);
            for (tag, _, name) in items.into_iter().take(6) {
                lines.push(format!("  {} {}", tag, name));
            }
        }
    }
    lines.join("\n")
}

/// Builds clean unified diff text with `📁 Folder` headers (zero raw `@@` markers).
pub(in crate::integrations::telegram_fmt) fn format_sync_changes_diff_text(
    events: &[DownstreamChangeEvent],
    max_folders: usize,
) -> String {
    let grouped = group_sync_events(events, 60);
    if grouped.is_empty() {
        return String::new();
    }
    let total_folders = grouped.len();
    let mut sections: Vec<String> = Vec::new();
    for (folder, items) in grouped.into_iter().take(max_folders) {
        let mut lines: Vec<String> = Vec::with_capacity(items.len() + 2);
        lines.push(format!("📁 {}", folder));
        let total_items = items.len();
        for (_, badge, name) in items.into_iter().take(12) {
            let prefix = match badge {
                "+" => "+",
                "-" => "-",
                _ => " ",
            };
            lines.push(format!("{} {}", prefix, name));
        }
        if total_items > 12 {
            lines.push(format!("  … 其余 {} 项已省略", total_items - 12));
        }
        sections.push(lines.join("\n"));
    }
    if total_folders > max_folders {
        sections.push(format!(
            "… 其余 {} 个目录已省略",
            total_folders - max_folders
        ));
    }
    sections.join("\n\n")
}
