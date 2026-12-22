use super::merge_field;
use crate::api::config::{
    merge_preserved_headers, target_origin_matches, telegram_origin_matches, wechat_origin_matches,
};
use crate::models::{
    AppConfig, CustomMessageNotifyConfig, TelegramChannelConfig, WeChatChannelConfig,
};

pub(super) fn merge_telegram_diff(
    live: &mut TelegramChannelConfig,
    prep: TelegramChannelConfig,
    existing: &TelegramChannelConfig,
    raw: &TelegramChannelConfig,
) {
    let prev_live_tg_base = live.api_base_url.clone();
    let tg_base_changed = prep.api_base_url != existing.api_base_url;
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
        &mut live.filter_words,
        prep.filter_words,
        &existing.filter_words,
    );
    if tg_base_changed {
        live.api_base_url = prep.api_base_url;
    }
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

pub(super) fn merge_wechat_and_custom_notify_diff(
    live: &mut AppConfig,
    prep_wechat: WeChatChannelConfig,
    prep_custom_notify: CustomMessageNotifyConfig,
    existing: &AppConfig,
    raw_wechat: &WeChatChannelConfig,
    raw_custom_notify: CustomMessageNotifyConfig,
) {
    let prev_live_wc_proxy = live.wechat.proxy_url.clone();
    let wc_proxy_changed = prep_wechat.proxy_url != existing.wechat.proxy_url;
    merge_field(
        &mut live.wechat.enabled,
        prep_wechat.enabled,
        &existing.wechat.enabled,
    );
    merge_field(
        &mut live.wechat.mode,
        prep_wechat.mode,
        &existing.wechat.mode,
    );
    merge_field(
        &mut live.wechat.corpid,
        prep_wechat.corpid,
        &existing.wechat.corpid,
    );
    merge_field(
        &mut live.wechat.agentid,
        prep_wechat.agentid,
        &existing.wechat.agentid,
    );
    merge_field(
        &mut live.wechat.touser,
        prep_wechat.touser,
        &existing.wechat.touser,
    );
    if wc_proxy_changed {
        live.wechat.proxy_url = prep_wechat.proxy_url;
    }
    let wc_origin_changed =
        wc_proxy_changed && !wechat_origin_matches(&live.wechat.proxy_url, &prev_live_wc_proxy);
    if !raw_wechat.appsecret.trim().is_empty()
        && (prep_wechat.appsecret != existing.wechat.appsecret || wc_origin_changed)
    {
        live.wechat.appsecret = raw_wechat.appsecret.clone();
    } else if wc_origin_changed {
        live.wechat.appsecret.clear();
    }
    if !raw_wechat.bot_webhook_key.trim().is_empty()
        && (prep_wechat.bot_webhook_key != existing.wechat.bot_webhook_key || wc_origin_changed)
    {
        live.wechat.bot_webhook_key = raw_wechat.bot_webhook_key.clone();
    } else if wc_origin_changed {
        live.wechat.bot_webhook_key.clear();
    }
    merge_field(
        &mut live.wechat.notify_realtime_strm,
        prep_wechat.notify_realtime_strm,
        &existing.wechat.notify_realtime_strm,
    );
    merge_field(
        &mut live.wechat.notify_sync_task,
        prep_wechat.notify_sync_task,
        &existing.wechat.notify_sync_task,
    );
    merge_field(
        &mut live.wechat.notify_circuit_breaker,
        prep_wechat.notify_circuit_breaker,
        &existing.wechat.notify_circuit_breaker,
    );
    merge_field(
        &mut live.wechat.notify_emby_event,
        prep_wechat.notify_emby_event,
        &existing.wechat.notify_emby_event,
    );
    merge_field(
        &mut live.wechat.filter_words,
        prep_wechat.filter_words,
        &existing.wechat.filter_words,
    );
    merge_field(
        &mut live.wechat.msg_type,
        prep_wechat.msg_type,
        &existing.wechat.msg_type,
    );
    merge_field(
        &mut live.wechat.default_pic_url,
        prep_wechat.default_pic_url,
        &existing.wechat.default_pic_url,
    );
    merge_field(
        &mut live.wechat.default_link_url,
        prep_wechat.default_link_url,
        &existing.wechat.default_link_url,
    );

    let prev_live_cn_url = live.custom_notify.url.clone();
    let cn_url_changed = prep_custom_notify.url != existing.custom_notify.url;
    merge_field(
        &mut live.custom_notify.enabled,
        prep_custom_notify.enabled,
        &existing.custom_notify.enabled,
    );
    merge_field(
        &mut live.custom_notify.name,
        prep_custom_notify.name,
        &existing.custom_notify.name,
    );
    merge_field(
        &mut live.custom_notify.method,
        prep_custom_notify.method,
        &existing.custom_notify.method,
    );
    if cn_url_changed {
        live.custom_notify.url = prep_custom_notify.url;
    }
    if prep_custom_notify.headers != existing.custom_notify.headers || cn_url_changed {
        let mut next_headers = raw_custom_notify.headers;
        if target_origin_matches(&live.custom_notify.url, &prev_live_cn_url) {
            merge_preserved_headers(&mut next_headers, &live.custom_notify.headers);
        }
        live.custom_notify.headers = next_headers;
    }
    merge_field(
        &mut live.custom_notify.body_template,
        prep_custom_notify.body_template,
        &existing.custom_notify.body_template,
    );
}
