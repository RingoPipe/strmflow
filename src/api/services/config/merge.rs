use super::secrets::{
    preserve_alist_target_secrets, preserve_emby_server_secrets, preserve_outbound_webhook_secrets,
    preserve_rclone_target_secrets,
};
use crate::api::config::{
    merge_preserved_headers, merge_preserved_proxy_url, target_origin_matches,
    telegram_origin_matches, wechat_origin_matches,
};
use crate::models::*;
use uuid::Uuid;

fn merge_field<T: PartialEq>(live: &mut T, candidate: T, snapshot: &T) {
    if &candidate != snapshot {
        *live = candidate;
    }
}

fn merge_auth_diff(
    live: &mut AuthConfig,
    prep: AuthConfig,
    existing: &AuthConfig,
    raw_token: String,
    hashed_new_password: Option<String>,
) -> bool {
    let live_before = live.clone();
    let enabled_changed = prep.enabled != existing.enabled;
    let username_changed = prep.username != existing.username;
    let password_changed = hashed_new_password.is_some();
    let api_token_explicitly_set = !raw_token.trim().is_empty() && raw_token != existing.api_token;

    if enabled_changed {
        live.enabled = prep.enabled;
    }
    if username_changed {
        live.username = prep.username;
    }
    if let Some(hashed) = hashed_new_password {
        live.password = hashed;
    }
    let should_rotate_token = (enabled_changed && !live_before.enabled && live.enabled)
        || username_changed
        || password_changed;
    if should_rotate_token {
        if raw_token.trim().is_empty()
            || raw_token == existing.api_token
            || raw_token == live_before.api_token
        {
            live.api_token = Uuid::new_v4().to_string();
        } else {
            live.api_token = raw_token;
        }
    } else if api_token_explicitly_set {
        live.api_token = raw_token;
    } else if live.api_token.trim().is_empty() {
        live.api_token = Uuid::new_v4().to_string();
    }

    live.api_token != live_before.api_token
        || live.password != live_before.password
        || live.username != live_before.username
        || (!live_before.enabled && live.enabled)
}

fn merge_server_diff(
    live: &mut ServerConfig,
    prep: ServerConfig,
    existing: &ServerConfig,
    raw: &ServerConfig,
) {
    merge_field(&mut live.public_url, prep.public_url, &existing.public_url);
    merge_field(
        &mut live.oauth_redirect_uri,
        prep.oauth_redirect_uri,
        &existing.oauth_redirect_uri,
    );
    merge_field(
        &mut live.gd_webhook_path,
        prep.gd_webhook_path,
        &existing.gd_webhook_path,
    );
    if !raw.gd_webhook_secret.trim().is_empty()
        && prep.gd_webhook_secret != existing.gd_webhook_secret
    {
        live.gd_webhook_secret = raw.gd_webhook_secret.clone();
    }
    if live.gd_webhook_secret.trim().is_empty() {
        live.gd_webhook_secret = Uuid::new_v4().simple().to_string();
    }
    merge_field(
        &mut live.restrict_to_domain,
        prep.restrict_to_domain,
        &existing.restrict_to_domain,
    );
    merge_field(
        &mut live.ssl_enabled,
        prep.ssl_enabled,
        &existing.ssl_enabled,
    );
    merge_field(
        &mut live.ssl_cert_path,
        prep.ssl_cert_path,
        &existing.ssl_cert_path,
    );
    merge_field(
        &mut live.ssl_key_path,
        prep.ssl_key_path,
        &existing.ssl_key_path,
    );
    merge_field(
        &mut live.debounce_seconds,
        prep.debounce_seconds,
        &existing.debounce_seconds,
    );
    merge_field(
        &mut live.rclone_wait_seconds,
        prep.rclone_wait_seconds,
        &existing.rclone_wait_seconds,
    );
    merge_field(
        &mut live.fallback_poll_minutes,
        prep.fallback_poll_minutes,
        &existing.fallback_poll_minutes,
    );
    merge_field(
        &mut live.metrics_enabled,
        prep.metrics_enabled,
        &existing.metrics_enabled,
    );
    if !raw.metrics_token.trim().is_empty() && prep.metrics_token != existing.metrics_token {
        live.metrics_token = raw.metrics_token.clone();
    }
    merge_field(
        &mut live.metrics_loopback_only,
        prep.metrics_loopback_only,
        &existing.metrics_loopback_only,
    );
    merge_field(
        &mut live.block_private_outbound,
        prep.block_private_outbound,
        &existing.block_private_outbound,
    );
    merge_field(
        &mut live.outbound_allowlist,
        prep.outbound_allowlist,
        &existing.outbound_allowlist,
    );
    merge_field(&mut live.brand_icon, prep.brand_icon, &existing.brand_icon);
}

