use super::escaping::{
    escape_rich_markdown_inline, escape_telegram_html, escape_telegram_markdown_v2,
    escape_telegram_markdown_v2_code, format_tg_time_html, format_tg_time_markdown_v2,
};
use super::presets::{preset_template_for, rich_html_preset_template_for};
use super::sync_details::{
    format_compact_stats, format_duration_compact, format_sync_changes_diff_rich_html,
    format_sync_changes_diff_text, format_sync_details_html, format_sync_details_markdown_v2,
    format_sync_details_rich_markdown, format_sync_details_rich_table_html,
    format_sync_details_rich_table_markdown, friendly_sync_mode_label, group_sync_events,
};
use super::template::{
    html_to_telegram_markdown_v2, render_template_str, render_template_with_escaper,
};
use super::MpNamingTemplates;
use crate::models::{
    parse_media_specs_with_templates, DownstreamChangeEvent, ParsedMediaSpecs, SyncExecutionStats,
    TelegramChannelConfig,
};
use chrono::Local;
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub(super) fn build_sync_common_vars(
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
