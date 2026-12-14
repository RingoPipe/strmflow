use super::notifications::{
    build_emby_header_parts, format_emby_rating, truncate_chars_with_ellipsis, EmbyMediaNotifyCard,
};
use crate::models::{DownstreamChangeEvent, SyncExecutionStats, TelegramChannelConfig};
use chrono::Local;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;

pub(crate) const TELEGRAM_CAPTION_SAFE_CHARS: usize = 1000;
pub(crate) const TELEGRAM_MESSAGE_SAFE_CHARS: usize = 3900;
const TELEGRAM_OVERVIEW_MAX_CHARS: usize = 260;

fn season_dir_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(?:season\s*\d+|s\d{1,2}|specials|sp|ova|oad|第\s*\d+\s*季|特别篇)$")
            .expect("valid static season dir regex")
    })
}

fn if_block_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?s)\{\{#if\s+([a-zA-Z0-9_]+)\}\}(.*?)\{\{/if\}\}")
            .expect("valid static template if regex")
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

pub(crate) fn strip_telegram_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        if ch == '<' {
            in_tag = true;
            continue;
        }
        if ch == '>' && in_tag {
            in_tag = false;
            continue;
        }
        if !in_tag {
            out.push(ch);
        }
    }
    out.replace("&quot;", "\"")
        .replace("&gt;", ">")
        .replace("&lt;", "<")
        .replace("&amp;", "&")
}

pub(crate) fn friendly_sync_mode_label(mode: &str) -> &'static str {
    match mode.trim() {
        "RealtimeWebhook" | "realtime_webhook" => "实时监听",
        "Incremental" | "ScheduledIncremental" | "ManualIncremental" | "QuickActionSyncAll" => {
            "增量同步"
        }
        "FullTreeSync" | "FullSync" | "TreeSync" | "ManualFull" | "ScheduledFull" => "全量同步",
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
        parts.join(" · ")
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
        let (plain_tag, html_tag) = match ev.action.as_str() {
            "create" => ("[新增]", "+"),
            "delete" => ("[删除]", "-"),
            "wash_upgrade" => ("[洗版]", "↻"),
            _ => ("[变更]", "~"),
        };
        grouped
            .entry(dir_label)
            .or_default()
            .push((plain_tag, html_tag, item_name));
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
            lines.push(format!("📂 {}", folder));
            for (tag, _, name) in items.into_iter().take(6) {
                lines.push(format!("  {} {}", tag, name));
            }
        }
    }
    lines.join("\n")
}

