use crate::api::config::{
    merge_oauth_draft_secrets, merge_preserved_headers, merge_preserved_proxy_url,
    target_origin_matches, telegram_origin_matches, wechat_origin_matches,
};
use crate::models::*;
use uuid::Uuid;

pub(super) struct PreparedConfigSecrets {
    pub(super) config: AppConfig,
    pub(super) pending_plaintext_password: Option<String>,
}

fn prepare_auth_secrets(
    incoming: &mut AppConfig,
    existing: &AppConfig,
    preserve_oauth_draft: bool,
) -> Option<String> {
    incoming.auth.username = incoming.auth.username.trim().to_string();
    let auth_enabled_transition = !existing.auth.enabled && incoming.auth.enabled;
    let username_changed = incoming.auth.username != existing.auth.username;
    let (password_changed, pending_plaintext_password) = if incoming.auth.password.trim().is_empty()
    {
        incoming.auth.password = existing.auth.password.clone();
        (false, None)
    } else if is_password_hashed(&incoming.auth.password)
        && incoming.auth.password == existing.auth.password
    {
        (false, None)
    } else {
        let raw_password = std::mem::take(&mut incoming.auth.password);
        (true, Some(raw_password))
    };

    let should_rotate_token = auth_enabled_transition || username_changed || password_changed;
    if should_rotate_token {
        if incoming.auth.api_token.trim().is_empty()
            || incoming.auth.api_token == existing.auth.api_token
        {
            incoming.auth.api_token = Uuid::new_v4().to_string();
        }
    } else {
        if incoming.auth.api_token.trim().is_empty() {
            incoming.auth.api_token = existing.auth.api_token.clone();
        }
        if incoming.auth.api_token.trim().is_empty() {
            incoming.auth.api_token = Uuid::new_v4().to_string();
        }
    }

    let prev_draft = std::mem::take(&mut incoming.oauth_draft);
    incoming.oauth_draft = if preserve_oauth_draft {
        existing.oauth_draft.clone()
    } else {
        merge_oauth_draft_secrets(prev_draft, &existing.oauth_draft)
    };
    pending_plaintext_password
}

fn prepare_notification_and_integration_secrets(incoming: &mut AppConfig, existing: &AppConfig) {
    if incoming.server.gd_webhook_secret.trim().is_empty() {
        incoming.server.gd_webhook_secret = existing.server.gd_webhook_secret.clone();
    }
    if incoming.server.gd_webhook_secret.trim().is_empty() {
        incoming.server.gd_webhook_secret = Uuid::new_v4().simple().to_string();
    }
    incoming.google.proxy_url =
        merge_preserved_proxy_url(&incoming.google.proxy_url, &existing.google.proxy_url);
    if incoming.emby_webhook.callback_secret.trim().is_empty() {
        incoming.emby_webhook.callback_secret = existing.emby_webhook.callback_secret.clone();
    }
    if incoming.emby_webhook.callback_secret.trim().is_empty() {
        incoming.emby_webhook.callback_secret = Uuid::new_v4().simple().to_string();
    }
    if incoming.moviepilot.clear_api_key {
        incoming.moviepilot.api_key.clear();
    } else if incoming.moviepilot.api_key.trim().is_empty()
        && target_origin_matches(&incoming.moviepilot.host, &existing.moviepilot.host)
    {
        incoming.moviepilot.api_key = existing.moviepilot.api_key.clone();
    }
    incoming.moviepilot.clear_api_key = false;
    if incoming.server.metrics_token.trim().is_empty() {
        incoming.server.metrics_token = existing.server.metrics_token.clone();
    }
    if telegram_origin_matches(
        &incoming.telegram.api_base_url,
        &existing.telegram.api_base_url,
    ) && incoming.telegram.bot_token.trim().is_empty()
    {
        incoming.telegram.bot_token = existing.telegram.bot_token.clone();
    }
    if incoming.telegram.clear_tmdb_api_key {
        incoming.telegram.tmdb_api_key.clear();
    } else if incoming.telegram.tmdb_api_key.trim().is_empty() {
        incoming.telegram.tmdb_api_key = existing.telegram.tmdb_api_key.clone();
    }
    incoming.telegram.clear_tmdb_api_key = false;
    if incoming.strm_defaults.clear_tmdb_api_key {
        incoming.strm_defaults.tmdb_api_key.clear();
    } else if incoming.strm_defaults.tmdb_api_key.trim().is_empty() {
        incoming.strm_defaults.tmdb_api_key = existing.strm_defaults.tmdb_api_key.clone();
    }
    incoming.strm_defaults.clear_tmdb_api_key = false;
    if wechat_origin_matches(&incoming.wechat.proxy_url, &existing.wechat.proxy_url) {
        if incoming.wechat.appsecret.trim().is_empty() {
            incoming.wechat.appsecret = existing.wechat.appsecret.clone();
        }
        if incoming.wechat.bot_webhook_key.trim().is_empty() {
            incoming.wechat.bot_webhook_key = existing.wechat.bot_webhook_key.clone();
        }
    }
    if target_origin_matches(&incoming.custom_notify.url, &existing.custom_notify.url) {
        merge_preserved_headers(
            &mut incoming.custom_notify.headers,
            &existing.custom_notify.headers,
        );
    }
    if incoming.update.clear_watchtower_token {
        incoming.update.watchtower_token.clear();
    } else if incoming.update.watchtower_token.trim().is_empty()
        && target_origin_matches(
            &incoming.update.watchtower_url,
            &existing.update.watchtower_url,
        )
    {
        incoming.update.watchtower_token = existing.update.watchtower_token.clone();
    }
    incoming.update.clear_watchtower_token = false;
    incoming.update.channel = match incoming.update.channel.trim().to_ascii_lowercase().as_str() {
        "stable" => "stable".to_string(),
        "dev" => "dev".to_string(),
        _ => "auto".to_string(),
    };
    incoming.update.check_interval_hours = incoming.update.check_interval_hours.clamp(1, 168);
}

