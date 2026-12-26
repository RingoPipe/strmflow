#![warn(clippy::too_many_lines)]

mod emby;
mod emby_meta;
mod emby_path;
mod emby_webhook;
mod moviepilot;
mod notify;
mod probes;
mod webhooks;

use super::ApiState;
use axum::{routing::post, Router};

#[cfg(test)]
use super::services::webhooks::{is_emby_delete_excluded_with_case, verify_emby_webhook_secret};
#[cfg(test)]
use crate::models::*;
#[cfg(test)]
use axum::body::to_bytes;
#[cfg(test)]
use emby_webhook::{collect_canonical_strm_roots, resolve_confined_strm_path};
#[cfg(test)]
use probes::action_rclone_full_refresh;

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route("/emby/test", post(emby::test_emby_connection))
        .route("/emby/:id/audit", post(emby::emby_library_audit))
        .route("/emby/force-refresh", post(emby::emby_force_refresh))
        .route(
            "/emby/force-refresh/inspect",
            post(emby::emby_force_refresh_inspect),
        )
        .route(
            "/moviepilot/test",
            post(moviepilot::test_moviepilot_connection),
        )
        .route(
            "/moviepilot/sync-templates",
            post(moviepilot::sync_moviepilot_templates),
        )
        .route(
            "/moviepilot/test-parse",
            post(moviepilot::test_moviepilot_parse),
        )
        .route("/test/rclone", post(probes::test_rclone_target))
        .route(
            "/actions/rclone-full-refresh",
            post(probes::action_rclone_full_refresh),
        )
        .route(
            "/actions/sync-all-incremental",
            post(probes::action_sync_all_incremental),
        )
        .route("/test/alist", post(probes::test_alist_target))
        .route("/test/mount-check", post(probes::test_mount_rule))
        .route("/test/notify", post(notify::test_message_notify))
        .route(
            "/telegram/template/validate",
            post(notify::validate_telegram_template),
        )
        .route(
            "/telegram/template/transpile",
            post(notify::transpile_telegram_template),
        )
        .route(
            "/telegram/template/test",
            post(notify::test_telegram_template),
        )
        .route(
            "/test/outbound-webhook",
            post(webhooks::test_outbound_webhook),
        )
        .route("/test/regex-preview", post(webhooks::preview_regex_rules))
}

pub(super) fn public_router() -> Router<ApiState> {
    Router::new()
        .route(
            "/api/webhook/emby",
            post(emby_webhook::handle_emby_inbound_webhook),
        )
        .route(
            "/api/webhook/jellyfin",
            post(emby_webhook::handle_emby_inbound_webhook),
        )
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod manual_refresh_path_tests;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "../tests/integrations/mod.rs"]
mod tests;
