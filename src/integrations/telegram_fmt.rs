use super::notifications::{
    build_emby_header_parts, format_emby_rating, truncate_chars_with_ellipsis, EmbyMediaNotifyCard,
};
use super::telegram_rich_validator::{
    validate_telegram_rich_html, validate_telegram_standard_html, validate_template_syntax,
    TemplateDiagnostic, TELEGRAM_EMBY_CAPTION_MAX_CHARS, TELEGRAM_STANDARD_HTML_MAX_CHARS,
};
use crate::models::{
    parse_media_specs_with_templates, DownstreamChangeEvent, MoviePilotConfig, ParsedMediaSpecs,
    SyncExecutionStats, TelegramChannelConfig, TelegramInlineButtonTemplate,
};
use chrono::Local;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;

pub(crate) const TELEGRAM_CAPTION_SAFE_CHARS: usize = 1000;
pub(crate) const TELEGRAM_MESSAGE_SAFE_CHARS: usize = 3900;
pub(crate) const TELEGRAM_RICH_SAFE_CHARS: usize = 32000;
const TELEGRAM_OVERVIEW_MAX_CHARS: usize = 260;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct MpNamingTemplates<'a> {
    pub movie: &'a str,
    pub tv: &'a str,
}

impl<'a> MpNamingTemplates<'a> {
    pub(crate) fn from_config(mp: &'a MoviePilotConfig) -> Self {
        Self {
            movie: mp.movie_rename_format.as_str(),
            tv: mp.tv_rename_format.as_str(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TelegramFormatMode {
    RichHtml,
    RichMarkdown,
    Html,
    MarkdownV2,
    Plain,
}

impl TelegramFormatMode {
    pub(crate) fn from_config(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "rich" | "rich_html" | "rich-html" => Self::RichHtml,
            "rich_markdown" | "rich-markdown" | "rich_md" => Self::RichMarkdown,
            "markdown" | "markdownv2" | "markdown_v2" | "md" => Self::MarkdownV2,
            "plain" | "text" => Self::Plain,
            _ => Self::Html,
        }
    }

    pub(crate) fn is_rich(self) -> bool {
        matches!(self, Self::RichHtml | Self::RichMarkdown)
    }

    pub(crate) fn display_label(self) -> &'static str {
        match self {
            Self::RichHtml | Self::RichMarkdown => "Rich Message",
            Self::Html | Self::MarkdownV2 => "普通消息",
            Self::Plain => "纯文本",
        }
    }
}

pub(crate) fn preset_display_label(preset: &str) -> &'static str {
    match preset.trim() {
        "detailed" => "完整详情",
        "minimal" => "极简速报",
        "emby_card" => "影院画报风",
        _ => "精简卡片",
    }
}

fn season_dir_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(?:season\s*\d+|s\d{1,2}|specials|sp|ova|oad|第\s*\d+\s*季|特别篇)$")
            .expect("valid static season dir regex")
    })
}

fn var_token_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\{\{\s*([a-zA-Z0-9_]+)\s*\}\}").expect("valid var regex"))
}

