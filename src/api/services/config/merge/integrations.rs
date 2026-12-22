use super::super::secrets::{
    preserve_alist_target_secrets, preserve_emby_server_secrets, preserve_outbound_webhook_secrets,
    preserve_rclone_target_secrets,
};
use super::merge_field;
use crate::api::config::target_origin_matches;
use crate::models::AppConfig;
use uuid::Uuid;

pub(super) fn merge_integrations_and_webhooks_diff(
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
