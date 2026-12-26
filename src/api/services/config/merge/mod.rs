mod core;
mod integrations;
mod notifications;
mod strm_update;

use crate::models::AppConfig;

fn merge_field<T: PartialEq>(live: &mut T, candidate: T, snapshot: &T) {
    if &candidate != snapshot {
        *live = candidate;
    }
}

pub(super) fn merge_config_diff(
    live: &mut AppConfig,
    mut prepared: AppConfig,
    existing: &AppConfig,
    mut raw_incoming: AppConfig,
    hashed_new_password: Option<String>,
) -> bool {
    let auth_changed = core::merge_auth_diff(
        &mut live.auth,
        std::mem::take(&mut prepared.auth),
        &existing.auth,
        std::mem::take(&mut raw_incoming.auth.api_token),
        hashed_new_password,
    );
    core::merge_server_diff(
        &mut live.server,
        std::mem::take(&mut prepared.server),
        &existing.server,
        &raw_incoming.server,
    );
    core::merge_google_and_logging_diff(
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
    notifications::merge_telegram_diff(
        &mut live.telegram,
        std::mem::take(&mut prepared.telegram),
        &existing.telegram,
        &raw_incoming.telegram,
    );
    notifications::merge_wechat_and_custom_notify_diff(
        live,
        std::mem::take(&mut prepared.wechat),
        std::mem::take(&mut prepared.custom_notify),
        existing,
        &raw_incoming.wechat,
        std::mem::take(&mut raw_incoming.custom_notify),
    );
    integrations::merge_integrations_and_webhooks_diff(
        live,
        &mut prepared,
        existing,
        &mut raw_incoming,
    );
    strm_update::merge_strm_defaults_and_update_diff(
        live,
        std::mem::take(&mut prepared.strm_defaults),
        std::mem::take(&mut prepared.update),
        existing,
        &raw_incoming.strm_defaults,
        &raw_incoming.update,
    );
    merge_field(
        &mut live.health_monitor,
        std::mem::take(&mut prepared.health_monitor),
        &existing.health_monitor,
    );
    auth_changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::services::config::secrets::prepare_preserved_config_secrets;

    #[test]
    fn merge_config_diff_preserves_concurrent_live_updates_and_clears_secrets_on_origin_change() {
        let mut existing = AppConfig::default();
        existing.auth.api_token = "tok-1".into();
        existing.logging.log_level = "info".into();
        existing.telegram.api_base_url = "https://api.telegram.org".into();
        existing.telegram.bot_token = "tg-secret".into();
        existing.wechat.proxy_url = "https://wc.example.com".into();
        existing.wechat.appsecret = "wc-appsecret".into();
        existing.wechat.bot_webhook_key = "wc-botkey".into();
        existing.moviepilot.host = "https://mp.example.com".into();
        existing.moviepilot.api_key = "mp-secret".into();
        existing.update.watchtower_url = "https://wt.example.com".into();
        existing.update.watchtower_token = "wt-secret".into();

        // Simulate a concurrent writer changing log_level on live while a stale client saves other fields.
        let mut live = existing.clone();
        live.logging.log_level = "debug".into();

        let mut incoming = existing.clone();
        incoming.server.debounce_seconds = 12;
        incoming.telegram.api_base_url = "https://other-tg.example.net".into();
        incoming.telegram.bot_token.clear();
        incoming.wechat.proxy_url = "https://other-wc.example.net".into();
        incoming.wechat.appsecret.clear();
        incoming.wechat.bot_webhook_key.clear();
        incoming.moviepilot.host = "https://other-mp.example.net".into();
        incoming.moviepilot.api_key.clear();
        incoming.update.watchtower_url = "https://other-wt.example.net".into();
        incoming.update.watchtower_token.clear();

        let raw_incoming = incoming.clone();
        let prepared = prepare_preserved_config_secrets(incoming, &existing, true);

        let auth_changed =
            merge_config_diff(&mut live, prepared.config, &existing, raw_incoming, None);
        assert!(!auth_changed);
        assert_eq!(live.logging.log_level, "debug");
        assert_eq!(live.server.debounce_seconds, 12);
        assert!(live.telegram.bot_token.is_empty());
        assert!(live.wechat.appsecret.is_empty());
        assert!(live.wechat.bot_webhook_key.is_empty());
        assert!(live.moviepilot.api_key.is_empty());
        assert!(live.update.watchtower_token.is_empty());
    }

    #[test]
    fn merge_config_diff_rotates_auth_token_when_password_changes_and_reports_auth_changed() {
        let mut existing = AppConfig::default();
        existing.auth.enabled = true;
        existing.auth.username = "admin".into();
        existing.auth.password = "old-hash".into();
        existing.auth.api_token = "tok-old".into();

        let mut live = existing.clone();
        let mut incoming = existing.clone();
        incoming.auth.password = "new-plain".into();
        incoming.auth.api_token = "tok-old".into();

        let raw_incoming = incoming.clone();
        let prepared = prepare_preserved_config_secrets(incoming, &existing, true);
        let auth_changed = merge_config_diff(
            &mut live,
            prepared.config,
            &existing,
            raw_incoming,
            Some("new-hash".into()),
        );
        assert!(auth_changed);
        assert_eq!(live.auth.password, "new-hash");
        assert_ne!(live.auth.api_token, "tok-old");
        assert!(!live.auth.api_token.is_empty());
    }

    #[test]
    fn merge_config_diff_preserves_live_proxy_credentials_and_allows_explicit_clear() {
        let mut existing = AppConfig::default();
        existing.telegram.api_base_url = "https://old-tg.example.com".into();
        existing.telegram.bot_token = "tg-secret".into();
        existing.wechat.proxy_url = "https://old-wc.example.com".into();
        existing.wechat.appsecret = "wc-appsecret".into();
        existing.wechat.bot_webhook_key = "wc-botkey".into();

        // Concurrent writer updated live URLs with embedded credentials.
        let mut live = existing.clone();
        live.telegram.api_base_url = "https://tguser:tgpass@tg.example.com".into();
        live.wechat.proxy_url = "https://wcuser:wcpass@wc.example.com:8443".into();

        let mut incoming = existing.clone();
        incoming.telegram.api_base_url = "https://tg.example.com".into();
        incoming.telegram.bot_token.clear();
        incoming.wechat.proxy_url = "https://wc.example.com:8443".into();
        incoming.wechat.appsecret.clear();
        incoming.wechat.bot_webhook_key.clear();

        let raw_incoming = incoming.clone();
        let prepared = prepare_preserved_config_secrets(incoming, &existing, true);
        let auth_changed =
            merge_config_diff(&mut live, prepared.config, &existing, raw_incoming, None);
        assert!(!auth_changed);
        assert_eq!(
            live.telegram.api_base_url,
            "https://tguser:tgpass@tg.example.com"
        );
        assert_eq!(live.telegram.bot_token, "tg-secret");
        assert_eq!(
            live.wechat.proxy_url,
            "https://wcuser:wcpass@wc.example.com:8443"
        );
        assert_eq!(live.wechat.appsecret, "wc-appsecret");
        assert_eq!(live.wechat.bot_webhook_key, "wc-botkey");

        // Explicit clear empties both URLs when snapshot was non-empty.
        let snapshot = live.clone();
        let mut clearing = snapshot.clone();
        clearing.telegram.api_base_url.clear();
        clearing.wechat.proxy_url.clear();
        let raw_clearing = clearing.clone();
        let prepared_clear = prepare_preserved_config_secrets(clearing, &snapshot, true);
        merge_config_diff(
            &mut live,
            prepared_clear.config,
            &snapshot,
            raw_clearing,
            None,
        );
        assert!(live.telegram.api_base_url.is_empty());
        assert!(live.wechat.proxy_url.is_empty());
    }
}
