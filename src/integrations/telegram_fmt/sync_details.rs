use super::escaping::{
    escape_rich_markdown_inline, escape_telegram_html, escape_telegram_markdown_v2,
    escape_telegram_markdown_v2_code,
};
use crate::models::{DownstreamChangeEvent, SyncExecutionStats};
use regex::Regex;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

fn season_dir_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(?:season\s*\d+|s\d{1,2}|specials|sp|ova|oad|第\s*\d+\s*季|特别篇)$")
            .expect("valid static season dir regex")
    })
}

pub(crate) fn friendly_sync_mode_label(mode: &str) -> &'static str {
    match mode.trim() {
        "RealtimeWebhook" | "realtime_webhook" => "实时监听",
        "ScheduledIncremental" => "定时增量",
        "WebhookFallbackPoll" => "兜底轮询",
        "ManualIncremental" => "手动增量",
        "TaskIncremental" => "任务增量",
        "QuickActionSyncAll" => "快捷增量",
        "WorkflowIncremental" => "工作流增量",
        "PreTreeSyncCatchup" => "树同步前追平",
        "DedupeCatchup" => "去重后追平",
        "Incremental" | "incremental" | "incremental_api" => "增量同步",
        "full_tree" | "FullTreeSync" | "FullSync" | "TreeSync" | "ManualFull" | "ScheduledFull" => {
            "目录树全量"
        }
        "full_local" | "FullLocal" => "本地全量",
        "TreeRebuildReconcile" => "重建目录树对齐",
        "delete_approved" => "熔断放行",
        "FileManagerSaveContent" => "文件管理保存",
        "FileManagerRename" => "文件管理重命名",
        "FileManagerBatchRename" => "文件管理批量重命名",
        "FileManagerUpload" => "文件管理上传",
        "FileManagerMkdir" => "文件管理建目录",
        "FileManagerDelete" => "文件管理删除",
        "FileManagerMove" => "文件管理移动",
        "FileManagerTransfer" => "文件管理传输",
        "FileManagerMoveDelete" => "文件管理移出清理",
        "FileManagerSync" | "FileManager" => "文件管理同步",
        "Workflow" | "WorkflowRun" => "工作流同步",
        _ => "自动同步",
    }
}

pub(crate) fn format_duration_compact(ms: u128) -> String {
    if ms < 1000 {
        format!("{}ms", ms)
    } else if ms < 60_000 {
        format!("{:.1}s", ms as f64 / 1000.0)
    } else {
        let secs = ms / 1000;
        format!("{}m{}s", secs / 60, secs % 60)
    }
}

