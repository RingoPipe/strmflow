mod auth;
mod integrations;
mod targets;

#[cfg(test)]
use crate::models::hash_password;
use crate::models::AppConfig;

pub(super) use targets::{
    preserve_alist_target_secrets, preserve_emby_server_secrets, preserve_outbound_webhook_secrets,
    preserve_rclone_target_secrets,
};

pub(super) struct PreparedConfigSecrets {
    pub(super) config: AppConfig,
    pub(super) pending_plaintext_password: Option<String>,
}

pub(super) fn prepare_preserved_config_secrets(
    mut incoming: AppConfig,
    existing: &AppConfig,
    preserve_oauth_draft: bool,
) -> PreparedConfigSecrets {
    let pending_plaintext_password =
        auth::prepare_auth_secrets(&mut incoming, existing, preserve_oauth_draft);
    integrations::prepare_notification_and_integration_secrets(&mut incoming, existing);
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