fn format_sync_details_html(events: &[DownstreamChangeEvent], max_folders: usize) -> String {
    let grouped = group_sync_events(events, 40);
    if grouped.is_empty() {
        return String::new();
    }
    let mut lines: Vec<String> = Vec::new();
    let total_folders = grouped.len();
    for (folder, items) in grouped.into_iter().take(max_folders) {
        lines.push(format!("<b>📂 {}</b>", escape_telegram_html(&folder)));
        let total_items = items.len();
        for (_, sym, name) in items.into_iter().take(8) {
            lines.push(format!(
                "<code>{}</code> {}",
                sym,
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
    if lines.len() > 6 {
        format!("<blockquote expandable>{}</blockquote>", joined)
    } else {
        joined
    }
}

pub(crate) fn render_template_str(
    template: &str,
    vars: &HashMap<&str, String>,
    raw_html_vars: &HashSet<&str>,
) -> String {
    let resolved_ifs = if_block_regex().replace_all(template, |caps: &regex::Captures| {
        let key = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let body = caps.get(2).map(|m| m.as_str()).unwrap_or("");
        let non_empty = vars.get(key).map(|v| !v.trim().is_empty()).unwrap_or(false);
        if non_empty {
            body.to_string()
        } else {
            String::new()
        }
    });

    let rendered = var_token_regex().replace_all(&resolved_ifs, |caps: &regex::Captures| {
        let key = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let Some(val) = vars.get(key) else {
            return String::new();
        };
        if raw_html_vars.contains(key) {
            val.clone()
        } else {
            escape_telegram_html(val)
        }
    });

    collapse_excess_blank_lines(&rendered)
}

fn collapse_excess_blank_lines(input: &str) -> String {
    let mut out_lines: Vec<&str> = Vec::new();
    let mut blank_run = 0usize;
    for line in input.lines() {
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

pub(crate) fn preset_template_for(preset: &str, category: &str) -> &'static str {
    match (preset.trim(), category) {
        ("minimal", "realtime_strm" | "sync_task") => {
            "<b>⚡ {{task_name}}</b> · <code>{{stats_compact}}</code>{{#if first_item}} · {{first_item}}{{/if}}"
        }
        ("detailed", "realtime_strm" | "sync_task") => {
            "<b>{{icon}} {{event_label}} · {{task_name}}</b>\n模式：<code>{{mode_cn}}</code> · 耗时：<code>{{duration}}</code>\n统计：<code>{{stats_compact}}</code>\n{{#if details_html}}\n{{details_html}}\n{{/if}}\n<i>🕒 {{timestamp}}</i>"
        }
        (_, "realtime_strm" | "sync_task") => {
            "<b>{{icon}} {{event_label}} · {{task_name}}</b>\n<code>{{stats_compact}}</code> · {{mode_cn}} ({{duration}})\n{{#if details_html}}\n{{details_html}}\n{{/if}}"
        }
        ("minimal", "emby_event") => {
            "<b>{{icon}} {{header_name}}</b>{{#if library_name}} · 📂 {{library_name}}{{/if}}{{#if rating}} · ⭐ {{rating}}{{/if}}"
        }
        ("detailed", "emby_event") => {
            "<b>{{icon}} 新入库 · {{header_name}}</b>\n类型：{{kind_cn}}{{#if rating}} · ⭐ <code>{{rating}}</code>{{/if}}{{#if library_name}}\n📂 媒体库：{{library_name}}{{/if}}{{#if tmdb_id}}\n🎬 TMDB：<code>{{tmdb_id}}</code>{{/if}}{{#if imdb_id}} · 🎞️ IMDb：<code>{{imdb_id}}</code>{{/if}}{{#if item_path}}\n📁 路径：<code>{{item_path}}</code>{{/if}}{{#if overview}}\n\n<blockquote expandable>{{overview}}</blockquote>{{/if}}\n<i>🕒 {{timestamp}}</i>"
        }
        ("emby_card", "emby_event") => {
            "<b>{{icon}} {{header_name}}</b>\n{{#if rating}}⭐ <b>{{rating}}</b> · {{/if}}{{kind_cn}}{{#if library_name}} · 📂 {{library_name}}{{/if}}\n{{#if tmdb_id}}🎬 <code>{{tmdb_id}}</code>{{/if}}{{#if imdb_id}} · 🎞️ <code>{{imdb_id}}</code>{{/if}}\n{{#if overview}}\n<blockquote expandable>{{overview}}</blockquote>\n{{/if}}<i>🕒 {{timestamp}}</i>"
        }
        (_, "emby_event") => {
            "<b>{{icon}} 新入库 · {{header_name}}</b>\n{{#if rating}}⭐ <code>{{rating}}</code> · {{/if}}{{kind_cn}}{{#if library_name}} · 📂 {{library_name}}{{/if}}{{#if tmdb_id}} · TMDB <code>{{tmdb_id}}</code>{{/if}}\n{{#if overview}}\n<blockquote expandable>{{overview}}</blockquote>\n{{/if}}<i>🕒 {{timestamp}}</i>"
        }
        ("minimal", "circuit_breaker") => "<b>🚨 {{title}}</b> · {{content}}",
        (_, "circuit_breaker") => {
            "<b>🚨 {{title}}</b>\n\n<blockquote expandable>{{content}}</blockquote>\n<i>🕒 {{timestamp}}</i>"
        }
        _ => "<b>🔔 {{title}}</b>\n\n{{content}}",
    }
}

pub(crate) fn render_sync_telegram_html(
    tg: &TelegramChannelConfig,
    category: &str,
    stats: &SyncExecutionStats,
    events: &[DownstreamChangeEvent],
) -> String {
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
    let max_folders = if tg.template_preset == "detailed" {
        12
    } else {
        8
    };
    let details_html = format_sync_details_html(events, max_folders);
    let timestamp = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();

    let vars: HashMap<&str, String> = HashMap::from([
        ("icon", icon.to_string()),
        ("event_label", event_label.to_string()),
        ("task_name", stats.task_name.clone()),
        ("mode", stats.mode.clone()),
        ("mode_cn", mode_cn.to_string()),
        ("duration", duration),
        ("stats_compact", stats_compact),
        ("strm_created", stats.strm_created.to_string()),
        ("strm_deleted", stats.strm_deleted.to_string()),
        ("meta_downloaded", stats.meta_downloaded.to_string()),
        ("meta_deleted", stats.meta_deleted_or_gc.to_string()),
        ("first_item", first_item),
        ("details_html", details_html),
        ("timestamp", timestamp),
    ]);
    let raw_html_vars = HashSet::from(["details_html"]);
    let custom = tg
        .custom_templates
        .get(category)
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let tpl = custom.unwrap_or_else(|| preset_template_for(&tg.template_preset, category));
    render_template_str(tpl, &vars, &raw_html_vars)
}

pub(crate) fn render_emby_telegram_html(
    tg: &TelegramChannelConfig,
    card: &EmbyMediaNotifyCard,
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
    let vars: HashMap<&str, String> = HashMap::from([
        ("icon", icon.to_string()),
        ("kind_cn", kind_cn.to_string()),
        ("header_name", header_name),
        ("title", card.title.trim().to_string()),
        ("episode_label", card.episode_label.trim().to_string()),
        (
            "year",
            card.year
                .filter(|&y| y > 0)
                .map(|y| y.to_string())
                .unwrap_or_default(),
        ),
        ("rating", rating_str),
        ("library_name", card.library_name.trim().to_string()),
        ("tmdb_id", card.tmdb_id.trim().to_string()),
        ("imdb_id", card.imdb_id.trim().to_string()),
        ("overview", overview),
        ("item_path", card.item_path.trim().to_string()),
        ("public_link", card.public_link.trim().to_string()),
        ("timestamp", ts),
    ]);
    let raw_html_vars = HashSet::new();
    let custom = tg
        .custom_templates
        .get("emby_event")
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let tpl = custom.unwrap_or_else(|| preset_template_for(&tg.template_preset, "emby_event"));
    render_template_str(tpl, &vars, &raw_html_vars)
}

pub(crate) fn render_generic_telegram_html(
    tg: &TelegramChannelConfig,
    category: &str,
    title: &str,
    content: &str,
) -> String {
    let trimmed_title = title.trim();
    let trimmed_content = content.trim();
    // Prevent duplicate title if content already starts with the same title line.
    let dedup_content = if !trimmed_title.is_empty() {
        trimmed_content
            .strip_prefix(trimmed_title)
            .map(str::trim_start)
            .unwrap_or(trimmed_content)
    } else {
        trimmed_content
    };
    let vars: HashMap<&str, String> = HashMap::from([
        ("title", trimmed_title.to_string()),
        ("content", dedup_content.to_string()),
        (
            "timestamp",
            Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        ),
    ]);
    let raw_html_vars = HashSet::new();
    let custom = tg
        .custom_templates
        .get(category)
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let tpl = custom.unwrap_or_else(|| preset_template_for(&tg.template_preset, category));
    render_template_str(tpl, &vars, &raw_html_vars)
}

pub(crate) fn build_emby_inline_keyboard(card: &EmbyMediaNotifyCard) -> Option<Value> {
    let mut row: Vec<Value> = Vec::new();
    let pub_link = card.public_link.trim().trim_end_matches('/');
    if pub_link.starts_with("http://") || pub_link.starts_with("https://") {
        let target_id = if !card.item_id.trim().is_empty() {
            card.item_id.trim()
        } else {
            card.series_id.trim()
        };
        let play_url = if !target_id.is_empty() && !pub_link.contains("#!/item") {
            format!("{}/web/index.html#!/item?id={}", pub_link, target_id)
        } else {
            pub_link.to_string()
        };
        row.push(json!({ "text": "▶️ 在 Emby 中播放", "url": play_url }));
    }
    let tmdb = card.tmdb_id.trim();
    if !tmdb.is_empty() && tmdb.chars().all(|c| c.is_ascii_digit()) {
        let kind = if card.media_kind == "movie" {
            "movie"
        } else {
            "tv"
        };
        row.push(json!({
            "text": "🎬 TMDB",
            "url": format!("https://www.themoviedb.org/{}/{}", kind, tmdb)
        }));
    }
    let imdb = card.imdb_id.trim();
    if imdb.starts_with("tt") && imdb.len() > 2 && imdb[2..].chars().all(|c| c.is_ascii_digit()) {
        row.push(json!({
            "text": "🎞️ IMDb",
            "url": format!("https://www.imdb.com/title/{}/", imdb)
        }));
    }
    if row.is_empty() {
        None
    } else {
        Some(json!({ "inline_keyboard": [row] }))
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
    if name.is_empty() {
        None
    } else {
        Some((is_close, name))
    }
}

fn update_tag_stack_for_segment(segment: &str, stack: &mut Vec<OpenHtmlTag>) {
    let bytes = segment.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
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
    stack.iter().map(|t| t.open_raw.as_str()).collect()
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

        // Find safe split byte index within `budget` characters (never inside `<...>` or `&...;`).
        let mut in_tag = false;
        let mut in_entity = false;
        let mut last_newline_byte: Option<usize> = None;
        let mut last_safe_byte = 0usize;

        for (byte_idx, ch) in remaining.char_indices().take(budget) {
            if ch == '<' {
                in_tag = true;
            } else if ch == '>' && in_tag {
                in_tag = false;
            } else if ch == '&' && !in_tag {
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

        let split_at = match last_newline_byte {
            Some(nl) if nl >= last_safe_byte / 2 => nl,
            _ if last_safe_byte > 0 => last_safe_byte,
            _ => remaining
                .char_indices()
                .nth(budget.min(remaining.chars().count()))
                .map(|(idx, _)| idx)
                .unwrap_or(remaining.len()),
        };

        let piece = remaining[..split_at].trim_end();
        let mut next_stack = active_stack.clone();
        update_tag_stack_for_segment(piece, &mut next_stack);
        let chunk = format!("{}{}{}", prefix, piece, close_tags_suffix(&next_stack));
        chunks.push(chunk);
        active_stack = next_stack;
        remaining = remaining[split_at..].trim_start_matches('\n');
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
            strm_created: 0,
            strm_deleted: 1,
            folders_fast_deleted: 0,
            meta_downloaded: 0,
            meta_deleted_or_gc: 0,
            ..Default::default()
        };
        assert_eq!(friendly_sync_mode_label(&stats.mode), "实时监听");
        assert_eq!(format_compact_stats(&stats), "-1 STRM");
    }

    #[test]
    fn test_render_template_if_blocks_and_html_escaping() {
        let vars = HashMap::from([
            ("title", "A <B> & \"C\"".to_string()),
            ("rating", String::new()),
            ("library", "动漫".to_string()),
        ]);
        let rendered = render_template_str(
            "<b>{{title}}</b>{{#if rating}} ⭐ {{rating}}{{/if}}\n{{#if library}}📂 {{library}}{{/if}}",
            &vars,
            &HashSet::new(),
        );
        assert_eq!(rendered, "<b>A &lt;B&gt; &amp; &quot;C&quot;</b>\n📂 动漫");
    }

    #[test]
    fn test_split_telegram_html_chunks_balances_open_tags() {
        let body = format!(
            "<b>标题</b>\n<blockquote expandable>{}</blockquote>",
            "第一行内容测试\n".repeat(40)
        );
        let chunks = split_telegram_html_chunks(&body, 160, 200);
        assert!(chunks.len() >= 2);
        assert!(chunks[0].ends_with("</blockquote>"));
        assert!(chunks[1].starts_with("<blockquote expandable>"));
        for chunk in &chunks {
            assert!(chunk.chars().count() <= 200);
        }
    }
}
