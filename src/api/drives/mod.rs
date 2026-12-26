#![warn(clippy::too_many_lines)]

mod crud;
mod dedupe;
mod import;
mod sync;
mod watch;
mod webhook;

use super::ApiState;
use axum::{
    routing::{get, post, put},
    Router,
};

pub(super) use watch::stop_cleared_watch_targets;
pub(super) use webhook::{
    clamp_log_field, handle_gd_webhook, DebounceWorkerGuard, WEBHOOK_LOG_CHANNEL_ID_MAX_CHARS,
};
pub use webhook::{
    DriveDebounceState, WebhookGraceState, WEBHOOK_AUTH_REJECT_LOG_INTERVAL,
    WEBHOOK_CONFIG_GRACE_WINDOW,
};

#[cfg(test)]
use super::services::drives::{resolve_confined_sqlite_import_path, sqlite_sidecar_path};
#[cfg(test)]
use crate::models::*;
#[cfg(test)]
use std::path::Path;

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route("/drives", get(crud::list_drives).post(crud::upsert_drive))
        .route("/drives/test-source", post(crud::test_drive_source))
        .route(
            "/drives/import-bench-db",
            post(import::import_existing_sqlite_tree),
        )
        .route(
            "/drives/:id",
            put(crud::update_drive_remark).delete(crud::delete_drive),
        )
        .route("/drives/:id/pull-tree", post(sync::trigger_pull_tree))
        .route("/drives/:id/recalibrate", post(sync::recalibrate_drive))
        .route(
            "/drives/:id/incremental",
            post(sync::trigger_drive_incremental),
        )
        .route(
            "/drives/:id/watch",
            post(watch::register_drive_watch).delete(watch::stop_drive_watch),
        )
        .route("/drives/:id/browse", get(sync::browse_drive_tree))
        .route(
            "/drives/:id/duplicates",
            get(dedupe::inspect_drive_duplicates),
        )
        .route("/drives/:id/dedupe", post(dedupe::run_drive_dedupe))
        .route("/drives/:id/dedupe/start", post(dedupe::start_drive_dedupe))
}

pub(super) fn public_router() -> Router<ApiState> {
    Router::new().route("/gd-webhook", post(webhook::handle_gd_webhook))
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "../tests/drives.rs"]
mod tests;

#[cfg(test)]
mod import_concurrency_tests;

#[cfg(test)]
mod edge_case_tests;