pub(crate) fn format_sync_folder_label(local_path: &str) -> String {
    let normalized = local_path.replace('\\', "/");
    let p = Path::new(&normalized);
    let Some(parent) = p.parent() else {
        return "根目录".to_string();
    };
    let parent_name = parent
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if parent_name.is_empty() {
        return "根目录".to_string();
    }
    if season_dir_regex().is_match(parent_name.trim()) {
        if let Some(grand_name) = parent
            .parent()
            .and_then(|g| g.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
        {
            return format!("{} / {}", grand_name, parent_name);
        }
    }
    parent_name
}

pub(crate) fn format_compact_stats(stats: &SyncExecutionStats) -> String {
    let mut parts: Vec<String> = Vec::new();
    if stats.strm_created > 0 {
        parts.push(format!("+{} STRM", stats.strm_created));
    }
    if stats.strm_deleted > 0 {
        parts.push(format!("-{} STRM", stats.strm_deleted));
    }
    if stats.folders_fast_deleted > 0 {
        parts.push(format!("整目录删 {}", stats.folders_fast_deleted));
    }
    if stats.meta_downloaded > 0 {
        parts.push(format!("元数据 +{}", stats.meta_downloaded));
    }
    if stats.meta_deleted_or_gc > 0 {
        parts.push(format!("元数据 -{}", stats.meta_deleted_or_gc));
    }
    if parts.is_empty() {
        "无文件数量变更".to_string()
    } else {
        parts.join(" / ")
    }
}

pub(super) fn group_sync_events(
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
pub(super) fn format_sync_changes_diff_text(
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

pub(super) fn format_sync_changes_diff_rich_html(
    events: &[DownstreamChangeEvent],
    max_folders: usize,
) -> String {
    let grouped = group_sync_events(events, 60);
    if grouped.is_empty() {
        return String::new();
    }
    let total_folders = grouped.len();
    let total_events = events.len();
    let diff_text = format_sync_changes_diff_text(events, max_folders);
    let escaped = escape_telegram_html(&diff_text);
    let code_block = format!(
        "<pre><code class=\"language-diff\">{}</code></pre>",
        escaped
    );

    if total_folders >= 2 || total_events > 6 {
        format!(
            "<details><summary>📁 变更明细（{} 目录 · {} 项）</summary>\n{}\n</details>",
            total_folders, total_events, code_block
        )
    } else {
        code_block
    }
}

pub(super) fn format_sync_details_html(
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
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push(format!("<b>📁 {}</b>", escape_telegram_html(&folder)));
        let total_items = items.len();
        for (_, badge, name) in items.into_iter().take(8) {
            lines.push(format!(
                "{}\u{00A0}<code>{}</code>",
                badge,
                escape_telegram_html(&name)
            ));
        }
        if total_items > 8 {
            lines.push(format!("<i>… 其余 {} 项已省略</i>", total_items - 8));
        }
    }
    if total_folders > max_folders {
        lines.push(format!(
            "<i>… 其余 {} 个目录已省略</i>",
            total_folders - max_folders
        ));
    }
    let joined = lines.join("\n");
    if lines.len() > 8 {
        format!("<blockquote expandable>{}</blockquote>", joined)
    } else {
        joined
    }
}

fn action_table_label(plain_tag: &str) -> &'static str {
    match plain_tag {
        "[新增]" => "+\u{00A0}新增",
        "[删除]" => "-\u{00A0}删除",
        "[洗版]" => "↻\u{00A0}洗版",
        _ => "~\u{00A0}变更",
    }
}

pub(super) fn format_sync_details_rich_table_html(
    events: &[DownstreamChangeEvent],
    max_folders: usize,
) -> String {
    let grouped = group_sync_events(events, 60);
    if grouped.is_empty() {
        return String::new();
    }
    let mut sections: Vec<String> = Vec::new();
    let mut total_rows = 0usize;
    let total_folders = grouped.len();
    for (folder, items) in grouped.into_iter().take(max_folders) {
        let mut rows: Vec<String> = vec!["<tr><th>变更</th><th>文件名</th></tr>".to_string()];
        let total_items = items.len();
        for (plain_tag, _, name) in items.into_iter().take(12) {
            total_rows += 1;
            rows.push(format!(
                "<tr><td>{}</td><td><code>{}</code></td></tr>",
                action_table_label(plain_tag),
                escape_telegram_html(&name)
            ));
        }
        if total_items > 12 {
            rows.push(format!(
                "<tr><td>…</td><td><i>其余 {} 项已省略</i></td></tr>",
                total_items - 12
            ));
        }
        sections.push(format!(
            "<p><b>📁 {}</b></p>\n<table bordered striped compact>{}</table>",
            escape_telegram_html(&folder),
            rows.join("")
        ));
    }
    if total_folders > max_folders {
        sections.push(format!(
            "<p><i>… 其余 {} 个目录已省略</i></p>",
            total_folders - max_folders
        ));
    }
    let inner = sections.join("\n");
    if total_rows > 8 || total_folders >= 2 {
        format!(
            "<details><summary>📁 变更明细（{} 目录 · {} 项）</summary>\n{}\n</details>",
            total_folders,
            events.len(),
            inner
        )
    } else {
        inner
    }
}

pub(super) fn format_sync_details_rich_markdown(
    events: &[DownstreamChangeEvent],
    max_folders: usize,
) -> String {
    let diff = format_sync_changes_diff_text(events, max_folders);
    if diff.is_empty() {
        return String::new();
    }
    format!("```diff\n{}\n```", diff)
}

pub(super) fn format_sync_details_rich_table_markdown(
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

pub(super) fn wrap_markdown_v2_blockquote(lines: &[String], expandable: bool) -> String {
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

pub(super) fn format_sync_details_markdown_v2(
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
