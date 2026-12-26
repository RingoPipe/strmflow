use super::super::merge_field;
use crate::api::config::{merge_preserved_proxy_url, telegram_origin_matches};
use crate::models::TelegramChannelConfig;

pub(in super::super) fn merge_telegram_diff(
    live: &mut TelegramChannelConfig,
    prep: TelegramChannelConfig,
    existing: &TelegramChannelConfig,
    raw: &TelegramChannelConfig,
) {
    let prev_live_tg_base = live.api_base_url.clone();
    merge_field(&mut live.enabled, prep.enabled, &existing.enabled);
    merge_field(&mut live.chat_id, prep.chat_id, &existing.chat_id);
    merge_field(
        &mut live.user_whitelist,
        prep.user_whitelist,
        &existing.user_whitelist,
    );
    merge_field(
        &mut live.use_google_proxy,
        prep.use_google_proxy,
        &existing.use_google_proxy,
    );
    merge_field(
        &mut live.notify_realtime_strm,
        prep.notify_realtime_strm,
        &existing.notify_realtime_strm,
    );
    merge_field(
        &mut live.notify_sync_task,
        prep.notify_sync_task,
        &existing.notify_sync_task,
    );
    merge_field(
        &mut live.notify_circuit_breaker,
        prep.notify_circuit_breaker,
        &existing.notify_circuit_breaker,
    );
    merge_field(
        &mut live.notify_emby_event,
        prep.notify_emby_event,
        &existing.notify_emby_event,
    );
    merge_field(
        &mut live.notify_system_health,
        prep.notify_system_health,
        &existing.notify_system_health,
    );
    merge_field(
        &mut live.filter_words,
        prep.filter_words,
        &existing.filter_words,
    );
    let tg_base_changed = if raw.api_base_url.trim().is_empty() {
        if !existing.api_base_url.trim().is_empty() {
            live.api_base_url.clear();
            true
        } else {
            false
        }
    } else if prep.api_base_url != existing.api_base_url {
        live.api_base_url = merge_preserved_proxy_url(&raw.api_base_url, &live.api_base_url);
        true
    } else {
        false
    };
    let tg_origin_changed =
        tg_base_changed && !telegram_origin_matches(&live.api_base_url, &prev_live_tg_base);
    if !raw.bot_token.trim().is_empty()
        && (prep.bot_token != existing.bot_token || tg_origin_changed)
    {
        live.bot_token = raw.bot_token.clone();
    } else if tg_origin_changed {
        live.bot_token.clear();
    }
    merge_field(
        &mut live.message_thread_id,
        prep.message_thread_id,
        &existing.message_thread_id,
    );
    merge_field(
        &mut live.disable_notification,
        prep.disable_notification,
        &existing.disable_notification,
    );
    merge_field(
        &mut live.protect_content,
        prep.protect_content,
        &existing.protect_content,
    );
    merge_field(
        &mut live.enable_inline_buttons,
        prep.enable_inline_buttons,
        &existing.enable_inline_buttons,
    );
    merge_field(&mut live.parse_mode, prep.parse_mode, &existing.parse_mode);
    merge_field(
        &mut live.template_preset,
        prep.template_preset,
        &existing.template_preset,
    );
    merge_field(
        &mut live.emby_poster_style,
        prep.emby_poster_style,
        &existing.emby_poster_style,
    );
    if raw.clear_tmdb_api_key {
        live.tmdb_api_key.clear();
    } else if !raw.tmdb_api_key.trim().is_empty() && prep.tmdb_api_key != existing.tmdb_api_key {
        live.tmdb_api_key = raw.tmdb_api_key.clone();
    }
    live.clear_tmdb_api_key = false;
    merge_field(
        &mut live.custom_templates,
        prep.custom_templates,
        &existing.custom_templates,
    );
    merge_field(
        &mut live.custom_rich_templates,
        prep.custom_rich_templates,
        &existing.custom_rich_templates,
    );
    merge_field(
        &mut live.custom_inline_buttons,
        prep.custom_inline_buttons,
        &existing.custom_inline_buttons,
    );
    merge_field(
        &mut live.saved_templates,
        prep.saved_templates,
        &existing.saved_templates,
    );
    merge_field(
        &mut live.active_template_ids,
        prep.active_template_ids,
        &existing.active_template_ids,
    );
    merge_field(
        &mut live.emby_aggregate_window_secs,
        prep.emby_aggregate_window_secs,
        &existing.emby_aggregate_window_secs,
    );
    merge_field(
        &mut live.category_routes,
        prep.category_routes,
        &existing.category_routes,
    );
}