fn merge_google_and_logging_diff(
    live: &mut AppConfig,
    prep_google: GoogleGlobalConfig,
    prep_logging: LoggingConfig,
    existing: &AppConfig,
    raw_google: &GoogleGlobalConfig,
) {
    if raw_google.proxy_url.trim().is_empty() {
        if !existing.google.proxy_url.trim().is_empty() {
            live.google.proxy_url.clear();
        }
    } else if prep_google.proxy_url != existing.google.proxy_url {
        live.google.proxy_url =
            merge_preserved_proxy_url(&raw_google.proxy_url, &live.google.proxy_url);
    }
    if prep_google.qps_limit.to_bits() != existing.google.qps_limit.to_bits() {
        live.google.qps_limit = prep_google.qps_limit;
    }
    merge_field(
        &mut live.google.list_delay_ms,
        prep_google.list_delay_ms,
        &existing.google.list_delay_ms,
    );
    merge_field(
        &mut live.google.personal_drive_alias,
        prep_google.personal_drive_alias,
        &existing.google.personal_drive_alias,
    );

    // Field-level merge preserves concurrent set_log_level updates.
    merge_field(
        &mut live.logging.log_level,
        prep_logging.log_level,
        &existing.logging.log_level,
    );
    merge_field(
        &mut live.logging.log_save_enabled,
        prep_logging.log_save_enabled,
        &existing.logging.log_save_enabled,
    );
    merge_field(
        &mut live.logging.log_dir,
        prep_logging.log_dir,
        &existing.logging.log_dir,
    );
    merge_field(
        &mut live.logging.log_max_size_mb,
        prep_logging.log_max_size_mb,
        &existing.logging.log_max_size_mb,
    );
    merge_field(
        &mut live.logging.cleanup_enabled,
        prep_logging.cleanup_enabled,
        &existing.logging.cleanup_enabled,
    );
    merge_field(
        &mut live.logging.retention_days,
        prep_logging.retention_days,
        &existing.logging.retention_days,
    );
    merge_field(
        &mut live.logging.cleanup_cron,
        prep_logging.cleanup_cron,
        &existing.logging.cleanup_cron,
    );
}

