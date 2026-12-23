use super::super::escaping::{escape_telegram_html, format_tg_time_html};
use super::super::sync_details::{
    format_compact_stats, format_duration_compact, format_sync_changes_diff_rich_html,
    format_sync_changes_diff_text, format_sync_details_html, format_sync_details_rich_table_html,
    friendly_sync_mode_label, group_sync_events,
};
use super::super::MpNamingTemplates;
use crate::models::{
    parse_media_specs_with_templates, DownstreamChangeEvent, ParsedMediaSpecs, SyncExecutionStats,
    TelegramChannelConfig,
};
use chrono::Local;
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub(super) fn sync_max_folders(tg: &TelegramChannelConfig) -> usize {
    if tg.template_preset == "detailed" {
        12
    } else {
        8
    }
}

pub(super) fn first_event_filename(events: &[DownstreamChangeEvent]) -> String {
    events
        .first()
        .map(|ev| {
            let norm = ev.local_path.replace('\\', "/");
            Path::new(&norm)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| ev.local_path.clone())
        })
        .unwrap_or_default()
}

fn format_spec_pills(tokens: &[String]) -> String {
    tokens
        .iter()
        .map(|t| format!("<code>{}</code>", escape_telegram_html(t)))
        .collect::<Vec<_>>()
        .join(" ")
}

fn extract_sync_media_specs(
    events: &[DownstreamChangeEvent],
    folder_count: usize,
    mp: MpNamingTemplates<'_>,
) -> ParsedMediaSpecs {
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
    specs
}

pub(in super::super) fn build_sync_common_vars(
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
    let first_item = first_event_filename(events);
    let grouped = group_sync_events(events, 60);
    let folder_count = grouped.len();
    let folder_count_label = if folder_count >= 2 {
        format!("{} 目录", folder_count)
    } else {
        String::new()
    };
    let top_folder = grouped.keys().next().cloned().unwrap_or_default();
    let max_folders = sync_max_folders(tg);
    let now = Local::now();
    let unix_ts = now.timestamp();
    let timestamp = now.format("%Y-%m-%d %H:%M:%S").to_string();
    let timestamp_html = format_tg_time_html(unix_ts, &timestamp);
    let details_html = format_sync_details_html(events, max_folders);
    let changes_diff = format_sync_changes_diff_text(events, max_folders);
    let changes_diff_html = format_sync_changes_diff_rich_html(events, max_folders);
    let details_rich_table_html = format_sync_details_rich_table_html(events, max_folders);

    let specs = extract_sync_media_specs(events, folder_count, mp);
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

pub(super) fn sync_raw_html_vars() -> HashSet<&'static str> {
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