pub(super) fn preserve_emby_server_secrets(
    incoming: &mut [EmbyServerConfig],
    existing: &[EmbyServerConfig],
) {
    for srv in incoming {
        if srv.api_key.trim().is_empty() {
            if let Some(prev) = existing.iter().find(|e| e.id == srv.id) {
                if target_origin_matches(&srv.host, &prev.host) {
                    srv.api_key = prev.api_key.clone();
                }
            }
        }
    }
}

pub(super) fn preserve_rclone_target_secrets(
    incoming: &mut [RcloneTarget],
    existing: &[RcloneTarget],
) {
    for rc in incoming {
        if rc.clear_password {
            rc.password.clear();
        } else if rc.password.trim().is_empty() {
            if let Some(prev) = existing.iter().find(|e| e.id == rc.id) {
                if target_origin_matches(&rc.host, &prev.host) {
                    rc.password = prev.password.clone();
                }
            }
        }
        rc.clear_password = false;
    }
}

pub(super) fn preserve_alist_target_secrets(
    incoming: &mut [AlistTarget],
    existing: &[AlistTarget],
) {
    for al in incoming {
        if al.token.trim().is_empty() {
            if let Some(prev) = existing.iter().find(|e| e.id == al.id) {
                if target_origin_matches(&al.host, &prev.host) {
                    al.token = prev.token.clone();
                }
            }
        }
    }
}

pub(super) fn preserve_outbound_webhook_secrets(
    incoming: &mut [OutboundWebhookConfig],
    existing: &[OutboundWebhookConfig],
) {
    for wh in incoming {
        if wh.clear_secret {
            wh.secret.clear();
        }
        if let Some(prev) = existing.iter().find(|e| e.id == wh.id) {
            if target_origin_matches(&wh.url, &prev.url) {
                if !wh.clear_secret && wh.secret.trim().is_empty() {
                    wh.secret = prev.secret.clone();
                }
                merge_preserved_headers(&mut wh.headers, &prev.headers);
            }
        }
        wh.clear_secret = false;
    }
}

pub(super) fn prepare_preserved_config_secrets(
    mut incoming: AppConfig,
    existing: &AppConfig,
    preserve_oauth_draft: bool,
) -> PreparedConfigSecrets {
    let pending_plaintext_password =
        prepare_auth_secrets(&mut incoming, existing, preserve_oauth_draft);
    prepare_notification_and_integration_secrets(&mut incoming, existing);
    preserve_emby_server_secrets(&mut incoming.emby_servers, &existing.emby_servers);
    preserve_rclone_target_secrets(&mut incoming.rclone_targets, &existing.rclone_targets);
    preserve_alist_target_secrets(&mut incoming.alist_targets, &existing.alist_targets);
    preserve_outbound_webhook_secrets(&mut incoming.outbound_webhooks, &existing.outbound_webhooks);
    PreparedConfigSecrets {
        config: incoming,
        pending_plaintext_password,
    }
}

#[cfg(test)]
pub(in crate::api) fn merge_preserved_config_secrets(
    incoming: AppConfig,
    existing: &AppConfig,
) -> AppConfig {
    let mut prepared = prepare_preserved_config_secrets(incoming, existing, true);
    if let Some(raw_password) = prepared.pending_plaintext_password {
        prepared.config.auth.password = hash_password(&raw_password);
    }
    prepared.config
}
