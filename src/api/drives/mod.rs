#![warn(clippy::too_many_lines)]

mod crud;
mod dedupe;
mod import;
mod sync;
mod watch;
mod webhook;

use super::{err_resp, fm_err, ApiState};
use axum::{
    extract::DefaultBodyLimit,
    http::StatusCode,
    routing::{get, post, put},
    Json, Router,
};

pub(super) const MAX_DRIVE_ID_CHARS: usize = 256;
pub(super) const MAX_DRIVE_NAME_CHARS: usize = 256;
pub(super) const MAX_DRIVE_REMARK_CHARS: usize = 1000;
pub(super) const MAX_DRIVE_IDENTIFIER_CHARS: usize = 128;
pub(super) const MAX_NODE_ID_CHARS: usize = 256;
pub(super) const MAX_PATH_PREFIX_CHARS: usize = 1024;
pub(super) const MAX_IMPORT_PATH_CHARS: usize = 4096;
pub(super) const MAX_PROVIDER_CONFIG_JSON_BYTES: usize = 64 * 1024;
pub(super) const MAX_PULL_CONCURRENCY: usize = 512;
pub(super) const MAX_DEDUPE_CONCURRENCY: usize = 64;
pub(super) const MAX_GD_WEBHOOK_BODY_BYTES: usize = 16 * 1024;

pub(super) fn drive_internal_err(
    e: impl std::fmt::Display,
) -> (StatusCode, Json<serde_json::Value>) {
    tracing::error!(error = %e, "Drive API internal error");
    err_resp(
        StatusCode::INTERNAL_SERVER_ERROR,
        "内部服务错误，请查看服务端日志",
    )
}

pub(super) fn looks_like_internal_err_msg(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("sqlite")
        || lower.contains("rusqlite")
        || lower.contains("database is locked")
        || lower.contains("sql logic error")
        || lower.contains("no such table")
        || lower.contains("no such column")
        || lower.contains("private_key")
        || lower.contains("client_secret")
        || lower.contains("refresh_token")
        || lower.contains("access_token")
        || lower.contains("bearer ")
}

pub(super) fn drive_action_err(e: impl std::fmt::Display) -> (StatusCode, Json<serde_json::Value>) {
    let msg = e.to_string();
    if msg.contains("服务正在关闭") {
        err_resp(StatusCode::SERVICE_UNAVAILABLE, msg)
    } else if crate::filemanager::is_access_denied_error(&msg) {
        fm_err(msg)
    } else if looks_like_internal_err_msg(&msg) {
        drive_internal_err(msg)
    } else {
        err_resp(StatusCode::BAD_REQUEST, msg)
    }
}

pub(super) fn validate_drive_id(raw: &str) -> Result<&str, (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "网盘 ID 不能为空"));
    }
    if trimmed.chars().count() > MAX_DRIVE_ID_CHARS
        || trimmed.chars().any(char::is_control)
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(err_resp(StatusCode::BAD_REQUEST, "网盘 ID 格式无效"));
    }
    Ok(trimmed)
}

pub(super) fn validate_optional_identifier<'a>(
    raw: &'a str,
    max_chars: usize,
    label: &str,
) -> Result<&'a str, (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(trimmed);
    }
    if trimmed.chars().count() > max_chars
        || trimmed.chars().any(char::is_control)
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("{label}格式无效"),
        ));
    }
    Ok(trimmed)
}

pub(super) fn validate_drive_text<'a>(
    raw: &'a str,
    max_chars: usize,
    reject_newlines: bool,
    label: &str,
) -> Result<&'a str, (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > max_chars {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("{label}长度不能超过 {max_chars} 个字符"),
        ));
    }
    let has_disallowed_control = trimmed.chars().any(|c| {
        if reject_newlines {
            c.is_control()
        } else {
            c.is_control() && c != '\n' && c != '\r' && c != '\t'
        }
    });
    if has_disallowed_control {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("{label}包含非法控制字符"),
        ));
    }
    Ok(trimmed)
}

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
    Router::new()
        .route("/gd-webhook", post(webhook::handle_gd_webhook))
        .layer(DefaultBodyLimit::max(MAX_GD_WEBHOOK_BODY_BYTES))
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "../tests/drives.rs"]
mod tests;

#[cfg(test)]
mod import_concurrency_tests;

#[cfg(test)]
mod edge_case_tests;
