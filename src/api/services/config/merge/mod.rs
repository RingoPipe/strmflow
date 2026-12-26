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
