use super::super::escaping::escape_telegram_html;
use super::grouping::{format_sync_changes_diff_text, group_sync_events};
use super::labels::action_table_label;
use crate::models::DownstreamChangeEvent;

pub(in crate::integrations::telegram_fmt) fn format_sync_changes_diff_rich_html(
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

pub(in crate::integrations::telegram_fmt) fn format_sync_details_html(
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

pub(in crate::integrations::telegram_fmt) fn format_sync_details_rich_table_html(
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
