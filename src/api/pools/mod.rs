#![warn(clippy::too_many_lines)]

mod crud;
mod probe;
mod sa;

use super::{err_resp, ApiState};
use axum::{
    http::StatusCode,
    routing::{get, post, put},
    Json, Router,
};

pub(super) const MAX_POOL_ID_CHARS: usize = 128;
pub(super) const MAX_POOL_NAME_CHARS: usize = 128;
pub(super) const MAX_POOL_DESCRIPTION_CHARS: usize = 1000;
pub(super) const MAX_POOL_ACCOUNT_IDS: usize = 2000;
pub(super) const MAX_POOL_CONCURRENCY: usize = 16;
pub(super) const MAX_POOL_DRIVE_ID_CHARS: usize = 256;

pub(super) fn pool_internal_err(
    e: impl std::fmt::Display,
) -> (StatusCode, Json<serde_json::Value>) {
    tracing::error!(error = %e, "Account pool API internal error");
    err_resp(
        StatusCode::INTERNAL_SERVER_ERROR,
        "内部服务错误，请查看服务端日志",
    )
}

pub(super) fn validate_pool_id(raw: &str) -> Result<&str, (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "号池 ID 不能为空"));
    }
    if trimmed.chars().count() > MAX_POOL_ID_CHARS
        || trimmed.chars().any(char::is_control)
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(err_resp(StatusCode::BAD_REQUEST, "号池 ID 格式无效"));
    }
    Ok(trimmed)
}

pub(super) fn validate_pool_identifier<'a>(
    raw: &'a str,
    max_chars: usize,
    label: &str,
) -> Result<&'a str, (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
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

pub(super) fn validate_pool_text<'a>(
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

#[cfg(test)]
use crate::models::*;
#[cfg(test)]
use probe::POOL_ACCOUNT_TEST_CONCURRENCY;

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route("/pools", get(crud::list_pools).post(crud::upsert_pool))
        .route(
            "/pools/:id",
            put(crud::upsert_pool_by_id).delete(crud::delete_pool),
        )
        .route("/pools/:id/reset-health", post(probe::reset_pool_health))
        .route("/pools/:id/test", post(probe::test_pool_accounts))
        .route(
            "/pools/:id/probe-roles",
            post(probe::probe_pool_drive_roles),
        )
        .route("/pools/:id/sa-emails", get(sa::get_pool_sa_emails))
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "../tests/pools.rs"]
mod tests;
