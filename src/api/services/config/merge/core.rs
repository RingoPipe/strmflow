use super::merge_field;
use crate::api::config::merge_preserved_proxy_url;
use crate::models::{AppConfig, AuthConfig, GoogleGlobalConfig, LoggingConfig, ServerConfig};
use uuid::Uuid;

pub(super) fn merge_auth_diff(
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

pub(super) fn merge_server_diff(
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

pub(super) fn merge_google_and_logging_diff(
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
