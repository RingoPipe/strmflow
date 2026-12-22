use super::*;
use crate::integrations::telegram_fmt::MpNamingTemplates;
use crate::models::{DownstreamChangeEvent, SyncExecutionStats, TelegramChannelConfig};

fn sample_stats() -> SyncExecutionStats {
    SyncExecutionStats {
        task_name: "Movies_4K".to_string(),
        mode: "incremental".to_string(),
        duration_ms: 1450,
        strm_created: 1,
        strm_deleted: 0,
        meta_downloaded: 2,
        meta_deleted_or_gc: 0,
        folders_fast_deleted: 0,
        ..Default::default()
    }
}

fn sample_events() -> Vec<DownstreamChangeEvent> {
    vec![DownstreamChangeEvent {
        action: "create".to_string(),
        media_kind: "strm".to_string(),
        is_dir: false,
        local_path: "/strm/Movies/Dune (2021)/Dune.2021.2160p.WEB-DL.H265.HDR.Atmos.strm"
            .to_string(),
        cloud_rel_path: "Movies/Dune (2021)/Dune.2021.2160p.WEB-DL.H265.HDR.Atmos.mkv".to_string(),
        file_size: 100,
    }]
}

#[test]
fn build_sync_common_vars_extracts_specs_and_event_fields() {
    let tg = TelegramChannelConfig::default();
    let stats = sample_stats();
    let events = sample_events();
    let (vars, unix_ts) = build_sync_common_vars(
        &tg,
        "realtime_strm",
        &stats,
        &events,
        MpNamingTemplates::default(),
    );

    assert!(unix_ts > 0);
    assert_eq!(vars.get("icon").map(String::as_str), Some("⚡"));
    assert_eq!(
        vars.get("event_label").map(String::as_str),
        Some("实时同步")
    );
    assert_eq!(vars.get("task_name").map(String::as_str), Some("Movies_4K"));
    assert_eq!(
        vars.get("first_item").map(String::as_str),
        Some("Dune.2021.2160p.WEB-DL.H265.HDR.Atmos.strm")
    );
    assert_eq!(vars.get("has_media_specs").map(String::as_str), Some("1"));
    assert!(vars
        .get("quality_html")
        .is_some_and(|v| v.contains("<code>")));
}

#[test]
fn render_sync_rich_markdown_covers_presets_and_custom_template() {
    let stats = sample_stats();
    let events = sample_events();

    let minimal_tg = TelegramChannelConfig {
        template_preset: "minimal".to_string(),
        ..Default::default()
    };
    let minimal = render_sync_telegram_rich_markdown_with_mp(
        &minimal_tg,
        "sync_task",
        &stats,
        &events,
        MpNamingTemplates::default(),
    );
    assert!(minimal.contains("**Movies_4K**"));
    assert!(minimal.contains("Dune.2021.2160p.WEB-DL.H265.HDR.Atmos.strm"));

    let detailed_tg = TelegramChannelConfig {
        template_preset: "detailed".to_string(),
        ..Default::default()
    };
    let detailed = render_sync_telegram_rich_markdown_with_mp(
        &detailed_tg,
        "sync_task",
        &stats,
        &events,
        MpNamingTemplates::default(),
    );
    assert!(detailed.contains("**同步完成 · Movies_4K**"));
    assert!(detailed.contains("---"));

    let mut custom_tg = TelegramChannelConfig::default();
    custom_tg.custom_templates.insert(
        "sync_task".to_string(),
        "Custom {{task_name}}\n{{details_html}}".to_string(),
    );
    let custom = render_sync_telegram_rich_markdown_with_mp(
        &custom_tg,
        "sync_task",
        &stats,
        &events,
        MpNamingTemplates::default(),
    );
    assert!(custom.starts_with("Custom Movies_4K"));
}

#[test]
fn render_sync_markdown_v2_covers_presets_and_custom_templates() {
    let stats = sample_stats();
    let events = sample_events();

    let minimal_tg = TelegramChannelConfig {
        template_preset: "minimal".to_string(),
        ..Default::default()
    };
    let minimal = render_sync_telegram_markdown_v2(&minimal_tg, "realtime_strm", &stats, &events);
    assert!(minimal.contains(r"*⚡ Movies\_4K*"));

    let detailed_tg = TelegramChannelConfig {
        template_preset: "detailed".to_string(),
        ..Default::default()
    };
    let detailed = render_sync_telegram_markdown_v2(&detailed_tg, "sync_task", &stats, &events);
    assert!(detailed.contains(r"*📦 同步完成 · Movies\_4K*"));
    assert!(detailed.contains("统计："));

    let mut html_custom_tg = TelegramChannelConfig::default();
    html_custom_tg
        .custom_templates
        .insert("sync_task".to_string(), "<b>{{task_name}}</b>".to_string());
    let from_html = render_sync_telegram_markdown_v2(&html_custom_tg, "sync_task", &stats, &events);
    assert!(from_html.contains(r"*Movies\_4K*"));

    let mut plain_custom_tg = TelegramChannelConfig::default();
    plain_custom_tg.custom_templates.insert(
        "sync_task".to_string(),
        "Task {{task_name}} at {{tg_time}}".to_string(),
    );
    let from_plain =
        render_sync_telegram_markdown_v2(&plain_custom_tg, "sync_task", &stats, &events);
    assert!(from_plain.contains(r"Task Movies\_4K at "));
}