pub(crate) fn escape_telegram_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 8);
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn escape_telegram_markdown_v2(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 16);
    for ch in raw.chars() {
        match ch {
            '\\' | '_' | '*' | '[' | ']' | '(' | ')' | '~' | '`' | '>' | '#' | '+' | '-' | '='
            | '|' | '{' | '}' | '.' | '!' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn escape_telegram_markdown_v2_code(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 4);
    for ch in raw.chars() {
        if ch == '\\' || ch == '`' {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn escape_rich_markdown_inline(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 8);
    for ch in raw.chars() {
        match ch {
            '|' | '`' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn strip_telegram_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut i = 0usize;
    while i < raw.len() {
        let rest = &raw[i..];
        if let Some(after_lt) = rest.strip_prefix('<') {
            if let Some(gt_rel) = after_lt.find('>') {
                if !after_lt[..gt_rel].contains('<') {
                    i += 1 + gt_rel + 1;
                    continue;
                }
            }
            out.push('<');
            i += 1;
            continue;
        }
        if rest.starts_with('&') {
            if rest.starts_with("&amp;") {
                out.push('&');
                i += 5;
                continue;
            }
            if rest.starts_with("&lt;") {
                out.push('<');
                i += 4;
                continue;
            }
            if rest.starts_with("&gt;") {
                out.push('>');
                i += 4;
                continue;
            }
            if rest.starts_with("&quot;") {
                out.push('"');
                i += 6;
                continue;
            }
        }
        let ch = rest.chars().next().expect("non-empty slice");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub(crate) fn strip_telegram_markdown_v2(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if chars[i] == '*' && i + 2 < chars.len() && chars[i + 1] == '*' && chars[i + 2] == '>' {
            i += 3;
            continue;
        }
        if chars[i] == '|' && i + 1 < chars.len() && chars[i + 1] == '|' {
            i += 2;
            continue;
        }
        if chars[i] == '>' && (out.is_empty() || out.ends_with('\n')) {
            i += 1;
            continue;
        }
        if matches!(chars[i], '*' | '_' | '`' | '~') {
            i += 1;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn format_tg_time_html(unix_ts: i64, display: &str) -> String {
    format!(
        "<tg-time unix=\"{}\" format=\"dT\">{}</tg-time>",
        unix_ts,
        escape_telegram_html(display)
    )
}

fn format_tg_time_markdown_v2(unix_ts: i64, display: &str) -> String {
    format!(
        "![{}](tg://time?unix={}&format=dT)",
        escape_telegram_markdown_v2(display),
        unix_ts
    )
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

fn group_sync_events(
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
fn format_sync_changes_diff_text(events: &[DownstreamChangeEvent], max_folders: usize) -> String {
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

fn format_sync_changes_diff_rich_html(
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

fn format_sync_details_html(events: &[DownstreamChangeEvent], max_folders: usize) -> String {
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

fn format_sync_details_rich_table_html(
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

fn format_sync_details_rich_markdown(
    events: &[DownstreamChangeEvent],
    max_folders: usize,
) -> String {
    let diff = format_sync_changes_diff_text(events, max_folders);
    if diff.is_empty() {
        return String::new();
    }
    format!("```diff\n{}\n```", diff)
}

fn format_sync_details_rich_table_markdown(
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

fn wrap_markdown_v2_blockquote(lines: &[String], expandable: bool) -> String {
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

fn format_sync_details_markdown_v2(events: &[DownstreamChangeEvent], max_folders: usize) -> String {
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

/// Evaluates nested `{{#if var}}...{{else}}...{{/if}}` control blocks cleanly.
fn resolve_if_blocks(template: &str, vars: &HashMap<&str, String>) -> String {
    fn eval_range(src: &str, vars: &HashMap<&str, String>) -> String {
        let mut out = String::with_capacity(src.len());
        let mut pos = 0usize;
        while pos < src.len() {
            let Some(rel_open) = src[pos..].find("{{#if ") else {
                out.push_str(&src[pos..]);
                break;
            };
            let open_start = pos + rel_open;
            out.push_str(&src[pos..open_start]);
            let Some(rel_head_end) = src[open_start..].find("}}") else {
                out.push_str(&src[open_start..]);
                break;
            };
            let var_name = src[open_start + 6..open_start + rel_head_end].trim();
            let body_start = open_start + rel_head_end + 2;

            let mut depth = 1usize;
            let mut scan = body_start;
            let mut else_pos: Option<(usize, usize)> = None;
            let mut close_pos: Option<(usize, usize)> = None;

            while scan < src.len() {
                let Some(rel_tok) = src[scan..].find("{{") else {
                    break;
                };
                let tok_start = scan + rel_tok;
                let Some(rel_tok_end) = src[tok_start + 2..].find("}}") else {
                    break;
                };
                let tok_end = tok_start + 2 + rel_tok_end + 2;
                let inner = src[tok_start + 2..tok_start + 2 + rel_tok_end].trim();

                if inner.starts_with("#if ") {
                    depth += 1;
                } else if inner == "else" && depth == 1 && else_pos.is_none() {
                    else_pos = Some((tok_start, tok_end));
                } else if inner == "/if" {
                    depth -= 1;
                    if depth == 0 {
                        close_pos = Some((tok_start, tok_end));
                        break;
                    }
                }
                scan = tok_end;
            }

            let Some((close_start, close_end)) = close_pos else {
                out.push_str(&src[open_start..]);
                break;
            };

            let truthy = vars
                .get(var_name)
                .map(|v| !v.trim().is_empty())
                .unwrap_or(false);

            let chosen = match else_pos {
                Some((e_start, e_end)) => {
                    if truthy {
                        &src[body_start..e_start]
                    } else {
                        &src[e_end..close_start]
                    }
                }
                None => {
                    if truthy {
                        &src[body_start..close_start]
                    } else {
                        ""
                    }
                }
            };

            out.push_str(&eval_range(chosen, vars));
            pos = close_end;
        }
        out
    }

    eval_range(template, vars)
}

pub(crate) fn render_template_str(
    template: &str,
    vars: &HashMap<&str, String>,
    raw_html_vars: &HashSet<&str>,
) -> String {
    render_template_with_escaper(template, vars, raw_html_vars, escape_telegram_html)
}

fn render_template_with_escaper(
    template: &str,
    vars: &HashMap<&str, String>,
    raw_vars: &HashSet<&str>,
    escaper: fn(&str) -> String,
) -> String {
    let resolved_ifs = resolve_if_blocks(template, vars);

    let rendered = var_token_regex().replace_all(&resolved_ifs, |caps: &regex::Captures| {
        let key = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let Some(val) = vars.get(key) else {
            return String::new();
        };
        if raw_vars.contains(key) {
            val.clone()
        } else {
            escaper(val)
        }
    });

    collapse_excess_blank_lines(&rendered)
}

fn collapse_excess_blank_lines(input: &str) -> String {
    let mut out_lines: Vec<&str> = Vec::new();
    let mut blank_run = 0usize;
    let mut in_pre = false;
    for line in input.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("<pre") {
            in_pre = true;
        }
        if in_pre {
            out_lines.push(line.trim_end());
            blank_run = 0;
            if lower.contains("</pre>") {
                in_pre = false;
            }
            continue;
        }
        if line.trim().is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !out_lines.is_empty() {
                out_lines.push("");
            }
        } else {
            blank_run = 0;
            out_lines.push(line.trim_end());
        }
    }
    while out_lines.last().is_some_and(|l| l.is_empty()) {
        out_lines.pop();
    }
    out_lines.join("\n")
}

/// Converts Rich HTML gracefully into classic Telegram `parse_mode="HTML"` for automatic fallback
/// when `sendRichMessage` is unavailable or rejected by an older gateway.
pub(crate) fn downgrade_rich_html_to_legacy_html(rich_html: &str) -> String {
    static RE_IMG: OnceLock<Regex> = OnceLock::new();
    static RE_BTN_ROW: OnceLock<Regex> = OnceLock::new();
    static RE_BTN: OnceLock<Regex> = OnceLock::new();
    static RE_TABLE: OnceLock<Regex> = OnceLock::new();
    static RE_TR: OnceLock<Regex> = OnceLock::new();
    static RE_TH: OnceLock<Regex> = OnceLock::new();
    static RE_TD: OnceLock<Regex> = OnceLock::new();
    static RE_DETAILS_SUM: OnceLock<Regex> = OnceLock::new();
    static RE_DETAILS_PLAIN: OnceLock<Regex> = OnceLock::new();
    static RE_HEADING: OnceLock<Regex> = OnceLock::new();
    static RE_FOOTER: OnceLock<Regex> = OnceLock::new();
    static RE_P: OnceLock<Regex> = OnceLock::new();
    static RE_BR: OnceLock<Regex> = OnceLock::new();
    static RE_HR: OnceLock<Regex> = OnceLock::new();
    static RE_MARK: OnceLock<Regex> = OnceLock::new();
    static RE_LI: OnceLock<Regex> = OnceLock::new();
    static RE_ALL_TAG: OnceLock<Regex> = OnceLock::new();

    if rich_html.trim().is_empty() {
        return String::new();
    }
    let re_img = RE_IMG.get_or_init(|| Regex::new(r"(?is)<img\b[^>]*>").unwrap());
    let re_btn_row = RE_BTN_ROW
        .get_or_init(|| Regex::new(r"(?is)<tg-button-row\b[^>]*>.*?</tg-button-row>").unwrap());
    let re_btn =
        RE_BTN.get_or_init(|| Regex::new(r"(?is)<tg-button\b[^>]*>(.*?)</tg-button>").unwrap());
    let re_table =
        RE_TABLE.get_or_init(|| Regex::new(r"(?is)<table\b[^>]*>(.*?)</table>").unwrap());
    let re_tr = RE_TR.get_or_init(|| Regex::new(r"(?is)<tr\b[^>]*>(.*?)</tr>").unwrap());
    let re_th = RE_TH.get_or_init(|| Regex::new(r"(?is)<th\b[^>]*>(.*?)</th>").unwrap());
    let re_td = RE_TD.get_or_init(|| Regex::new(r"(?is)<td\b[^>]*>(.*?)</td>").unwrap());
    let re_details_sum = RE_DETAILS_SUM.get_or_init(|| {
        Regex::new(r"(?is)<details\b[^>]*>\s*<summary\b[^>]*>(.*?)</summary>(.*?)</details>")
            .unwrap()
    });
    let re_details_plain = RE_DETAILS_PLAIN
        .get_or_init(|| Regex::new(r"(?is)<details\b[^>]*>(.*?)</details>").unwrap());
    let re_heading =
        RE_HEADING.get_or_init(|| Regex::new(r"(?is)<h[1-6]\b[^>]*>(.*?)</h[1-6]>").unwrap());
    let re_footer =
        RE_FOOTER.get_or_init(|| Regex::new(r"(?is)<footer\b[^>]*>(.*?)</footer>").unwrap());
    let re_p = RE_P.get_or_init(|| Regex::new(r"(?is)<p\b[^>]*>(.*?)</p>").unwrap());
    let re_br = RE_BR.get_or_init(|| Regex::new(r"(?is)<br\s*/?>").unwrap());
    let re_hr = RE_HR.get_or_init(|| Regex::new(r"(?is)<hr\s*/?>").unwrap());
    let re_mark = RE_MARK.get_or_init(|| Regex::new(r"(?is)<mark\b[^>]*>(.*?)</mark>").unwrap());
    let re_li = RE_LI.get_or_init(|| Regex::new(r"(?is)<li\b[^>]*>(.*?)</li>").unwrap());
    let re_all_tag =
        RE_ALL_TAG.get_or_init(|| Regex::new(r"(?is)<(/?)([a-zA-Z0-9-]+)[^>]*>").unwrap());

    let re_comment = {
        static RE_COMMENT: OnceLock<Regex> = OnceLock::new();
        RE_COMMENT.get_or_init(|| Regex::new(r"(?s)<!--.*?-->").unwrap())
    };
    let mut text = re_comment.replace_all(rich_html, "").into_owned();
    text = re_img.replace_all(&text, "").into_owned();
    text = re_btn_row.replace_all(&text, "").into_owned();
    text = re_btn.replace_all(&text, "<b>$1</b>").into_owned();

    text = re_table
        .replace_all(&text, |caps: &regex::Captures| {
            let inner = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let mut lines: Vec<String> = Vec::new();
            let mut has_headers = false;
            for (idx, tr_cap) in re_tr.captures_iter(inner).enumerate() {
                let row_inner = tr_cap.get(1).map(|m| m.as_str()).unwrap_or("");
                let ths: Vec<&str> = re_th
                    .captures_iter(row_inner)
                    .filter_map(|c| c.get(1).map(|m| m.as_str().trim()))
                    .collect();
                let tds: Vec<&str> = re_td
                    .captures_iter(row_inner)
                    .filter_map(|c| c.get(1).map(|m| m.as_str().trim()))
                    .collect();
                if !ths.is_empty() && tds.is_empty() && idx == 0 {
                    has_headers = true;
                    continue;
                }
                let mut cells: Vec<&str> = Vec::with_capacity(ths.len() + tds.len());
                cells.extend(ths);
                cells.extend(tds);
                if cells.is_empty() {
                    continue;
                }
                match (cells.len(), has_headers) {
                    (2, false) => lines.push(format!("{}：{}", cells[0], cells[1])),
                    (4, false) => lines.push(format!(
                        "{}：{} · {}：{}",
                        cells[0], cells[1], cells[2], cells[3]
                    )),
                    _ => lines.push(cells.join(" · ")),
                }
            }
            format!("{}\n", lines.join("\n"))
        })
        .into_owned();

    text = re_details_sum
        .replace_all(&text, |caps: &regex::Captures| {
            let sum = caps.get(1).map(|m| m.as_str().trim()).unwrap_or("");
            let body = caps.get(2).map(|m| m.as_str().trim()).unwrap_or("");
            format!("<b>{}</b>\n{}\n", sum, body)
        })
        .into_owned();
    text = re_details_plain.replace_all(&text, "$1\n").into_owned();
    text = re_heading.replace_all(&text, "<b>$1</b>\n").into_owned();
    text = re_footer.replace_all(&text, "<i>$1</i>\n").into_owned();
    text = re_mark.replace_all(&text, "<b>$1</b>").into_owned();
    text = re_li.replace_all(&text, "• $1\n").into_owned();
    text = re_p.replace_all(&text, "$1\n").into_owned();
    text = re_br.replace_all(&text, "\n").into_owned();
    text = re_hr.replace_all(&text, "\n").into_owned();

    let mut spoiler_span_depth = 0usize;
    text = re_all_tag
        .replace_all(&text, |caps: &regex::Captures| {
            let raw_tag = caps.get(0).map(|m| m.as_str()).unwrap_or("");
            let is_close = caps.get(1).map(|m| m.as_str() == "/").unwrap_or(false);
            let name = caps
                .get(2)
                .map(|m| m.as_str().to_ascii_lowercase())
                .unwrap_or_default();
            if name == "span" {
                if !is_close {
                    if raw_tag.contains("tg-spoiler") {
                        spoiler_span_depth += 1;
                        return raw_tag.to_string();
                    }
                    return String::new();
                }
                if spoiler_span_depth > 0 {
                    spoiler_span_depth -= 1;
                    return raw_tag.to_string();
                }
                return String::new();
            }
            if matches!(
                name.as_str(),
                "b" | "strong"
                    | "i"
                    | "em"
                    | "u"
                    | "ins"
                    | "s"
                    | "strike"
                    | "del"
                    | "a"
                    | "code"
                    | "pre"
                    | "blockquote"
                    | "tg-spoiler"
                    | "tg-time"
                    | "tg-emoji"
            ) {
                raw_tag.to_string()
            } else {
                String::new()
            }
        })
        .into_owned();

    collapse_excess_blank_lines(&text)
}

/// Converts a custom template that uses standard Telegram HTML tags into valid Telegram MarkdownV2.
pub(crate) fn html_to_telegram_markdown_v2(html: &str) -> String {
    let unescape_entities = |s: &str| {
        s.replace("&quot;", "\"")
            .replace("&gt;", ">")
            .replace("&lt;", "<")
            .replace("&amp;", "&")
    };
    let mut out = String::with_capacity(html.len() + 32);
    let bytes = html.as_bytes();
    let mut i = 0usize;
    let mut in_code = false;
    let mut in_quote = false;
    let mut quote_expandable = false;
    let mut quote_buf = String::new();

    let flush_quote = |buf: &mut String, expandable: bool, target: &mut String| {
        let q_lines: Vec<String> = buf.trim().lines().map(|l| l.to_string()).collect();
        if !q_lines.is_empty() {
            target.push_str(&wrap_markdown_v2_blockquote(&q_lines, expandable));
        }
        buf.clear();
    };

    while i < bytes.len() {
        if bytes[i] == b'<' {
            if let Some(rel_end) = html[i..].find('>') {
                let raw_tag = &html[i..=i + rel_end];
                let lower = raw_tag.to_ascii_lowercase();
                let dest = if in_quote { &mut quote_buf } else { &mut out };
                if lower.starts_with("<blockquote") {
                    in_quote = true;
                    quote_expandable = lower.contains("expandable");
                    quote_buf.clear();
                } else if lower == "</blockquote>" {
                    in_quote = false;
                    flush_quote(&mut quote_buf, quote_expandable, &mut out);
                } else if lower == "<b>"
                    || lower == "</b>"
                    || lower == "<strong>"
                    || lower == "</strong>"
                {
                    dest.push('*');
                } else if lower == "<i>" || lower == "</i>" || lower == "<em>" || lower == "</em>" {
                    dest.push('_');
                } else if lower == "<code>" {
                    in_code = true;
                    dest.push('`');
                } else if lower == "</code>" {
                    in_code = false;
                    dest.push('`');
                } else if lower == "<s>" || lower == "</s>" || lower == "<del>" || lower == "</del>"
                {
                    dest.push('~');
                } else if lower == "<u>" || lower == "</u>" {
                    dest.push_str("__");
                }
                i += rel_end + 1;
                continue;
            }
        }
        let next_tag = html[i..].find('<').map(|p| i + p).unwrap_or(html.len());
        let text_slice = unescape_entities(&html[i..next_tag]);
        let dest = if in_quote { &mut quote_buf } else { &mut out };
        if in_code {
            dest.push_str(&escape_telegram_markdown_v2_code(&text_slice));
        } else {
            dest.push_str(&escape_telegram_markdown_v2(&text_slice));
        }
        i = next_tag;
    }
    if in_quote {
        flush_quote(&mut quote_buf, quote_expandable, &mut out);
    }
    collapse_excess_blank_lines(&out)
}

pub(crate) fn preset_template_for(preset: &str, category: &str) -> &'static str {
    match (preset.trim(), category) {
        ("minimal", "realtime_strm" | "sync_task") => {
            "<b>⚡ {{task_name}}</b> · {{stats_compact}}{{#if first_item}} · <code>{{first_item}}</code>{{/if}}"
        }
        ("detailed", "realtime_strm" | "sync_task") => {
            "<b>{{icon}} {{event_label}} · {{task_name}}</b>\n\n⚙️ 模式：{{mode_cn}} · ⏱️ 耗时：{{duration}}\n📊 统计：{{stats_compact}}{{#if folder_count_label}}（{{folder_count_label}}）{{/if}}\n{{#if details_html}}\n\n{{details_html}}\n{{/if}}\n\n<i>🕒 {{timestamp_html}}</i>"
        }
        (_, "realtime_strm" | "sync_task") => {
            "<b>{{icon}} {{event_label}} · {{task_name}}</b>\n\n⚙️ 模式：{{mode_cn}} · ⏱️ 耗时：{{duration}}\n📊 统计：{{stats_compact}}{{#if folder_count_label}}（{{folder_count_label}}）{{/if}}\n{{#if details_html}}\n\n{{details_html}}\n{{/if}}\n\n<i>🕒 {{timestamp_html}}</i>"
        }
        ("minimal", "emby_event") => {
            "<b>{{icon}} {{header_name}}</b>{{#if library_name}} · 📂 {{library_name}}{{/if}}{{#if rating}} · ⭐ {{rating}}{{/if}}"
        }
        ("detailed", "emby_event") => {
            "<b>{{icon}} {{title_link_html}}</b> · 新入库\n\n📂 媒体库：{{#if library_name}}<b>{{library_name}}</b> · {{/if}}{{kind_cn}}{{#if rating}} · ⭐ <b>{{rating}}</b>{{/if}}\n{{#if quality}}💎 质量：{{quality_html}}{{/if}}\n{{#if release_group}}🏷️ 制作组：<b>{{release_group}}</b>{{/if}}\n{{#if language}}🌐 语言：{{language}}{{/if}}\n{{#if tmdb_id}}🔗 TMDB：<code>{{tmdb_id}}</code>{{/if}}\n{{#if item_path}}📍 路径：<code>{{item_path}}</code>{{/if}}{{#if overview}}\n\n<blockquote expandable>{{overview}}</blockquote>{{/if}}\n\n<i>🕒 {{timestamp_html}}</i>"
        }
        (_, "emby_event") => {
            "<b>{{icon}} {{title_link_html}}</b> · 新入库\n\n📂 媒体库：{{#if library_name}}<b>{{library_name}}</b> · {{/if}}{{kind_cn}}{{#if rating}} · ⭐ <b>{{rating}}</b>{{/if}}\n{{#if quality}}💎 质量：{{quality_html}}{{/if}}\n{{#if release_group}}🏷️ 制作组：<b>{{release_group}}</b>{{/if}}\n{{#if language}}🌐 语言：{{language}}{{/if}}\n{{#if tmdb_id}}🔗 TMDB：<code>{{tmdb_id}}</code>{{/if}}{{#if overview}}\n\n<blockquote expandable>{{overview}}</blockquote>{{/if}}\n\n<i>🕒 {{timestamp_html}}</i>"
        }
        ("minimal", "circuit_breaker") => "<b>🚨 {{title}}</b> · {{content}}",
        (_, "circuit_breaker") => {
            "<b>🚨 {{title}}</b>\n\n{{content}}\n\n<i>🕒 {{timestamp_html}}</i>"
        }
        _ => "<b>🔔 {{title}}</b>\n\n{{content}}\n\n<i>🕒 {{timestamp_html}}</i>",
    }
}

/// Default Rich Message HTML templates using a compact 2-column layout:
/// - `<p><b>...</b></p>` titles (avoids oversized `<h1>-<h6>` rendering)
/// - 2-column `<table bordered striped compact>` with `\u{00A0}` label locking for narrow screens
/// - Media library field and parsed media specs / release group
/// - Unified `language-diff` code block (inline for 1 folder, `<details>` for multiple folders)
pub(crate) fn rich_html_preset_template_for(preset: &str, category: &str) -> &'static str {
    match (preset.trim(), category) {
        ("minimal", "realtime_strm" | "sync_task") => {
            "<p><b>⚡ {{task_name}}</b> · {{stats_compact}}{{#if first_item}} · <code>{{first_item}}</code>{{/if}}</p>"
        }
        ("detailed", "realtime_strm" | "sync_task") => {
            "<p><b>{{icon}} {{event_label}} · {{task_name}}</b></p>\n<table bordered striped compact>\n<tr><td>⚙️\u{00A0}模式</td><td><b>{{mode_cn}}</b> · ⏱️ <b>{{duration}}</b></td></tr>\n<tr><td>📊\u{00A0}统计</td><td><b>{{stats_compact}}</b>{{#if folder_count_label}}（{{folder_count_label}}）{{/if}}</td></tr>\n</table>\n{{#if changes_diff_html}}\n{{changes_diff_html}}\n{{/if}}\n<footer>🕒 {{timestamp_html}} · StrmFlow</footer>"
        }
        (_, "realtime_strm" | "sync_task") => {
            "<p><b>{{icon}} {{event_label}} · {{task_name}}</b></p>\n<table bordered striped compact>\n<tr><td>⚙️\u{00A0}模式</td><td><b>{{mode_cn}}</b> · ⏱️ <b>{{duration}}</b></td></tr>\n<tr><td>📊\u{00A0}统计</td><td><b>{{stats_compact}}</b>{{#if folder_count_label}}（{{folder_count_label}}）{{/if}}</td></tr>\n</table>\n{{#if changes_diff_html}}\n{{changes_diff_html}}\n{{/if}}\n<footer>🕒 {{timestamp_html}} · StrmFlow</footer>"
        }
        ("minimal", "emby_event") => {
            "<p><b>{{icon}} {{title_link_html}}</b>{{#if library_name}} · 📂 {{library_name}}{{/if}}{{#if rating}} · ⭐ {{rating}}{{/if}}</p>"
        }
        ("detailed", "emby_event") => {
            "{{#if poster_html}}{{poster_html}}\n{{/if}}<p><b>{{icon}} {{title_link_html}}</b> · 新入库</p>\n<table bordered striped compact>\n<tr><td>📂\u{00A0}媒体库</td><td>{{#if library_name}}<b>{{library_name}}</b> · {{/if}}{{kind_cn}}</td></tr>\n{{#if rating}}<tr><td>⭐\u{00A0}评分</td><td><b>{{rating}}</b></td></tr>{{/if}}\n{{#if quality}}<tr><td>💎\u{00A0}质量</td><td>{{quality_html}}</td></tr>{{/if}}\n{{#if release_group}}<tr><td>🏷️\u{00A0}制作组</td><td><b>{{release_group}}</b></td></tr>{{/if}}\n{{#if language}}<tr><td>🌐\u{00A0}语言</td><td>{{language}}</td></tr>{{/if}}\n{{#if tmdb_id}}<tr><td>🔗\u{00A0}TMDB</td><td><code>{{tmdb_id}}</code></td></tr>{{/if}}\n{{#if item_path}}<tr><td>📍\u{00A0}路径</td><td><code>{{item_path}}</code></td></tr>{{/if}}\n</table>\n{{#if overview}}\n<details><summary>📝 剧情简介</summary><p>{{overview}}</p></details>\n{{/if}}\n<footer>🕒 {{timestamp_html}} · Emby</footer>"
        }
        (_, "emby_event") => {
            "{{#if poster_html}}{{poster_html}}\n{{/if}}<p><b>{{icon}} {{title_link_html}}</b> · 新入库</p>\n<table bordered striped compact>\n<tr><td>📂\u{00A0}媒体库</td><td>{{#if library_name}}<b>{{library_name}}</b> · {{/if}}{{kind_cn}}</td></tr>\n{{#if rating}}<tr><td>⭐\u{00A0}评分</td><td><b>{{rating}}</b></td></tr>{{/if}}\n{{#if quality}}<tr><td>💎\u{00A0}质量</td><td>{{quality_html}}</td></tr>{{/if}}\n{{#if release_group}}<tr><td>🏷️\u{00A0}制作组</td><td><b>{{release_group}}</b></td></tr>{{/if}}\n{{#if language}}<tr><td>🌐\u{00A0}语言</td><td>{{language}}</td></tr>{{/if}}\n{{#if tmdb_id}}<tr><td>🔗\u{00A0}TMDB</td><td><code>{{tmdb_id}}</code></td></tr>{{/if}}\n</table>\n{{#if overview}}\n<details><summary>📝 剧情简介</summary><p>{{overview}}</p></details>\n{{/if}}\n<footer>🕒 {{timestamp_html}} · Emby</footer>"
        }
        ("minimal", "circuit_breaker") => "<p><b>🚨 {{title}}</b> · {{content}}</p>",
        (_, "circuit_breaker") => {
            "<p><b>🚨 {{title}}</b></p>\n{{alert_table_html}}\n<footer>🕒 {{timestamp_html}} · StrmFlow 安全保护</footer>"
        }
        _ => {
            "<p><b>🔔 {{title}}</b></p>\n{{alert_table_html}}\n<footer>🕒 {{timestamp_html}} · StrmFlow</footer>"
        }
    }
}

fn build_sync_common_vars(
    tg: &TelegramChannelConfig,
    category: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
    mp: MpNamingTemplates<'_>,
) -> (HashMap<&'static str, String>, i64) {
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
    let first_item = events
        .first()
        .map(|ev| {
            let norm = ev.local_path.replace('\\', "/");
            Path::new(&norm)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| ev.local_path.clone())
        })
        .unwrap_or_default();
    let grouped = group_sync_events(events, 60);
    let folder_count = grouped.len();
    let folder_count_label = if folder_count >= 2 {
        format!("{} 目录", folder_count)
    } else {
        String::new()
    };
    let top_folder = grouped.keys().next().cloned().unwrap_or_default();
    let max_folders = if tg.template_preset == "detailed" {
        12
    } else {
        8
    };
    let now = Local::now();
    let unix_ts = now.timestamp();
    let timestamp = now.format("%Y-%m-%d %H:%M:%S").to_string();
    let timestamp_html = format_tg_time_html(unix_ts, &timestamp);
    let details_html = format_sync_details_html(events, max_folders);
    let changes_diff = format_sync_changes_diff_text(events, max_folders);
    let changes_diff_html = format_sync_changes_diff_rich_html(events, max_folders);
    let details_rich_table_html = format_sync_details_rich_table_html(events, max_folders);

    let mut specs = ParsedMediaSpecs::default();
    if folder_count <= 1 {
        for ev in events {
            let mut candidate =
                parse_media_specs_with_templates(&ev.cloud_rel_path, "", mp.movie, mp.tv).specs;
            candidate.merge_fallback(
                parse_media_specs_with_templates(&ev.local_path, "", mp.movie, mp.tv).specs,
            );
            if !candidate.is_empty() {
                specs = candidate;
                break;
            }
        }
    }
    let format_spec_pills = |tokens: &[String]| -> String {
        tokens
            .iter()
            .map(|t| format!("<code>{}</code>", escape_telegram_html(t)))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let raw_quality = specs.quality_label();
    let media_specs = specs.summary_line();
    let quality = if raw_quality.is_empty() {
        media_specs.clone()
    } else {
        raw_quality.clone()
    };
    let mut quality_pills: Vec<String> = Vec::new();
    if !raw_quality.is_empty() {
        quality_pills.push(raw_quality);
    }
    if !specs.video_codec.is_empty() {
        quality_pills.push(specs.video_codec.clone());
    }
    if !specs.hdr_range.is_empty() {
        quality_pills.push(specs.hdr_range.clone());
    } else if !specs.bit_depth.is_empty() {
        quality_pills.push(specs.bit_depth.clone());
    }
    if !specs.audio_codec.is_empty() {
        quality_pills.push(specs.audio_codec.clone());
    }
    let quality_html = format_spec_pills(&quality_pills);
    let video_specs = specs.video_summary_line();
    let video_specs_html = format_spec_pills(&specs.video_tokens());
    let media_specs_html = format_spec_pills(&specs.spec_tokens());
    let has_media_specs = if !media_specs.is_empty() || !specs.release_group.is_empty() {
        "1".to_string()
    } else {
        String::new()
    };

    let vars = HashMap::from([
        ("app_name", "StrmFlow".to_string()),
        ("icon", icon.to_string()),
        ("event_label", event_label.to_string()),
        ("task_name", stats.task_name.clone()),
        ("mode", stats.mode.clone()),
        ("mode_cn", mode_cn.to_string()),
        ("trigger_source", mode_cn.to_string()),
        ("duration", duration),
        ("stats_compact", stats_compact.clone()),
        ("stats_summary", stats_compact),
        ("strm_created", stats.strm_created.to_string()),
        ("strm_added", stats.strm_created.to_string()),
        ("strm_deleted", stats.strm_deleted.to_string()),
        ("meta_downloaded", stats.meta_downloaded.to_string()),
        ("meta_added", stats.meta_downloaded.to_string()),
        ("meta_deleted", stats.meta_deleted_or_gc.to_string()),
        (
            "folders_fast_deleted",
            stats.folders_fast_deleted.to_string(),
        ),
        ("folder_count", folder_count.to_string()),
        ("folder_count_label", folder_count_label),
        ("change_count", events.len().to_string()),
        ("top_folder", top_folder),
        ("first_item", first_item),
        ("quality", quality),
        ("quality_html", quality_html),
        ("resolution", specs.resolution),
        ("media_source", specs.source),
        ("video_codec", specs.video_codec),
        ("hdr_range", specs.hdr_range),
        ("bit_depth", specs.bit_depth),
        ("audio_codec", specs.audio_codec),
        ("release_group", specs.release_group),
        ("language", specs.language),
        ("video_specs", video_specs),
        ("video_specs_html", video_specs_html),
        ("media_specs", media_specs),
        ("media_specs_html", media_specs_html),
        ("has_media_specs", has_media_specs),
        ("changes_diff", changes_diff),
        ("changes_diff_html", changes_diff_html.clone()),
        ("details_html", details_html),
        ("details_rich_html", changes_diff_html),
        ("details_rich_table_html", details_rich_table_html),
        ("timestamp", timestamp),
        ("unix_time", unix_ts.to_string()),
        ("timestamp_html", timestamp_html.clone()),
        ("tg_time", timestamp_html),
    ]);
    (vars, unix_ts)
}

fn sync_raw_html_vars() -> HashSet<&'static str> {
    HashSet::from([
        "details_html",
        "details_rich_html",
        "details_rich_table_html",
        "changes_diff_html",
        "quality_html",
        "video_specs_html",
        "media_specs_html",
        "timestamp_html",
        "tg_time",
    ])
}

pub(crate) fn render_sync_telegram_html(
    tg: &TelegramChannelConfig,
    category: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
) -> String {
    render_sync_telegram_html_with_mp(tg, category, stats, events, MpNamingTemplates::default())
}

pub(crate) fn render_sync_telegram_html_with_mp(
    tg: &TelegramChannelConfig,
    category: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
    mp: MpNamingTemplates<'_>,
) -> String {
    let (vars, _) = build_sync_common_vars(tg, category, stats, events, mp);
    let raw_html_vars = sync_raw_html_vars();
    let custom = tg
        .custom_templates
        .get(category)
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let tpl = custom.unwrap_or_else(|| preset_template_for(&tg.template_preset, category));
    render_template_str(tpl, &vars, &raw_html_vars)
}

pub(crate) fn render_sync_telegram_rich_html(
    tg: &TelegramChannelConfig,
    category: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
) -> String {
    render_sync_telegram_rich_html_with_mp(
        tg,
        category,
        stats,
        events,
        MpNamingTemplates::default(),
    )
}

pub(crate) fn render_sync_telegram_rich_html_with_mp(
    tg: &TelegramChannelConfig,
    category: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
    mp: MpNamingTemplates<'_>,
) -> String {
    let (vars, _) = build_sync_common_vars(tg, category, stats, events, mp);
    let raw_html_vars = sync_raw_html_vars();
    let custom = tg
        .custom_rich_templates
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
        });
    let tpl =
        custom.unwrap_or_else(|| rich_html_preset_template_for(&tg.template_preset, category));
    render_template_str(tpl, &vars, &raw_html_vars)
}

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
        let max_folders = if tg.template_preset == "detailed" {
            12
        } else {
            8
        };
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
    let max_folders = if tg.template_preset == "detailed" {
        12
    } else {
        8
    };
    let details = format_sync_details_rich_markdown(events, max_folders);
    let ts = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();

    match tg.template_preset.trim() {
        "minimal" => {
            let first = events
                .first()
                .map(|ev| {
                    let norm = ev.local_path.replace('\\', "/");
                    Path::new(&norm)
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| ev.local_path.clone())
                })
                .unwrap_or_default();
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
        let max_folders = if tg.template_preset == "detailed" {
            12
        } else {
            8
        };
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
    let max_folders = if tg.template_preset == "detailed" {
        12
    } else {
        8
    };
    let details = format_sync_details_markdown_v2(events, max_folders);
    let now = Local::now();
    let ts_str = now.format("%Y-%m-%d %H:%M:%S").to_string();
    let ts_token = format_tg_time_markdown_v2(now.timestamp(), &ts_str);

    match tg.template_preset.trim() {
        "minimal" => {
            let first = events
                .first()
                .map(|ev| {
                    let norm = ev.local_path.replace('\\', "/");
                    Path::new(&norm)
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| ev.local_path.clone())
                })
                .unwrap_or_default();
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

fn resolve_emby_play_url(card: &EmbyMediaNotifyCard) -> String {
    let pub_link = card.public_link.trim().trim_end_matches('/');
    if !(pub_link.starts_with("http://") || pub_link.starts_with("https://")) {
        return String::new();
    }
    let target_id = if !card.item_id.trim().is_empty() {
        card.item_id.trim()
    } else {
        card.series_id.trim()
    };
    if !target_id.is_empty() && !pub_link.contains("#!/item") {
        format!("{}/web/index.html#!/item?id={}", pub_link, target_id)
    } else {
        pub_link.to_string()
    }
}

fn resolve_emby_tmdb_url(card: &EmbyMediaNotifyCard) -> String {
    let tmdb = card.tmdb_id.trim();
    if !tmdb.is_empty() && tmdb.chars().all(|c| c.is_ascii_digit()) {
        let kind = if card.media_kind == "movie" {
            "movie"
        } else {
            "tv"
        };
        format!("https://www.themoviedb.org/{}/{}", kind, tmdb)
    } else {
        String::new()
    }
}

fn resolve_emby_imdb_url(card: &EmbyMediaNotifyCard) -> String {
    let imdb = card.imdb_id.trim();
    if imdb.starts_with("tt") && imdb.len() > 2 && imdb[2..].chars().all(|c| c.is_ascii_digit()) {
        format!("https://www.imdb.com/title/{}/", imdb)
    } else {
        String::new()
    }
}

fn build_emby_common_vars(
    card: &EmbyMediaNotifyCard,
    include_inline_poster: bool,
    mp: MpNamingTemplates<'_>,
) -> (HashMap<&'static str, String>, i64) {
    let (icon, kind_cn, header_name) = build_emby_header_parts(card);
    let now = Local::now();
    let unix_ts = now.timestamp();
    let ts = if card.timestamp.trim().is_empty() {
        now.format("%Y-%m-%d %H:%M:%S").to_string()
    } else {
        card.timestamp.trim().to_string()
    };
    let timestamp_html = format_tg_time_html(unix_ts, &ts);
    let rating_str = card.rating.and_then(format_emby_rating).unwrap_or_default();
    let overview = if card.overview.trim().is_empty() {
        String::new()
    } else {
        truncate_chars_with_ellipsis(card.overview.trim(), TELEGRAM_OVERVIEW_MAX_CHARS)
    };
    let poster_html = if include_inline_poster {
        "<img src=\"tg://photo?id=poster\" alt=\"海报\"/>".to_string()
    } else {
        String::new()
    };
    let play_url = resolve_emby_play_url(card);
    let tmdb_url = resolve_emby_tmdb_url(card);
    let imdb_url = resolve_emby_imdb_url(card);
    let primary_href = if !play_url.is_empty() {
        &play_url
    } else if !tmdb_url.is_empty() {
        &tmdb_url
    } else {
        &imdb_url
    };
    let title_link_html = if !primary_href.is_empty() {
        format!(
            "<a href=\"{}\">{}</a>",
            escape_telegram_html(primary_href),
            escape_telegram_html(&header_name)
        )
    } else {
        escape_telegram_html(&header_name)
    };
    let lib = card.library_name.trim();
    let category_path = if lib.is_empty() {
        kind_cn.to_string()
    } else {
        format!("{} / {}", kind_cn, lib)
    };
    let has_ids = if !card.tmdb_id.trim().is_empty() || !card.imdb_id.trim().is_empty() {
        "1".to_string()
    } else {
        String::new()
    };
    let both_ids = if !card.tmdb_id.trim().is_empty() && !card.imdb_id.trim().is_empty() {
        "1".to_string()
    } else {
        String::new()
    };

    let mut specs = ParsedMediaSpecs {
        resolution: card.resolution.trim().to_string(),
        source: card.media_source.trim().to_string(),
        video_codec: card.video_codec.trim().to_string(),
        hdr_range: card.hdr_range.trim().to_string(),
        bit_depth: card.bit_depth.trim().to_string(),
        audio_codec: card.audio_codec.trim().to_string(),
        release_group: card.release_group.trim().to_string(),
        language: card.language.trim().to_string(),
    };
    if !card.suppress_path_spec_fallback && !card.item_path.trim().is_empty() {
        specs.merge_fallback(
            parse_media_specs_with_templates(&card.item_path, &card.media_kind, mp.movie, mp.tv)
                .specs,
        );
    }
    let format_spec_pills = |tokens: &[String]| -> String {
        tokens
            .iter()
            .map(|t| format!("<code>{}</code>", escape_telegram_html(t)))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let raw_quality = specs.quality_label();
    let media_specs = specs.summary_line();
    let quality = if raw_quality.is_empty() {
        media_specs.clone()
    } else {
        raw_quality.clone()
    };
    let mut quality_pills: Vec<String> = Vec::new();
    if !raw_quality.is_empty() {
        quality_pills.push(raw_quality);
    }
    if !specs.video_codec.is_empty() {
        quality_pills.push(specs.video_codec.clone());
    }
    if !specs.hdr_range.is_empty() {
        quality_pills.push(specs.hdr_range.clone());
    } else if !specs.bit_depth.is_empty() {
        quality_pills.push(specs.bit_depth.clone());
    }
    if !specs.audio_codec.is_empty() {
        quality_pills.push(specs.audio_codec.clone());
    }
    let quality_html = format_spec_pills(&quality_pills);
    let video_specs = specs.video_summary_line();
    let video_specs_html = format_spec_pills(&specs.video_tokens());
    let media_specs_html = format_spec_pills(&specs.spec_tokens());
    let has_media_specs = if !media_specs.is_empty() || !specs.release_group.is_empty() {
        "1".to_string()
    } else {
        String::new()
    };

    let vars = HashMap::from([
        ("app_name", "StrmFlow".to_string()),
        ("icon", icon.to_string()),
        ("kind_cn", kind_cn.to_string()),
        ("category_path", category_path),
        ("header_name", header_name),
        ("title_link_html", title_link_html),
        ("title", card.title.trim().to_string()),
        ("episode_label", card.episode_label.trim().to_string()),
        ("season_episode", card.episode_label.trim().to_string()),
        (
            "year",
            card.year
                .filter(|&y| y > 0)
                .map(|y| y.to_string())
                .unwrap_or_default(),
        ),
        ("rating", rating_str),
        ("library_name", lib.to_string()),
        ("quality", quality),
        ("quality_html", quality_html),
        ("resolution", specs.resolution),
        ("media_source", specs.source),
        ("video_codec", specs.video_codec),
        ("hdr_range", specs.hdr_range),
        ("bit_depth", specs.bit_depth),
        ("audio_codec", specs.audio_codec),
        ("release_group", specs.release_group),
        ("language", specs.language),
        ("video_specs", video_specs),
        ("video_specs_html", video_specs_html),
        ("media_specs", media_specs),
        ("media_specs_html", media_specs_html),
        ("has_media_specs", has_media_specs),
        ("tmdb_id", card.tmdb_id.trim().to_string()),
        ("tmdb_url", tmdb_url),
        ("imdb_id", card.imdb_id.trim().to_string()),
        ("imdb_url", imdb_url),
        ("has_ids", has_ids),
        ("both_ids", both_ids),
        ("overview", overview),
        ("item_path", card.item_path.trim().to_string()),
        ("public_link", play_url.clone()),
        ("emby_url", play_url.clone()),
        ("play_url", play_url),
        ("timestamp", ts),
        ("unix_time", unix_ts.to_string()),
        ("timestamp_html", timestamp_html.clone()),
        ("tg_time", timestamp_html),
        ("poster_html", poster_html),
    ]);
    (vars, unix_ts)
}

fn emby_raw_html_vars() -> HashSet<&'static str> {
    HashSet::from([
        "timestamp_html",
        "tg_time",
        "poster_html",
        "title_link_html",
        "quality_html",
        "video_specs_html",
        "media_specs_html",
    ])
}

pub(crate) fn render_emby_telegram_html(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
) -> String {
    render_emby_telegram_html_with_mp(tg, card, MpNamingTemplates::default())
}

pub(crate) fn render_emby_telegram_html_with_mp(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
    mp: MpNamingTemplates<'_>,
) -> String {
    let (vars, _) = build_emby_common_vars(card, false, mp);
    let raw_html_vars = emby_raw_html_vars();
    let custom = tg
        .custom_templates
        .get("emby_event")
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let tpl = custom.unwrap_or_else(|| preset_template_for(&tg.template_preset, "emby_event"));
    render_template_str(tpl, &vars, &raw_html_vars)
}

pub(crate) fn render_emby_telegram_rich_html(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
    include_inline_poster: bool,
) -> String {
    render_emby_telegram_rich_html_with_mp(
        tg,
        card,
        include_inline_poster,
        MpNamingTemplates::default(),
    )
}

pub(crate) fn render_emby_telegram_rich_html_with_mp(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
    include_inline_poster: bool,
    mp: MpNamingTemplates<'_>,
) -> String {
    let (vars, _) = build_emby_common_vars(card, include_inline_poster, mp);
    let raw_html_vars = emby_raw_html_vars();
    let custom = tg
        .custom_rich_templates
        .get("emby_event")
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            tg.custom_templates
                .get("emby_event")
                .map(String::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        });
    let tpl =
        custom.unwrap_or_else(|| rich_html_preset_template_for(&tg.template_preset, "emby_event"));
    let rendered = render_template_str(tpl, &vars, &raw_html_vars);
    if include_inline_poster && !rendered.to_ascii_lowercase().contains("<img") {
        format!(
            "<img src=\"tg://photo?id=poster\" alt=\"海报\"/>\n{}",
            rendered
        )
    } else {
        rendered
    }
}

pub(crate) fn render_emby_telegram_rich_markdown(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
    include_inline_poster: bool,
) -> String {
    let (icon, kind_cn, header_name) = build_emby_header_parts(card);
    let ts = if card.timestamp.trim().is_empty() {
        Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
    } else {
        card.timestamp.trim().to_string()
    };
    let rating_str = card.rating.and_then(format_emby_rating).unwrap_or_default();
    let overview = if card.overview.trim().is_empty() {
        String::new()
    } else {
        truncate_chars_with_ellipsis(card.overview.trim(), TELEGRAM_OVERVIEW_MAX_CHARS)
    };

    let mut lines: Vec<String> = Vec::new();
    if include_inline_poster {
        lines.push("![海报](tg://photo?id=poster)".to_string());
        lines.push(String::new());
    }
    match tg.template_preset.trim() {
        "minimal" => {
            let mut row = format!("**{} {}**", icon, header_name);
            if !card.library_name.trim().is_empty() {
                row.push_str(&format!(" · 📂 {}", card.library_name.trim()));
            }
            if !rating_str.is_empty() {
                row.push_str(&format!(" · ⭐ {}", rating_str));
            }
            lines.push(row);
        }
        "detailed" => {
            lines.push(format!("**{} {} · 新入库**", icon, header_name));
            lines.push(String::new());
            lines.push("| 类型 | 媒体库 | 评分 |".to_string());
            lines.push("| --- | --- | --- |".to_string());
            let lib = if card.library_name.trim().is_empty() {
                "-".to_string()
            } else {
                escape_rich_markdown_inline(card.library_name.trim())
            };
            let rate = if rating_str.is_empty() {
                "-".to_string()
            } else {
                format!("⭐ {}", rating_str)
            };
            lines.push(format!("| {} | {} | {} |", kind_cn, lib, rate));
            if !card.tmdb_id.trim().is_empty() || !card.imdb_id.trim().is_empty() {
                let mut ids = Vec::new();
                if !card.tmdb_id.trim().is_empty() {
                    ids.push(format!("🎬 TMDB `{}`", card.tmdb_id.trim()));
                }
                if !card.imdb_id.trim().is_empty() {
                    ids.push(format!("🎞️ IMDb `{}`", card.imdb_id.trim()));
                }
                lines.push(String::new());
                lines.push(ids.join(" · "));
            }
            if !overview.is_empty() {
                lines.push(String::new());
                lines.push(format!("📝 {}", overview));
            }
            lines.push(String::new());
            lines.push("---".to_string());
            lines.push(format!("*🕒 {} · Emby*", ts));
        }
        _ => {
            lines.push(format!("**{} {} · 新入库**", icon, header_name));
            let mut meta = Vec::new();
            if !rating_str.is_empty() {
                meta.push(format!("⭐ {}", rating_str));
            }
            meta.push(kind_cn.to_string());
            if !card.library_name.trim().is_empty() {
                meta.push(format!("📂 {}", card.library_name.trim()));
            }
            if !card.tmdb_id.trim().is_empty() {
                meta.push(format!("TMDB `{}`", card.tmdb_id.trim()));
            }
            lines.push(meta.join(" · "));
            if !overview.is_empty() {
                lines.push(String::new());
                lines.push(format!("📝 {}", overview));
            }
            lines.push(String::new());
            lines.push(format!("*🕒 {}*", ts));
        }
    }
    lines.join("\n")
}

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
    let overview = if card.overview.trim().is_empty() {
        String::new()
    } else {
        truncate_chars_with_ellipsis(card.overview.trim(), TELEGRAM_OVERVIEW_MAX_CHARS)
    };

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

fn build_generic_vars(title: &str, content: &str) -> (HashMap<&'static str, String>, i64) {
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

fn is_allowed_button_url(raw: &str) -> bool {
    let u = raw.trim();
    if u.is_empty() || u.len() > 2048 || u.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let Ok(parsed) = reqwest::Url::parse(u) else {
        return false;
    };
    match parsed.scheme() {
        "https" | "http" => parsed.host_str().is_some_and(|h| !h.is_empty()),
        "tg" => true,
        _ => false,
    }
}

fn render_custom_inline_keyboard_rows(
    rows_tpl: &[Vec<TelegramInlineButtonTemplate>],
    vars: &HashMap<&'static str, String>,
) -> Option<Value> {
    let mut rows: Vec<Vec<Value>> = Vec::new();
    let empty_raw: HashSet<&str> = HashSet::new();
    for row_tpl in rows_tpl.iter().take(8) {
        let mut rendered_row: Vec<Value> = Vec::new();
        for btn in row_tpl.iter().take(4) {
            let text = render_template_with_escaper(&btn.text, vars, &empty_raw, str::to_string)
                .trim()
                .to_string();
            let url = render_template_with_escaper(&btn.url, vars, &empty_raw, str::to_string)
                .trim()
                .to_string();
            if text.is_empty() || !is_allowed_button_url(&url) {
                continue;
            }
            let style = btn.style.trim().to_ascii_lowercase();
            let obj = match style.as_str() {
                "primary" | "success" | "danger" => json!({
                    "text": text,
                    "url": url,
                    "style": style,
                }),
                _ => json!({
                    "text": text,
                    "url": url,
                }),
            };
            rendered_row.push(obj);
        }
        if !rendered_row.is_empty() {
            rows.push(rendered_row);
        }
    }
    if rows.is_empty() {
        None
    } else {
        Some(json!({ "inline_keyboard": rows }))
    }
}

pub(crate) fn build_emby_event_inline_keyboard(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
) -> Option<Value> {
    build_emby_event_inline_keyboard_with_mp(tg, card, MpNamingTemplates::default())
}

pub(crate) fn build_emby_event_inline_keyboard_with_mp(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
    mp: MpNamingTemplates<'_>,
) -> Option<Value> {
    if !tg.enable_inline_buttons {
        return None;
    }
    if let Some(custom_rows) = tg.custom_inline_buttons.get("emby_event") {
        let (vars, _) = build_emby_common_vars(card, false, mp);
        return render_custom_inline_keyboard_rows(custom_rows, &vars);
    }
    build_emby_inline_keyboard(card)
}

pub(crate) fn build_sync_event_inline_keyboard(
    tg: &TelegramChannelConfig,
    category: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
) -> Option<Value> {
    build_sync_event_inline_keyboard_with_mp(
        tg,
        category,
        stats,
        events,
        MpNamingTemplates::default(),
    )
}

pub(crate) fn build_sync_event_inline_keyboard_with_mp(
    tg: &TelegramChannelConfig,
    category: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
    mp: MpNamingTemplates<'_>,
) -> Option<Value> {
    if !tg.enable_inline_buttons {
        return None;
    }
    let custom_rows = tg.custom_inline_buttons.get(category)?;
    let (vars, _) = build_sync_common_vars(tg, category, stats, events, mp);
    render_custom_inline_keyboard_rows(custom_rows, &vars)
}

pub(crate) fn build_generic_event_inline_keyboard(
    tg: &TelegramChannelConfig,
    category: &str,
    title: &str,
    content: &str,
) -> Option<Value> {
    if !tg.enable_inline_buttons || is_structured_telegram_category(category) {
        return None;
    }
    let custom_rows = tg.custom_inline_buttons.get(category)?;
    let (vars, _) = build_generic_vars(title, content);
    render_custom_inline_keyboard_rows(custom_rows, &vars)
}

/// Builds a mobile-safe 2-row pyramid inline keyboard for Emby notifications:
/// Row 1: full-width primary play CTA (`▶️ 在 Emby 中播放`)
/// Row 2: external links (`🎬 TMDB` | `🎞️ IMDb`)
pub(crate) fn build_emby_inline_keyboard(card: &EmbyMediaNotifyCard) -> Option<Value> {
    let mut rows: Vec<Vec<Value>> = Vec::new();
    let play_url = resolve_emby_play_url(card);
    if !play_url.is_empty() {
        rows.push(vec![json!({
            "text": "▶️ 在 Emby 中播放",
            "url": play_url,
            "style": "primary"
        })]);
    }
    let mut secondary_row: Vec<Value> = Vec::new();
    let tmdb_url = resolve_emby_tmdb_url(card);
    if !tmdb_url.is_empty() {
        secondary_row.push(json!({
            "text": "🎬 TMDB",
            "url": tmdb_url
        }));
    }
    let imdb_url = resolve_emby_imdb_url(card);
    if !imdb_url.is_empty() {
        secondary_row.push(json!({
            "text": "🎞️ IMDb",
            "url": imdb_url
        }));
    }
    if !secondary_row.is_empty() {
        rows.push(secondary_row);
    }
    if rows.is_empty() {
        None
    } else {
        Some(json!({ "inline_keyboard": rows }))
    }
}

/// Transpiles a Standard Telegram HTML template into a Rich Message HTML template.
pub fn transpile_standard_to_rich_html(category: &str, standard_template: &str) -> String {
    let trimmed = standard_template.trim();
    if trimmed.is_empty() {
        return rich_html_preset_template_for("compact", category).to_string();
    }

    let normalized_src = trimmed.replace("{{/if}}{{#if ", "{{/if}}\n{{#if ");
    let mut title_line: Option<String> = None;
    let mut kv_pairs: Vec<(Option<String>, String, String)> = Vec::new();
    let mut detail_blocks: Vec<String> = Vec::new();
    let mut footer_line: Option<String> = None;

    for raw_line in normalized_src.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if title_line.is_none() && (line.starts_with("<b>") || line.starts_with("<strong>")) {
            title_line = Some(format!("<p>{}</p>", line));
            continue;
        }
        if line.contains("{{timestamp_html}}")
            || line.contains("{{tg_time}}")
            || line.contains("{{timestamp}}")
        {
            let cleaned = line
                .trim_start_matches("<i>")
                .trim_end_matches("</i>")
                .trim();
            let suffix = if category == "emby_event" {
                "Emby"
            } else if category == "circuit_breaker" {
                "StrmFlow 安全保护"
            } else {
                "StrmFlow"
            };
            footer_line = Some(format!("<footer>{} · {}</footer>", cleaned, suffix));
            continue;
        }
        if line.contains("{{details_html}}") {
            detail_blocks.push(line.replace("{{details_html}}", "{{changes_diff_html}}"));
            continue;
        }
        if line.contains("{{overview}}") {
            detail_blocks.push(
                "{{#if overview}}\n<details><summary>📝 剧情简介</summary><p>{{overview}}</p></details>\n{{/if}}"
                    .to_string(),
            );
            continue;
        }
        if line.contains("{{content}}") {
            detail_blocks.push("{{alert_table_html}}".to_string());
            continue;
        }

        // Split compound ` · ` KV segments on a single line only at top-level (if_depth == 0)
        let segs = split_top_level_middot(line);
        let mut parsed_any_kv = false;
        for seg in &segs {
            let s = seg.trim();
            if let Some((k_part, v_part)) = s.split_once('：') {
                let (clean_k, stripped_if_tokens) = strip_leading_if_wrapper(k_part.trim());
                let (clean_v, stripped_endif_count) = if !stripped_if_tokens.is_empty() {
                    strip_trailing_endif_wrapper(v_part.trim(), stripped_if_tokens.len())
                } else {
                    (v_part.trim().to_string(), 0)
                };
                let row_cond = if stripped_if_tokens.len() == 1 && stripped_endif_count == 1 {
                    stripped_if_tokens.into_iter().next()
                } else {
                    None
                };
                if !clean_k.is_empty()
                    && !clean_v.is_empty()
                    && clean_k.chars().count() <= 14
                    && !clean_k.contains('<')
                {
                    kv_pairs.push((row_cond, clean_k.replace(' ', "\u{00A0}"), clean_v));
                    parsed_any_kv = true;
                }
            }
        }
        if !parsed_any_kv {
            if line.starts_with("{{#if ") || line == "{{/if}}" {
                // Skip orphaned structural wrappers from multi-line standard templates
                continue;
            }
            detail_blocks.push(format!("<p>{}</p>", line));
        }
    }

    let mut out: Vec<String> = Vec::new();
    if category == "emby_event" {
        out.push("{{#if poster_html}}{{poster_html}}".to_string());
        if let Some(t) = title_line {
            out.push(format!("{{/if}}{}", t));
        } else {
            out.push("{{/if}}<p><b>{{icon}} {{title_link_html}}</b> · 新入库</p>".to_string());
        }
    } else if let Some(t) = title_line {
        out.push(t);
    }

    if !kv_pairs.is_empty() {
        let mut tbl = String::from("<table bordered striped compact>\n");
        for (row_cond, k, v) in &kv_pairs {
            if let Some(cond) = row_cond {
                tbl.push_str(&format!(
                    "{{{{#if {}}}}}<tr><td>{}</td><td>{}</td></tr>{{{{/if}}}}\n",
                    cond, k, v
                ));
            } else {
                tbl.push_str(&format!("<tr><td>{}</td><td>{}</td></tr>\n", k, v));
            }
        }
        tbl.push_str("</table>");
        out.push(tbl);
    }

    for blk in detail_blocks {
        out.push(blk);
    }
    if let Some(f) = footer_line {
        out.push(f);
    }

    collapse_excess_blank_lines(&out.join("\n"))
}

fn split_top_level_middot(line: &str) -> Vec<&str> {
    let sep = " · ";
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < line.len() {
        let rest = &line[i..];
        if rest.starts_with("{{#if ") {
            if let Some(end) = rest.find("}}") {
                depth += 1;
                i += end + 2;
                continue;
            }
        } else if rest.starts_with("{{/if}}") {
            depth = depth.saturating_sub(1);
            i += 7;
            continue;
        } else if depth == 0 && rest.starts_with(sep) {
            parts.push(&line[start..i]);
            i += sep.len();
            start = i;
            continue;
        }
        let ch_len = rest.chars().next().map(char::len_utf8).unwrap_or(1);
        i += ch_len;
    }
    parts.push(&line[start..]);
    parts
}

fn strip_leading_if_wrapper(s: &str) -> (String, Vec<String>) {
    let mut cur = s.trim();
    let mut vars = Vec::new();
    while cur.starts_with("{{#if ") {
        if let Some(end) = cur.find("}}") {
            let var = cur[6..end].trim().to_string();
            cur = cur[end + 2..].trim();
            vars.push(var);
        } else {
            break;
        }
    }
    (cur.to_string(), vars)
}

fn strip_trailing_endif_wrapper(s: &str, max_count: usize) -> (String, usize) {
    let mut cur = s.trim();
    let mut stripped_count = 0usize;
    while stripped_count < max_count {
        if let Some(stripped) = cur.strip_suffix("{{/if}}") {
            cur = stripped.trim();
            stripped_count += 1;
        } else {
            break;
        }
    }
    (cur.to_string(), stripped_count)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramStudioScenarioPreview {
    pub scenario: String,
    pub label: String,
    pub standard_html: String,
    pub rich_html: String,
    pub has_poster: bool,
    pub has_buttons: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramTemplateValidationResult {
    pub valid: bool,
    pub standard_errors: Vec<TemplateDiagnostic>,
    pub rich_errors: Vec<TemplateDiagnostic>,
    pub warnings: Vec<TemplateDiagnostic>,
    pub previews: Vec<TelegramStudioScenarioPreview>,
}

pub struct TelegramStudioSample {
    pub scenario: &'static str,
    pub label: &'static str,
    pub sync_stats: Option<SyncExecutionStats>,
    pub sync_events: Vec<DownstreamChangeEvent>,
    pub emby_card: Option<EmbyMediaNotifyCard>,
    pub generic_title: String,
    pub generic_content: String,
}

pub fn build_telegram_studio_samples(event: &str) -> Vec<TelegramStudioSample> {
    let now_str = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    match event {
        "realtime_strm" => vec![
            TelegramStudioSample {
                scenario: "single",
                label: "单目录",
                sync_stats: Some(SyncExecutionStats {
                    task_name: "Aniup".into(),
                    mode: "RealtimeWebhook".into(),
                    duration_ms: 12,
                    strm_created: 2,
                    meta_downloaded: 1,
                    ..Default::default()
                }),
                sync_events: vec![
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path:
                            "/葬送的芙莉莲 (2023)/Season 4/[NC-Raws] 葬送的芙莉莲 - S04E05 [Baha][WEB-DL][1080p][HEVC 10bit][AAC].mkv"
                                .into(),
                        local_path: "/mnt/strm/Aniup/葬送的芙莉莲 (2023)/Season 4/S04E05.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path:
                            "/葬送的芙莉莲 (2023)/Season 4/[NC-Raws] 葬送的芙莉莲 - S04E06 [Baha][WEB-DL][1080p][HEVC 10bit][AAC].mkv"
                                .into(),
                        local_path: "/mnt/strm/Aniup/葬送的芙莉莲 (2023)/Season 4/S04E06.strm".into(),
                        file_size: 128,
                    },
                ],
                emby_card: None,
                generic_title: String::new(),
                generic_content: String::new(),
            },
            TelegramStudioSample {
                scenario: "multi",
                label: "多目录",
                sync_stats: Some(SyncExecutionStats {
                    task_name: "Aniup".into(),
                    mode: "RealtimeWebhook".into(),
                    duration_ms: 48,
                    strm_created: 3,
                    strm_deleted: 1,
                    ..Default::default()
                }),
                sync_events: vec![
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/葬送的芙莉莲 (2023)/Season 4/S04E05.strm".into(),
                        local_path: "/mnt/strm/Aniup/葬送的芙莉莲 (2023)/Season 4/S04E05.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/启示录酒店 (2025)/Season 1/S01E01.strm".into(),
                        local_path: "/mnt/strm/Aniup/启示录酒店 (2025)/Season 1/S01E01.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/启示录酒店 (2025)/Season 1/S01E02.strm".into(),
                        local_path: "/mnt/strm/Aniup/启示录酒店 (2025)/Season 1/S01E02.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "delete".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/启示录酒店 (2025)/Season 1/旧版样片.strm".into(),
                        local_path: "/mnt/strm/Aniup/启示录酒店 (2025)/Season 1/旧版样片.strm".into(),
                        file_size: 128,
                    },
                ],
                emby_card: None,
                generic_title: String::new(),
                generic_content: String::new(),
            },
        ],
        "sync_task" => vec![
            TelegramStudioSample {
                scenario: "multi",
                label: "多目录",
                sync_stats: Some(SyncExecutionStats {
                    task_name: "Aniup".into(),
                    mode: "FullTreeSync".into(),
                    duration_ms: 1840,
                    strm_created: 6,
                    strm_deleted: 2,
                    meta_downloaded: 4,
                    ..Default::default()
                }),
                sync_events: vec![
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/葬送的芙莉莲 (2023)/Season 4/S04E01.strm".into(),
                        local_path: "/mnt/strm/Aniup/葬送的芙莉莲 (2023)/Season 4/S04E01.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/葬送的芙莉莲 (2023)/Season 4/S04E02.strm".into(),
                        local_path: "/mnt/strm/Aniup/葬送的芙莉莲 (2023)/Season 4/S04E02.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/葬送的芙莉莲 (2023)/Season 4/S04E03.strm".into(),
                        local_path: "/mnt/strm/Aniup/葬送的芙莉莲 (2023)/Season 4/S04E03.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/启示录酒店 (2025)/Season 1/启示录酒店 S01E01.strm".into(),
                        local_path: "/mnt/strm/Aniup/启示录酒店 (2025)/Season 1/启示录酒店 S01E01.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/启示录酒店 (2025)/Season 1/启示录酒店 S01E02.strm".into(),
                        local_path: "/mnt/strm/Aniup/启示录酒店 (2025)/Season 1/启示录酒店 S01E02.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "delete".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/启示录酒店 (2025)/Season 1/旧版样片.strm".into(),
                        local_path: "/mnt/strm/Aniup/启示录酒店 (2025)/Season 1/旧版样片.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/FX战士久留美 (2026)/Season 1/S01E01.strm".into(),
                        local_path: "/mnt/strm/Aniup/FX战士久留美 (2026)/Season 1/S01E01.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "delete".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/FX战士久留美 (2026)/Season 1/S01E01.old.strm".into(),
                        local_path: "/mnt/strm/Aniup/FX战士久留美 (2026)/Season 1/S01E01.old.strm".into(),
                        file_size: 128,
                    },
                ],
                emby_card: None,
                generic_title: String::new(),
                generic_content: String::new(),
            },
            TelegramStudioSample {
                scenario: "single",
                label: "单目录",
                sync_stats: Some(SyncExecutionStats {
                    task_name: "Movies".into(),
                    mode: "Incremental".into(),
                    duration_ms: 420,
                    strm_created: 2,
                    strm_deleted: 1,
                    ..Default::default()
                }),
                sync_events: vec![
                    DownstreamChangeEvent {
                        action: "create".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/铃芽之旅 (2022)/铃芽之旅 (2022) 4K.strm".into(),
                        local_path: "/mnt/strm/Movies/铃芽之旅 (2022)/铃芽之旅 (2022) 4K.strm".into(),
                        file_size: 128,
                    },
                    DownstreamChangeEvent {
                        action: "delete".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: "/铃芽之旅 (2022)/铃芽之旅 (2022) 1080p.strm".into(),
                        local_path: "/mnt/strm/Movies/铃芽之旅 (2022)/铃芽之旅 (2022) 1080p.strm".into(),
                        file_size: 128,
                    },
                ],
                emby_card: None,
                generic_title: String::new(),
                generic_content: String::new(),
            },
        ],
        "emby_event" => vec![
            TelegramStudioSample {
                scenario: "episode",
                label: "剧集",
                sync_stats: None,
                sync_events: Vec::new(),
                emby_card: Some(EmbyMediaNotifyCard {
                    media_kind: "episode".into(),
                    title: "葬送的芙莉莲".into(),
                    episode_label: "S01 E09-E12".into(),
                    year: Some(2023),
                    rating: Some(8.9),
                    library_name: "动漫番剧".into(),
                    tmdb_id: "209867".into(),
                    imdb_id: "tt22248376".into(),
                    overview: "打倒魔王之后，寿命漫长的精灵魔法使芙莉莲踏上追寻人类情感与记忆的旅途。".into(),
                    item_path: "/media/Anime/葬送的芙莉莲 (2023)/Season 1/[NC-Raws] 葬送的芙莉莲 - 09 [Baha][WEB-DL][1080p][HEVC 10bit][AAC].strm".into(),
                    public_link: "https://emby.example.com".into(),
                    timestamp: now_str.clone(),
                    item_id: "102488".into(),
                    series_id: "102400".into(),
                    season_number: Some(1),
                    episode_numbers: vec![9, 10, 11, 12],
                    resolution: "1080p".into(),
                    media_source: "WEB-DL".into(),
                    video_codec: "HEVC".into(),
                    bit_depth: "10bit".into(),
                    audio_codec: "AAC".into(),
                    release_group: "NC-Raws".into(),
                    language: "简繁日内封".into(),
                    ..Default::default()
                }),
                generic_title: String::new(),
                generic_content: String::new(),
            },
            TelegramStudioSample {
                scenario: "movie",
                label: "电影",
                sync_stats: None,
                sync_events: Vec::new(),
                emby_card: Some(EmbyMediaNotifyCard {
                    media_kind: "movie".into(),
                    title: "铃芽之旅".into(),
                    episode_label: String::new(),
                    year: Some(2022),
                    rating: Some(8.1),
                    library_name: "4K 动画电影".into(),
                    tmdb_id: "916224".into(),
                    imdb_id: "tt16428256".into(),
                    overview: "住在九州静谧小镇的少女铃芽，与寻找神秘之门的青年草太相遇，踏上关闭灾厄之门的日本环岛之旅。".into(),
                    item_path: "/media/Movies/铃芽之旅 (2022)/Suzume.2022.2160p.UHD.BluRay.REMUX.HEVC.DoVi.TrueHD.Atmos-WiKi.strm".into(),
                    public_link: "https://emby.example.com".into(),
                    timestamp: now_str.clone(),
                    item_id: "204899".into(),
                    resolution: "2160p".into(),
                    media_source: "REMUX".into(),
                    video_codec: "HEVC".into(),
                    hdr_range: "DoVi".into(),
                    audio_codec: "TrueHD Atmos".into(),
                    release_group: "WiKi".into(),
                    ..Default::default()
                }),
                generic_title: String::new(),
                generic_content: String::new(),
            },
        ],
        _ => vec![
            TelegramStudioSample {
                scenario: "delete_guard",
                label: "删除熔断",
                sync_stats: None,
                sync_events: Vec::new(),
                emby_card: None,
                generic_title: "删除保护熔断已触发".into(),
                generic_content: "任务：完结动漫\n阈值：待删 312 / 上限 200\n状态：已暂停自动清理 · 待人工审批\n请前往 StrmFlow 控制台「安全审批」核对变更清单后决定放行或拦截。".into(),
            },
            TelegramStudioSample {
                scenario: "runtime_error",
                label: "同步异常",
                sync_stats: None,
                sync_events: Vec::new(),
                emby_card: None,
                generic_title: "网盘同步异常告警".into(),
                generic_content: "任务：Aniup\n状态：上游接口返回 429 限流，已自动退避重试\n原因：Google Drive API 配额短暂超限（已挂起本次增量任务）\n系统将在 5 分钟后自动重试，若持续失败请检查 OAuth 凭据与代理连通性。".into(),
            },
        ],
    }
}

pub fn validate_telegram_template_draft(
    event: &str,
    preset: &str,
    standard_template: &str,
    rich_html: &str,
) -> TelegramTemplateValidationResult {
    let eff_event = match event.trim() {
        "realtime_strm" | "sync_task" | "emby_event" | "circuit_breaker" => event.trim(),
        _ => "realtime_strm",
    };
    let eff_preset = if preset.trim().is_empty() {
        "compact"
    } else {
        preset.trim()
    };
    let effective_std = if standard_template.trim().is_empty() {
        preset_template_for(eff_preset, eff_event)
    } else {
        standard_template
    };
    let effective_rich = if rich_html.trim().is_empty() {
        rich_html_preset_template_for(eff_preset, eff_event)
    } else {
        rich_html
    };

    let mut standard_errors = validate_template_syntax(effective_std, "standard");
    let std_max = if eff_event == "emby_event" {
        TELEGRAM_EMBY_CAPTION_MAX_CHARS
    } else {
        TELEGRAM_STANDARD_HTML_MAX_CHARS
    };
    let (std_html_errs, mut warnings) =
        validate_telegram_standard_html(effective_std, true, false, std_max);
    standard_errors.extend(std_html_errs);

    let mut rich_errors = validate_template_syntax(effective_rich, "rich");
    let (rich_html_errs, rich_warns) = validate_telegram_rich_html(effective_rich, true, false);
    rich_errors.extend(rich_html_errs);
    warnings.extend(rich_warns);

    let samples = build_telegram_studio_samples(eff_event);
    let mut tg_draft = TelegramChannelConfig {
        template_preset: eff_preset.to_string(),
        ..Default::default()
    };
    if !standard_template.trim().is_empty() {
        tg_draft
            .custom_templates
            .insert(eff_event.to_string(), standard_template.to_string());
    }
    if !rich_html.trim().is_empty() {
        tg_draft
            .custom_rich_templates
            .insert(eff_event.to_string(), rich_html.to_string());
    }

    let mut previews: Vec<TelegramStudioScenarioPreview> = Vec::with_capacity(samples.len());
    let mut seen_msgs: HashSet<String> = standard_errors
        .iter()
        .chain(rich_errors.iter())
        .map(|d| format!("{}|{}", d.target, d.message))
        .collect();

    for sample in &samples {
        let (std_out, rich_out, has_poster, has_buttons) = match eff_event {
            "realtime_strm" | "sync_task" => {
                let stats = sample.sync_stats.as_ref().expect("sync sample stats");
                (
                    render_sync_telegram_html(&tg_draft, eff_event, stats, &sample.sync_events),
                    render_sync_telegram_rich_html(
                        &tg_draft,
                        eff_event,
                        stats,
                        &sample.sync_events,
                    ),
                    false,
                    false,
                )
            }
            "emby_event" => {
                let card = sample.emby_card.as_ref().expect("emby sample card");
                (
                    render_emby_telegram_html(&tg_draft, card),
                    render_emby_telegram_rich_html(&tg_draft, card, false),
                    true,
                    true,
                )
            }
            _ => (
                render_generic_telegram_html(
                    &tg_draft,
                    eff_event,
                    &sample.generic_title,
                    &sample.generic_content,
                ),
                render_generic_telegram_rich_html(
                    &tg_draft,
                    eff_event,
                    &sample.generic_title,
                    &sample.generic_content,
                ),
                false,
                false,
            ),
        };

        if standard_errors.is_empty() {
            let (r_errs, r_warns) = validate_telegram_standard_html(&std_out, false, true, std_max);
            for mut d in r_errs {
                let key = format!("standard|{}", d.message);
                if seen_msgs.insert(key) {
                    d.message = format!("（{} 渲染结果）{}", sample.label, d.message);
                    standard_errors.push(d);
                }
            }
            for w in r_warns {
                if seen_msgs.insert(format!("warn|standard|{}", w.message)) {
                    warnings.push(w);
                }
            }
        }
        if rich_errors.is_empty() {
            let (r_errs, r_warns) = validate_telegram_rich_html(&rich_out, false, true);
            for mut d in r_errs {
                let key = format!("rich|{}", d.message);
                if seen_msgs.insert(key) {
                    d.message = format!("（{} 渲染结果）{}", sample.label, d.message);
                    rich_errors.push(d);
                }
            }
            for w in r_warns {
                if seen_msgs.insert(format!("warn|rich|{}", w.message)) {
                    warnings.push(w);
                }
            }
        }

        previews.push(TelegramStudioScenarioPreview {
            scenario: sample.scenario.to_string(),
            label: sample.label.to_string(),
            standard_html: std_out,
            rich_html: rich_out,
            has_poster,
            has_buttons,
        });
    }

    TelegramTemplateValidationResult {
        valid: standard_errors.is_empty() && rich_errors.is_empty(),
        standard_errors,
        rich_errors,
        warnings,
        previews,
    }
}

#[derive(Debug, Clone)]
struct OpenHtmlTag {
    name: String,
    open_raw: String,
}

fn parse_html_tag_name(raw_tag: &str) -> Option<(bool, String)> {
    let inner = raw_tag.strip_prefix('<')?.strip_suffix('>')?.trim();
    if inner.is_empty() || inner.ends_with('/') {
        return None;
    }
    let (is_close, rest) = if let Some(r) = inner.strip_prefix('/') {
        (true, r.trim())
    } else {
        (false, inner)
    };
    let name: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect::<String>()
        .to_ascii_lowercase();
    if name.is_empty() || matches!(name.as_str(), "hr" | "br" | "img" | "input") {
        None
    } else {
        Some((is_close, name))
    }
}

fn update_tag_stack_for_segment(segment: &str, stack: &mut Vec<OpenHtmlTag>) {
    let bytes = segment.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' && is_html_tag_start(&segment[i..]) {
            if let Some(rel_end) = segment[i..].find('>') {
                let raw_tag = &segment[i..=i + rel_end];
                if let Some((is_close, name)) = parse_html_tag_name(raw_tag) {
                    if is_close {
                        if let Some(pos) = stack.iter().rposition(|t| t.name == name) {
                            stack.truncate(pos);
                        }
                    } else {
                        stack.push(OpenHtmlTag {
                            name,
                            open_raw: raw_tag.to_string(),
                        });
                    }
                }
                i += rel_end + 1;
                continue;
            }
        }
        i += 1;
    }
}

fn close_tags_suffix(stack: &[OpenHtmlTag]) -> String {
    stack
        .iter()
        .rev()
        .map(|t| format!("</{}>", t.name))
        .collect()
}

fn reopen_tags_prefix(stack: &[OpenHtmlTag]) -> String {
    let has_summary = stack.iter().any(|t| t.name == "summary");
    let mut out = String::new();
    for t in stack {
        out.push_str(&t.open_raw);
        if t.name == "details" && !has_summary {
            out.push_str("<summary>续</summary>");
        }
    }
    out
}

fn is_html_tag_start(s: &str) -> bool {
    let Some(after_lt) = s.strip_prefix('<') else {
        return false;
    };
    let Some(gt_rel) = after_lt.find('>') else {
        return false;
    };
    !after_lt[..gt_rel].contains('<')
}

fn is_html_entity_start(s: &str) -> bool {
    let Some(after_amp) = s.strip_prefix('&') else {
        return false;
    };
    let bytes = after_amp.as_bytes();
    let max_scan = bytes.len().min(12);
    for (offset, &b) in bytes[..max_scan].iter().enumerate() {
        if b == b';' {
            return offset > 0;
        }
        if !(b.is_ascii_alphanumeric() || b == b'#') {
            return false;
        }
    }
    false
}

/// Splits a Telegram HTML string into balanced chunks without breaking tags or entities.
pub(crate) fn split_telegram_html_chunks(
    html: &str,
    first_limit: usize,
    next_limit: usize,
) -> Vec<String> {
    let trimmed = html.trim();
    if trimmed.is_empty() {
        return vec![String::new()];
    }
    if trimmed.chars().count() <= first_limit {
        return vec![trimmed.to_string()];
    }

    let mut chunks: Vec<String> = Vec::new();
    let mut remaining = trimmed;
    let mut active_stack: Vec<OpenHtmlTag> = Vec::new();

    while !remaining.is_empty() {
        let limit = if chunks.is_empty() {
            first_limit
        } else {
            next_limit
        };
        let prefix = reopen_tags_prefix(&active_stack);
        let reserve_close = active_stack.iter().map(|t| t.name.len() + 3).sum::<usize>() + 32;
        let budget = limit
            .saturating_sub(prefix.chars().count() + reserve_close)
            .max(40);

        if remaining.chars().count() <= budget {
            let mut seg_stack = active_stack.clone();
            update_tag_stack_for_segment(remaining, &mut seg_stack);
            let chunk = format!("{}{}{}", prefix, remaining, close_tags_suffix(&seg_stack));
            chunks.push(chunk);
            break;
        }

        let mut in_tag = false;
        let mut in_entity = false;
        let mut last_newline_byte: Option<usize> = None;
        let mut last_safe_byte = 0usize;

        for (byte_idx, ch) in remaining.char_indices().take(budget) {
            if ch == '<' && !in_tag && is_html_tag_start(&remaining[byte_idx..]) {
                in_tag = true;
                in_entity = false;
            } else if ch == '>' && in_tag {
                in_tag = false;
            } else if ch == '&'
                && !in_tag
                && !in_entity
                && is_html_entity_start(&remaining[byte_idx..])
            {
                in_entity = true;
            } else if ch == ';' && in_entity {
                in_entity = false;
            }
            let next_byte = byte_idx + ch.len_utf8();
            if !in_tag && !in_entity {
                last_safe_byte = next_byte;
                if ch == '\n' {
                    last_newline_byte = Some(next_byte);
                }
            }
        }

        let mut split_at = match last_newline_byte {
            Some(nl) if nl >= last_safe_byte / 2 => nl,
            _ if last_safe_byte > 0 => last_safe_byte,
            _ => remaining
                .char_indices()
                .nth(budget.min(remaining.chars().count()))
                .map(|(idx, _)| idx)
                .unwrap_or(remaining.len()),
        };

        let mut next_stack = active_stack.clone();
        update_tag_stack_for_segment(remaining[..split_at].trim_end(), &mut next_stack);
        let mut suffix = close_tags_suffix(&next_stack);
        let prefix_chars = prefix.chars().count();
        while prefix_chars
            + remaining[..split_at].trim_end().chars().count()
            + suffix.chars().count()
            > limit
            && split_at > 1
        {
            let prev_char_start = remaining[..split_at]
                .char_indices()
                .rev()
                .find(|&(idx, _)| {
                    let sub = &remaining[..idx];
                    let last_lt = sub.rfind('<');
                    let last_gt = sub.rfind('>');
                    let inside_tag = match (last_lt, last_gt) {
                        (Some(lt), Some(gt)) => lt > gt && is_html_tag_start(&remaining[lt..]),
                        (Some(lt), None) => is_html_tag_start(&remaining[lt..]),
                        _ => false,
                    };
                    if inside_tag {
                        return false;
                    }
                    let last_amp = sub.rfind('&');
                    let last_semi = sub.rfind(';');
                    let inside_entity = match (last_amp, last_semi) {
                        (Some(amp), Some(semi)) => {
                            amp > semi
                                && idx.saturating_sub(amp) <= 12
                                && is_html_entity_start(&remaining[amp..])
                        }
                        (Some(amp), None) => {
                            idx.saturating_sub(amp) <= 12 && is_html_entity_start(&remaining[amp..])
                        }
                        _ => false,
                    };
                    !inside_entity
                })
                .map(|(idx, _)| idx)
                .unwrap_or(0);
            if prev_char_start == 0 || prev_char_start >= split_at {
                break;
            }
            split_at = prev_char_start;
            next_stack = active_stack.clone();
            update_tag_stack_for_segment(remaining[..split_at].trim_end(), &mut next_stack);
            suffix = close_tags_suffix(&next_stack);
        }

        let piece = remaining[..split_at].trim_end();
        let chunk = format!("{}{}{}", prefix, piece, suffix);
        chunks.push(chunk);
        active_stack = next_stack;
        remaining = remaining[split_at..].trim_start_matches('\n');
    }

    chunks
}

/// Splits MarkdownV2 text safely along line boundaries without severing escape pairs.
pub(crate) fn split_telegram_markdown_v2_chunks(
    md: &str,
    first_limit: usize,
    next_limit: usize,
) -> Vec<String> {
    let trimmed = md.trim();
    if trimmed.is_empty() {
        return vec![String::new()];
    }
    if trimmed.chars().count() <= first_limit {
        return vec![trimmed.to_string()];
    }
    let mut chunks: Vec<String> = Vec::new();
    let mut current = String::new();
    for line in trimmed.lines() {
        let limit = if chunks.is_empty() {
            first_limit
        } else {
            next_limit
        };
        let line_chars = line.chars().count();
        let cur_chars = current.chars().count();
        if !current.is_empty() && cur_chars + 1 + line_chars > limit {
            chunks.push(current);
            current = line.to_string();
        } else {
            if !current.is_empty() {
                current.push('\n');
            }
            current.push_str(line);
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sync_folder_label_keeps_show_parent_for_season_dirs() {
        assert_eq!(
            format_sync_folder_label("/mnt/strm/Aniup/某番剧 (2024)/Season 4/ep01.strm"),
            "某番剧 (2024) / Season 4"
        );
        assert_eq!(
            format_sync_folder_label("/mnt/strm/Movies/千与千寻 (2001)/千与千寻.strm"),
            "千与千寻 (2001)"
        );
    }

    #[test]
    fn test_compact_stats_omits_zero_counts_and_translates_modes() {
        let stats = SyncExecutionStats {
            task_name: "Aniup".into(),
            mode: "RealtimeWebhook".into(),
            duration_ms: 4,
            strm_deleted: 1,
            ..Default::default()
        };
        assert_eq!(friendly_sync_mode_label(&stats.mode), "实时监听");
        assert_eq!(format_compact_stats(&stats), "-1 STRM");
    }

    #[test]
    fn test_render_template_nested_if_else_and_html_escaping() {
        let vars = HashMap::from([
            ("title", "A <B> & \"C\"".to_string()),
            ("rating", String::new()),
            ("library", "动漫".to_string()),
        ]);
        let rendered = render_template_str(
            "<b>{{title}}</b> · {{#if rating}}{{rating}}{{else}}-{{/if}}\n{{#if library}}📂 {{library}}{{/if}}",
            &vars,
            &HashSet::new(),
        );
        assert_eq!(
            rendered,
            "<b>A &lt;B&gt; &amp; &quot;C&quot;</b> · -\n📂 动漫"
        );
    }

    #[test]
    fn test_sync_html_uses_nbsp_badges_and_tg_time() {
        let tg = TelegramChannelConfig::default();
        let stats = SyncExecutionStats {
            task_name: "Aniup".into(),
            mode: "RealtimeWebhook".into(),
            duration_ms: 2,
            strm_created: 1,
            ..Default::default()
        };
        let events = vec![DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path: "/FX战士久留美 (2026)/Season 1/VID_20261115_230152_784.strm".into(),
            local_path: "/mnt/strm/FX战士久留美 (2026)/Season 1/VID_20261115_230152_784.strm"
                .into(),
            file_size: 100,
        }];
        let html = render_sync_telegram_html(&tg, "realtime_strm", &stats, &events);
        assert!(html.contains("<b>⚡ 实时同步 · Aniup</b>"));
        assert!(html.contains("+\u{00A0}<code>VID_20261115_230152_784.strm</code>"));
        assert!(html.contains("<tg-time unix="));
    }

    #[test]
    fn test_rich_html_sync_uses_compact_table_and_unified_diff() {
        let tg = TelegramChannelConfig {
            parse_mode: "rich".into(),
            template_preset: "compact".into(),
            ..Default::default()
        };
        let stats = SyncExecutionStats {
            task_name: "Aniup".into(),
            mode: "FullTreeSync".into(),
            duration_ms: 1800,
            strm_created: 2,
            strm_deleted: 1,
            ..Default::default()
        };
        let events = vec![
            DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: "/ShowA/Season 1/ep01.strm".into(),
                local_path: "/mnt/strm/ShowA/Season 1/ep01.strm".into(),
                file_size: 100,
            },
            DownstreamChangeEvent {
                action: "delete".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: "/ShowB/Season 1/old.strm".into(),
                local_path: "/mnt/strm/ShowB/Season 1/old.strm".into(),
                file_size: 100,
            },
        ];
        let rich_html = render_sync_telegram_rich_html(&tg, "sync_task", &stats, &events);
        assert!(rich_html.contains("<p><b>📦 同步完成 · Aniup</b></p>"));
        assert!(!rich_html.contains("<h3>"));
        assert!(rich_html.contains("<table bordered striped compact>"));
        assert!(!rich_html.contains("colspan=\"3\""));
        assert!(rich_html.contains(
            "<tr><td>⚙️\u{00A0}模式</td><td><b>目录树全量</b> · ⏱️ <b>1.8s</b></td></tr>"
        ));
        assert!(rich_html.contains("<details><summary>📁 变更明细（2 目录 · 2 项）</summary>"));
        assert!(rich_html.contains("class=\"language-diff\""));
        assert!(rich_html.contains("📁 ShowA / Season 1"));
        assert!(!rich_html.contains("@@"));
        assert!(rich_html.contains("<footer>"));
    }

    #[test]
    fn test_emby_rich_html_shows_library_and_parsed_media_specs_in_two_column_table() {
        let tg = TelegramChannelConfig {
            parse_mode: "rich".into(),
            template_preset: "compact".into(),
            ..Default::default()
        };
        let card = EmbyMediaNotifyCard {
            media_kind: "episode".into(),
            title: "葬送的芙莉莲".into(),
            episode_label: "S01 E09-E12".into(),
            rating: Some(8.9),
            library_name: "动漫番剧".into(),
            tmdb_id: "209867".into(),
            imdb_id: "tt22248376".into(),
            item_path: "/media/Anime/葬送的芙莉莲 (2023)/Season 1/[NC-Raws] 葬送的芙莉莲 - 09 [Baha][WEB-DL][1080p][HEVC 10bit][AAC].mkv".into(),
            public_link: "https://emby.example.com".into(),
            item_id: "102488".into(),
            ..Default::default()
        };
        let html = render_emby_telegram_rich_html(&tg, &card, true);
        assert!(html.contains("<img src=\"tg://photo?id=poster\""));
        assert!(html.contains("<tr><td>📂\u{00A0}媒体库</td><td><b>动漫番剧</b> · 剧集</td></tr>"));
        assert!(html.contains(
            "<tr><td>💎\u{00A0}质量</td><td><code>WEB-DL 1080p</code> <code>HEVC</code> <code>10bit</code> <code>AAC</code></td></tr>"
        ));
        assert!(html.contains("<tr><td>🏷️\u{00A0}制作组</td><td><b>NC-Raws</b></td></tr>"));
        assert!(html.contains("<tr><td>🔗\u{00A0}TMDB</td><td><code>209867</code></td></tr>"));
        assert!(!html.contains("tt22248376"));
        assert!(!html.contains("colspan=\"3\""));
    }

    #[test]
    fn test_emby_inline_keyboard_uses_two_row_pyramid() {
        let card = EmbyMediaNotifyCard {
            media_kind: "episode".into(),
            title: "葬送的芙莉莲".into(),
            public_link: "https://emby.example.com".into(),
            item_id: "100".into(),
            tmdb_id: "209867".into(),
            imdb_id: "tt22248376".into(),
            ..Default::default()
        };
        let kb = build_emby_inline_keyboard(&card).expect("keyboard");
        let rows = kb["inline_keyboard"].as_array().expect("rows");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].as_array().unwrap().len(), 1);
        assert_eq!(rows[0][0]["style"], "primary");
        assert_eq!(rows[1].as_array().unwrap().len(), 2);
    }

    #[test]
    fn test_custom_rich_template_preserves_all_user_elements() {
        let mut tg = TelegramChannelConfig {
            parse_mode: "rich".into(),
            ..Default::default()
        };
        tg.custom_rich_templates.insert(
            "circuit_breaker".into(),
            "<h2>{{title}}</h2><blockquote>{{content}}</blockquote><tg-spoiler>secret</tg-spoiler>"
                .into(),
        );
        let out = render_generic_telegram_rich_html(&tg, "circuit_breaker", "告警", "详情");
        assert!(out.contains("<h2>告警</h2>"));
        assert!(out.contains("<blockquote>详情</blockquote>"));
        assert!(out.contains("<tg-spoiler>secret</tg-spoiler>"));
    }

    #[test]
    fn test_downgrade_rich_html_to_legacy_html_preserves_content() {
        let rich = "<p><b>📦 同步完成 · Aniup</b></p>\n<table bordered striped compact><tr><td>⚙️ 模式</td><td><b>全量同步</b></td><td>⏱️ 耗时</td><td><b>1.8s</b></td></tr></table>\n<details><summary>📁 明细</summary><pre><code class=\"language-diff\">+ S01E01.strm</code></pre></details>\n<footer>🕒 2026-12-15</footer>";
        let legacy = downgrade_rich_html_to_legacy_html(rich);
        assert!(legacy.contains("<b>📦 同步完成 · Aniup</b>"));
        assert!(legacy.contains("⚙️ 模式：<b>全量同步</b> · ⏱️ 耗时：<b>1.8s</b>"));
        assert!(legacy.contains("<b>📁 明细</b>"));
        assert!(legacy.contains("<pre><code class=\"language-diff\">+ S01E01.strm</code></pre>"));
        assert!(!legacy.contains("<table"));
        assert!(!legacy.contains("<details"));
    }

    #[test]
    fn test_transpile_standard_to_rich_html_generates_valid_rich() {
        let std_tpl = preset_template_for("compact", "sync_task");
        let rich = transpile_standard_to_rich_html("sync_task", std_tpl);
        assert!(rich.contains("<table bordered striped compact>"));
        assert!(rich.contains("{{changes_diff_html}}"));
        assert!(rich.contains("<footer>"));
        let res = validate_telegram_template_draft("sync_task", "compact", std_tpl, &rich);
        assert!(
            res.valid,
            "transpiled rich must be valid: {:?}",
            res.rich_errors
        );
    }

    #[test]
    fn test_split_telegram_html_chunks_balances_open_tags_and_details() {
        let body = format!(
            "<details><summary>明细</summary><p>{}</p></details>",
            "第一行内容测试\n".repeat(40)
        );
        let chunks = split_telegram_html_chunks(&body, 160, 200);
        assert!(chunks.len() >= 2);
        assert!(chunks[0].ends_with("</p></details>"));
        assert!(chunks[1].starts_with("<details><summary>续</summary><p>"));
        for chunk in &chunks {
            assert!(chunk.chars().count() <= 200);
        }
    }

    #[test]
    fn test_custom_inline_buttons_interpolation_pruning_and_styles() {
        let card = EmbyMediaNotifyCard {
            title: "葬送的芙莉莲".into(),
            media_kind: "episode".into(),
            tmdb_id: "209867".into(),
            public_link: "https://emby.example.com".into(),
            item_id: "100".into(),
            ..Default::default()
        };

        let mut tg = TelegramChannelConfig::default();
        tg.custom_inline_buttons.insert(
            "emby_event".into(),
            vec![
                vec![TelegramInlineButtonTemplate {
                    text: "▶️ 立即看 {{title}}".into(),
                    url: "{{emby_url}}".into(),
                    style: "success".into(),
                }],
                vec![
                    TelegramInlineButtonTemplate {
                        text: "🎬 TMDB".into(),
                        url: "{{tmdb_url}}".into(),
                        style: "".into(),
                    },
                    TelegramInlineButtonTemplate {
                        text: "🎞️ IMDb".into(),
                        url: "{{imdb_url}}".into(),
                        style: "danger".into(),
                    },
                ],
            ],
        );
        let kb = build_emby_event_inline_keyboard(&tg, &card).expect("custom keyboard");
        let rows = kb["inline_keyboard"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][0]["text"], "▶️ 立即看 葬送的芙莉莲");
        assert_eq!(rows[0][0]["style"], "success");
        assert_eq!(rows[1].as_array().unwrap().len(), 1);
        assert_eq!(rows[1][0]["text"], "🎬 TMDB");
        assert!(rows[1][0].get("style").is_none());

        tg.custom_inline_buttons.insert("emby_event".into(), vec![]);
        assert!(build_emby_event_inline_keyboard(&tg, &card).is_none());
    }

    #[test]
    fn test_downgrade_rich_html_strips_non_spoiler_span_pairs_cleanly() {
        let html = r#"<p><span class="badge">4K</span> <span class="tg-spoiler">剧透</span></p>"#;
        let legacy = downgrade_rich_html_to_legacy_html(html);
        assert!(legacy.contains("4K"));
        assert!(legacy.contains(r#"<span class="tg-spoiler">剧透</span>"#));
        assert_eq!(legacy.matches("</span>").count(), 1);
    }

    #[test]
    fn test_generic_renderers_guard_structured_categories_and_preserve_circuit_breaker() {
        let mut tg = TelegramChannelConfig {
            parse_mode: "rich".into(),
            template_preset: "detailed".into(),
            enable_inline_buttons: true,
            ..Default::default()
        };
        for structured in ["sync_task", "realtime_strm", "emby_event"] {
            tg.custom_templates
                .insert(structured.into(), "<b>STRUCTURED {{task_name}}</b>".into());
            tg.custom_rich_templates.insert(
                structured.into(),
                "<p><b>RICH STRUCTURED {{task_name}}</b></p>".into(),
            );
            tg.custom_inline_buttons.insert(
                structured.into(),
                vec![vec![TelegramInlineButtonTemplate {
                    text: "Open".into(),
                    url: "https://example.com".into(),
                    style: "primary".into(),
                }]],
            );

            let html = render_generic_telegram_html(&tg, structured, "Workflow Title", "Body text");
            assert!(html.contains("<b>🔔 Workflow Title</b>"));
            assert!(html.contains("Body text"));
            assert!(!html.contains("STRUCTURED"));

            let rich =
                render_generic_telegram_rich_html(&tg, structured, "Workflow Title", "Body text");
            assert!(rich.contains("<p><b>🔔 Workflow Title</b></p>"));
            assert!(rich.contains("Body text"));
            assert!(!rich.contains("RICH STRUCTURED"));

            let md =
                render_generic_telegram_markdown_v2(&tg, structured, "Workflow Title", "Body text");
            assert!(md.contains("Workflow Title"));
            assert!(md.contains("Body text"));
            assert!(!md.contains("STRUCTURED"));

            assert!(build_generic_event_inline_keyboard(
                &tg,
                structured,
                "Workflow Title",
                "Body text"
            )
            .is_none());
        }

        // Circuit breaker keeps alert preset and custom template/button support.
        let cb_default =
            render_generic_telegram_html(&tg, "circuit_breaker", "熔断告警", "待删超限");
        assert!(cb_default.contains("<b>🚨 熔断告警</b>"));
        assert!(cb_default.contains("待删超限"));

        tg.custom_templates.insert(
            "circuit_breaker".into(),
            "<b>CB {{title}}</b>: {{content}}".into(),
        );
        tg.custom_inline_buttons.insert(
            "circuit_breaker".into(),
            vec![vec![TelegramInlineButtonTemplate {
                text: "Check {{title}}".into(),
                url: "https://example.com/alerts".into(),
                style: "danger".into(),
            }]],
        );
        let cb_custom =
            render_generic_telegram_html(&tg, "circuit_breaker", "熔断告警", "待删超限");
        assert_eq!(cb_custom, "<b>CB 熔断告警</b>: 待删超限");
        let cb_kb =
            build_generic_event_inline_keyboard(&tg, "circuit_breaker", "熔断告警", "待删超限")
                .expect("circuit_breaker custom keyboard");
        assert_eq!(cb_kb["inline_keyboard"][0][0]["text"], "Check 熔断告警");
    }

    #[test]
    fn test_strip_telegram_html_preserves_unclosed_lt_and_single_pass_entities() {
        assert_eq!(
            strip_telegram_html("<b>Title</b> a < b &amp; c"),
            "Title a < b & c"
        );
        assert_eq!(strip_telegram_html("a < b <b>bold</b>"), "a < b bold");
        assert_eq!(strip_telegram_html("&amp;lt;b&amp;gt;"), "&lt;b&gt;");
        assert_eq!(
            strip_telegram_html("&lt;b&gt;literal&lt;/b&gt; &quot;ok&quot;"),
            "<b>literal</b> \"ok\""
        );
    }

    #[test]
    fn test_split_telegram_html_chunks_handles_bare_amp_and_unclosed_lt() {
        let body = format!(
            "<b>A & B</b>\n{}<b>tail</b>",
            "line a < b & c <code>item</code>\n".repeat(10)
        );
        let chunks = split_telegram_html_chunks(&body, 120, 120);
        assert!(chunks.len() >= 2);
        for chunk in &chunks {
            assert!(chunk.chars().count() <= 120);
            let mut stack = Vec::new();
            update_tag_stack_for_segment(chunk, &mut stack);
            assert!(
                stack.is_empty(),
                "unbalanced open tags in chunk: {:?} ({})",
                stack.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
                chunk
            );
            assert!(
                !chunk.ends_with("<code") && !chunk.ends_with("</code"),
                "severed HTML tag in chunk: {}",
                chunk
            );
        }
        let joined = chunks.join("");
        assert!(joined.contains("A & B"));
        assert!(joined.contains("a < b & c"));
        assert!(joined.contains("tail"));
    }

    #[test]
    fn test_sync_and_emby_telegram_renderers_use_moviepilot_templates() {
        let mut tg = TelegramChannelConfig::default();
        tg.custom_templates.insert(
            "realtime_strm".into(),
            "Q={{quality}}|G={{release_group}}|S={{media_specs}}".into(),
        );
        tg.custom_templates.insert(
            "emby_event".into(),
            "Q={{quality}}|G={{release_group}}".into(),
        );
        let mp = MpNamingTemplates {
            movie: "{{title}} ({{year}})/{{title}} ({{year}}){% if videoFormat %} - {{videoFormat}}{% endif %}{% if resourceTeam %} [{{resourceTeam}}]{% endif %}{{fileExt}}",
            tv: "{{title}} ({{year}})/Season {{season}}/{{title}} - {{season_episode}}{% if videoFormat %} - {{videoFormat}}{% endif %}{% if resourceTeam %} [{{resourceTeam}}]{% endif %}{{fileExt}}",
        };
        let stats = SyncExecutionStats {
            task_name: "新番连载".into(),
            mode: "RealtimeWebhook".into(),
            strm_created: 1,
            ..Default::default()
        };
        let events = vec![DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "strm".into(),
            is_dir: false,
            cloud_rel_path:
                "/Anime/测试番 (2026)/Season 1/测试番 - S01E01 - 1080p [CustomSubTeam].mkv".into(),
            local_path: "/strm/测试番 (2026)/Season 1/测试番 - S01E01 - 1080p [CustomSubTeam].strm"
                .into(),
            file_size: 1024,
        }];
        let sync_html =
            render_sync_telegram_html_with_mp(&tg, "realtime_strm", &stats, &events, mp);
        assert!(sync_html.contains("Q=1080p"));
        assert!(sync_html.contains("G=CustomSubTeam"));

        let card = EmbyMediaNotifyCard {
            media_kind: "episode".into(),
            title: "测试番".into(),
            item_path: "/strm/测试番 (2026)/Season 1/测试番 - S01E01 - 2160p [MyFansub].strm"
                .into(),
            ..Default::default()
        };
        let emby_html = render_emby_telegram_html_with_mp(&tg, &card, mp);
        assert!(emby_html.contains("Q=2160p"));
        assert!(emby_html.contains("G=MyFansub"));

        let suppressed_card = EmbyMediaNotifyCard {
            media_kind: "episode".into(),
            title: "测试番".into(),
            item_path: "/strm/测试番 (2026)/Season 1/测试番 - S01E01 - 2160p [MyFansub].strm"
                .into(),
            resolution: "1080p".into(),
            release_group: String::new(),
            suppress_path_spec_fallback: true,
            ..Default::default()
        };
        let suppressed_html = render_emby_telegram_html_with_mp(&tg, &suppressed_card, mp);
        assert!(suppressed_html.contains("Q=1080p"));
        assert!(!suppressed_html.contains("MyFansub"));
    }
}
