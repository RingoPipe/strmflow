use super::super::notifications::EmbyMediaNotifyCard;
use super::emby_card::{
    build_emby_common_vars, resolve_emby_imdb_url, resolve_emby_play_url, resolve_emby_tmdb_url,
};
use super::generic::{build_generic_vars, is_structured_telegram_category};
use super::sync_render::build_sync_common_vars;
use super::template::render_template_with_escaper;
use super::MpNamingTemplates;
use crate::models::{
    DownstreamChangeEvent, SyncExecutionStats, TelegramChannelConfig, TelegramInlineButtonTemplate,
};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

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
