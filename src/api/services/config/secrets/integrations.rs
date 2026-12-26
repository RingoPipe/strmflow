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
    incoming.telegram.api_base_url = merge_preserved_proxy_url(
        &incoming.telegram.api_base_url,
        &existing.telegram.api_base_url,
    );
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
    incoming.wechat.proxy_url =
        merge_preserved_proxy_url(&incoming.wechat.proxy_url, &existing.wechat.proxy_url);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepare_notification_and_integration_secrets_handles_origin_guards_clears_and_clamps() {
        let mut existing = AppConfig::default();
        existing.server.gd_webhook_secret = "gd-sec".into();
        existing.server.metrics_token = "metrics-tok".into();
        existing.emby_webhook.callback_secret = "emby-sec".into();
        existing.moviepilot.host = "https://mp.example.com".into();
        existing.moviepilot.api_key = "mp-key".into();
        existing.telegram.api_base_url = "https://api.telegram.org".into();
        existing.telegram.bot_token = "tg-bot".into();
        existing.telegram.tmdb_api_key = "tg-tmdb".into();
        existing.strm_defaults.tmdb_api_key = "strm-tmdb".into();
        existing.wechat.proxy_url = "https://wc.example.com".into();
        existing.wechat.appsecret = "wc-sec".into();
        existing.wechat.bot_webhook_key = "wc-bot".into();
        existing.update.watchtower_url = "https://wt.example.com".into();
        existing.update.watchtower_token = "wt-tok".into();

        // Same-origin empty secrets are preserved; channel & interval are normalized/clamped.
        let mut same_origin = AppConfig::default();
        same_origin.server.gd_webhook_secret.clear();
        same_origin.emby_webhook.callback_secret.clear();
        same_origin.moviepilot.host = "https://mp.example.com/api".into();
        same_origin.telegram.api_base_url = "https://api.telegram.org".into();
        same_origin.wechat.proxy_url = "https://wc.example.com/proxy".into();
        same_origin.update.watchtower_url = "https://wt.example.com/v1".into();
        same_origin.update.channel = "  DEV ".into();
        same_origin.update.check_interval_hours = 999;

        prepare_notification_and_integration_secrets(&mut same_origin, &existing);
        assert_eq!(same_origin.server.gd_webhook_secret, "gd-sec");
        assert_eq!(same_origin.server.metrics_token, "metrics-tok");
        assert_eq!(same_origin.emby_webhook.callback_secret, "emby-sec");
        assert_eq!(same_origin.moviepilot.api_key, "mp-key");
        assert_eq!(same_origin.telegram.bot_token, "tg-bot");
        assert_eq!(same_origin.telegram.tmdb_api_key, "tg-tmdb");
        assert_eq!(same_origin.strm_defaults.tmdb_api_key, "strm-tmdb");
        assert_eq!(same_origin.wechat.appsecret, "wc-sec");
        assert_eq!(same_origin.wechat.bot_webhook_key, "wc-bot");
        assert_eq!(same_origin.update.watchtower_token, "wt-tok");
        assert_eq!(same_origin.update.channel, "dev");
        assert_eq!(same_origin.update.check_interval_hours, 168);

        // Cross-origin changes drop secrets and explicit clear_* flags wipe secrets and reset.
        let mut cross_origin = AppConfig::default();
        cross_origin.moviepilot.host = "https://evil.example.net".into();
        cross_origin.moviepilot.clear_api_key = true;
        cross_origin.telegram.api_base_url = "https://evil-tg.example.net".into();
        cross_origin.telegram.clear_tmdb_api_key = true;
        cross_origin.strm_defaults.clear_tmdb_api_key = true;
        cross_origin.wechat.proxy_url = "https://evil-wc.example.net".into();
        cross_origin.update.watchtower_url = "https://wt.example.com".into();
        cross_origin.update.clear_watchtower_token = true;
        cross_origin.update.channel = "nightly".into();
        cross_origin.update.check_interval_hours = 0;

        prepare_notification_and_integration_secrets(&mut cross_origin, &existing);
        assert!(cross_origin.moviepilot.api_key.is_empty());
        assert!(!cross_origin.moviepilot.clear_api_key);
        assert!(cross_origin.telegram.bot_token.is_empty());
        assert!(cross_origin.telegram.tmdb_api_key.is_empty());
        assert!(!cross_origin.telegram.clear_tmdb_api_key);
        assert!(cross_origin.strm_defaults.tmdb_api_key.is_empty());
        assert!(!cross_origin.strm_defaults.clear_tmdb_api_key);
        assert!(cross_origin.wechat.appsecret.is_empty());
        assert!(cross_origin.wechat.bot_webhook_key.is_empty());
        assert!(cross_origin.update.watchtower_token.is_empty());
        assert!(!cross_origin.update.clear_watchtower_token);
        assert_eq!(cross_origin.update.channel, "auto");
        assert_eq!(cross_origin.update.check_interval_hours, 1);
    }

    #[test]
    fn prepare_notification_and_integration_secrets_preserves_and_clears_proxy_url_credentials() {
        let mut existing = AppConfig::default();
        existing.telegram.api_base_url = "https://tguser:tgpass@tg.example.com".into();
        existing.telegram.bot_token = "tg-bot".into();
        existing.wechat.proxy_url = "https://wcuser:wcpass@wc.example.com:8443".into();
        existing.wechat.appsecret = "wc-sec".into();
        existing.wechat.bot_webhook_key = "wc-bot".into();

        let mut redacted = AppConfig::default();
        redacted.telegram.api_base_url = "https://tg.example.com".into();
        redacted.wechat.proxy_url = "https://wc.example.com:8443".into();

        prepare_notification_and_integration_secrets(&mut redacted, &existing);
        assert_eq!(
            redacted.telegram.api_base_url,
            "https://tguser:tgpass@tg.example.com"
        );
        assert_eq!(redacted.telegram.bot_token, "tg-bot");
        assert_eq!(
            redacted.wechat.proxy_url,
            "https://wcuser:wcpass@wc.example.com:8443"
        );
        assert_eq!(redacted.wechat.appsecret, "wc-sec");
        assert_eq!(redacted.wechat.bot_webhook_key, "wc-bot");

        let mut cleared = AppConfig::default();
        cleared.telegram.api_base_url.clear();
        cleared.wechat.proxy_url.clear();
        prepare_notification_and_integration_secrets(&mut cleared, &existing);
        assert!(cleared.telegram.api_base_url.is_empty());
        assert!(cleared.wechat.proxy_url.is_empty());
    }
}
