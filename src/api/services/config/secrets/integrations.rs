use crate::api::config::{
    merge_preserved_headers, merge_preserved_proxy_url, target_origin_matches,
    telegram_origin_matches, wechat_origin_matches,
};
use crate::models::AppConfig;
use uuid::Uuid;

pub(super) fn prepare_notification_and_integration_secrets(
    incoming: &mut AppConfig,
    existing: &AppConfig,
) {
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
