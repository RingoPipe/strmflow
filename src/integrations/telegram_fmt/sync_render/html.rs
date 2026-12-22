use super::super::presets::{preset_template_for, rich_html_preset_template_for};
use super::super::template::render_template_str;
use super::super::MpNamingTemplates;
use super::context::{build_sync_common_vars, sync_raw_html_vars};
use crate::models::{DownstreamChangeEvent, SyncExecutionStats, TelegramChannelConfig};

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