fn merge_telegram_diff(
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

fn merge_wechat_and_custom_notify_diff(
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

fn merge_integrations_and_webhooks_diff(
    live: &mut AppConfig,
    prepared: &mut AppConfig,
    existing: &AppConfig,
    raw_incoming: &mut AppConfig,
) {
    merge_field(
        &mut live.rclone_shared_mappings,
        std::mem::take(&mut prepared.rclone_shared_mappings),
        &existing.rclone_shared_mappings,
    );
    if prepared.rclone_targets != existing.rclone_targets
        || raw_incoming.rclone_targets.iter().any(|r| r.clear_password)
    {
        let mut next = std::mem::take(&mut raw_incoming.rclone_targets);
        preserve_rclone_target_secrets(&mut next, &live.rclone_targets);
        live.rclone_targets = next;
    }
    if prepared.alist_targets != existing.alist_targets {
        let mut next = std::mem::take(&mut raw_incoming.alist_targets);
        preserve_alist_target_secrets(&mut next, &live.alist_targets);
        live.alist_targets = next;
    }
    if prepared.emby_servers != existing.emby_servers {
        let mut next = std::mem::take(&mut raw_incoming.emby_servers);
        preserve_emby_server_secrets(&mut next, &live.emby_servers);
        live.emby_servers = next;
    }
    if !raw_incoming.emby_webhook.callback_secret.trim().is_empty()
        && prepared.emby_webhook.callback_secret != existing.emby_webhook.callback_secret
    {
        live.emby_webhook.callback_secret =
            std::mem::take(&mut raw_incoming.emby_webhook.callback_secret);
    }
    if live.emby_webhook.callback_secret.trim().is_empty() {
        live.emby_webhook.callback_secret = Uuid::new_v4().simple().to_string();
    }
    merge_field(
        &mut live.emby_webhook.push_library_new_to_notify,
        prepared.emby_webhook.push_library_new_to_notify,
        &existing.emby_webhook.push_library_new_to_notify,
    );
    merge_field(
        &mut live.emby_webhook.sync_delete_enabled,
        prepared.emby_webhook.sync_delete_enabled,
        &existing.emby_webhook.sync_delete_enabled,
    );
    merge_field(
        &mut live.emby_webhook.sync_delete_exclude_dirs,
        std::mem::take(&mut prepared.emby_webhook.sync_delete_exclude_dirs),
        &existing.emby_webhook.sync_delete_exclude_dirs,
    );

    let prev_live_mp_host = live.moviepilot.host.clone();
    let mp_host_changed = prepared.moviepilot.host != existing.moviepilot.host;
    merge_field(
        &mut live.moviepilot.enabled,
        prepared.moviepilot.enabled,
        &existing.moviepilot.enabled,
    );
    if mp_host_changed {
        live.moviepilot.host = std::mem::take(&mut prepared.moviepilot.host);
    }
    let mp_origin_changed =
        mp_host_changed && !target_origin_matches(&live.moviepilot.host, &prev_live_mp_host);
    if raw_incoming.moviepilot.clear_api_key {
        live.moviepilot.api_key.clear();
    } else if !raw_incoming.moviepilot.api_key.trim().is_empty()
        && (prepared.moviepilot.api_key != existing.moviepilot.api_key || mp_origin_changed)
    {
        live.moviepilot.api_key = std::mem::take(&mut raw_incoming.moviepilot.api_key);
    } else if mp_origin_changed {
        live.moviepilot.api_key.clear();
    }
    live.moviepilot.clear_api_key = false;
    merge_field(
        &mut live.moviepilot.movie_rename_format,
        std::mem::take(&mut prepared.moviepilot.movie_rename_format),
        &existing.moviepilot.movie_rename_format,
    );
    merge_field(
        &mut live.moviepilot.tv_rename_format,
        std::mem::take(&mut prepared.moviepilot.tv_rename_format),
        &existing.moviepilot.tv_rename_format,
    );
    merge_field(
        &mut live.moviepilot.enable_recognize_fallback,
        prepared.moviepilot.enable_recognize_fallback,
        &existing.moviepilot.enable_recognize_fallback,
    );
    merge_field(
        &mut live.moviepilot.timeout_seconds,
        prepared.moviepilot.timeout_seconds,
        &existing.moviepilot.timeout_seconds,
    );

    if prepared.outbound_webhooks != existing.outbound_webhooks
        || raw_incoming
            .outbound_webhooks
            .iter()
            .any(|w| w.clear_secret)
    {
        let mut next = std::mem::take(&mut raw_incoming.outbound_webhooks);
        preserve_outbound_webhook_secrets(&mut next, &live.outbound_webhooks);
        live.outbound_webhooks = next;
    }
}

fn merge_strm_defaults_and_update_diff(
    live: &mut AppConfig,
    prep_strm_defaults: StrmDefaultsConfig,
    prep_update: UpdateConfig,
    existing: &AppConfig,
    raw_update: &UpdateConfig,
) {
    merge_field(
        &mut live.strm_defaults.default_strm_output_root,
        prep_strm_defaults.default_strm_output_root,
        &existing.strm_defaults.default_strm_output_root,
    );
    merge_field(
        &mut live.strm_defaults.default_strm_mode,
        prep_strm_defaults.default_strm_mode,
        &existing.strm_defaults.default_strm_mode,
    );
    merge_field(
        &mut live.strm_defaults.default_cloud_link_type,
        prep_strm_defaults.default_cloud_link_type,
        &existing.strm_defaults.default_cloud_link_type,
    );
    merge_field(
        &mut live.strm_defaults.default_cloud_base_url,
        prep_strm_defaults.default_cloud_base_url,
        &existing.strm_defaults.default_cloud_base_url,
    );
    merge_field(
        &mut live.strm_defaults.default_cloud_url_suffix,
        prep_strm_defaults.default_cloud_url_suffix,
        &existing.strm_defaults.default_cloud_url_suffix,
    );
    merge_field(
        &mut live.strm_defaults.default_strm_exts,
        prep_strm_defaults.default_strm_exts,
        &existing.strm_defaults.default_strm_exts,
    );
    merge_field(
        &mut live.strm_defaults.default_meta_exts,
        prep_strm_defaults.default_meta_exts,
        &existing.strm_defaults.default_meta_exts,
    );
    merge_field(
        &mut live.strm_defaults.default_upload_whitelist,
        prep_strm_defaults.default_upload_whitelist,
        &existing.strm_defaults.default_upload_whitelist,
    );
    merge_field(
        &mut live.strm_defaults.default_exclude_keywords,
        prep_strm_defaults.default_exclude_keywords,
        &existing.strm_defaults.default_exclude_keywords,
    );
    merge_field(
        &mut live.strm_defaults.default_min_video_size_mb,
        prep_strm_defaults.default_min_video_size_mb,
        &existing.strm_defaults.default_min_video_size_mb,
    );
    merge_field(
        &mut live.strm_defaults.default_max_meta_size_mb,
        prep_strm_defaults.default_max_meta_size_mb,
        &existing.strm_defaults.default_max_meta_size_mb,
    );
    merge_field(
        &mut live.strm_defaults.default_oversized_meta_approval_enabled,
        prep_strm_defaults.default_oversized_meta_approval_enabled,
        &existing
            .strm_defaults
            .default_oversized_meta_approval_enabled,
    );
    merge_field(
        &mut live.strm_defaults.default_circuit_breaker_enabled,
        prep_strm_defaults.default_circuit_breaker_enabled,
        &existing.strm_defaults.default_circuit_breaker_enabled,
    );

    let prev_live_wt_url = live.update.watchtower_url.clone();
    let wt_url_changed = prep_update.watchtower_url != existing.update.watchtower_url;
    merge_field(
        &mut live.update.channel,
        prep_update.channel,
        &existing.update.channel,
    );
    merge_field(
        &mut live.update.auto_check_enabled,
        prep_update.auto_check_enabled,
        &existing.update.auto_check_enabled,
    );
    merge_field(
        &mut live.update.check_interval_hours,
        prep_update.check_interval_hours,
        &existing.update.check_interval_hours,
    );
    merge_field(
        &mut live.update.auto_update_enabled,
        prep_update.auto_update_enabled,
        &existing.update.auto_update_enabled,
    );
    merge_field(
        &mut live.update.notify_on_new_version,
        prep_update.notify_on_new_version,
        &existing.update.notify_on_new_version,
    );
    if wt_url_changed {
        live.update.watchtower_url = prep_update.watchtower_url;
    }
    let wt_origin_changed =
        wt_url_changed && !target_origin_matches(&live.update.watchtower_url, &prev_live_wt_url);
    if raw_update.clear_watchtower_token {
        live.update.watchtower_token.clear();
    } else if !raw_update.watchtower_token.trim().is_empty()
        && (prep_update.watchtower_token != existing.update.watchtower_token || wt_origin_changed)
    {
        live.update.watchtower_token = raw_update.watchtower_token.clone();
    } else if wt_origin_changed {
        live.update.watchtower_token.clear();
    }
    live.update.clear_watchtower_token = false;
}

pub(super) fn merge_config_diff(
    live: &mut AppConfig,
    mut prepared: AppConfig,
    existing: &AppConfig,
    mut raw_incoming: AppConfig,
    hashed_new_password: Option<String>,
) -> bool {
    let auth_changed = merge_auth_diff(
        &mut live.auth,
        std::mem::take(&mut prepared.auth),
        &existing.auth,
        std::mem::take(&mut raw_incoming.auth.api_token),
        hashed_new_password,
    );
    merge_server_diff(
        &mut live.server,
        std::mem::take(&mut prepared.server),
        &existing.server,
        &raw_incoming.server,
    );
    merge_google_and_logging_diff(
        live,
        std::mem::take(&mut prepared.google),
        std::mem::take(&mut prepared.logging),
        existing,
        &raw_incoming.google,
    );
    merge_field(
        &mut live.mount_checks,
        std::mem::take(&mut prepared.mount_checks),
        &existing.mount_checks,
    );
    merge_telegram_diff(
        &mut live.telegram,
        std::mem::take(&mut prepared.telegram),
        &existing.telegram,
        &raw_incoming.telegram,
    );
    merge_wechat_and_custom_notify_diff(
        live,
        std::mem::take(&mut prepared.wechat),
        std::mem::take(&mut prepared.custom_notify),
        existing,
        &raw_incoming.wechat,
        std::mem::take(&mut raw_incoming.custom_notify),
    );
    merge_integrations_and_webhooks_diff(live, &mut prepared, existing, &mut raw_incoming);
    merge_strm_defaults_and_update_diff(
        live,
        std::mem::take(&mut prepared.strm_defaults),
        std::mem::take(&mut prepared.update),
        existing,
        &raw_incoming.update,
    );
    auth_changed
}
