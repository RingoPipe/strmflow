#![warn(clippy::too_many_lines)]

mod approvals;
mod crud;
mod runs;
mod validation;

use super::{err_resp, ApiState};
use axum::{
    http::StatusCode,
    routing::{delete, get, post, put},
    Json, Router,
};

pub(super) fn task_internal_err(
    e: impl std::fmt::Display,
) -> (StatusCode, Json<serde_json::Value>) {
    tracing::error!(error = %e, "Task API internal error");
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

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route("/tasks", get(crud::list_tasks).post(crud::create_task))
        .route(
            "/tasks/:id",
            put(crud::update_task).delete(crud::delete_task),
        )
        .route("/tasks/:id/run", post(runs::run_task_now))
        .route("/tasks/:id/run/start", post(runs::start_task_run))
        .route("/tasks/runs/:job_id", get(runs::get_task_run_status))
        .route("/approvals", get(approvals::list_approvals))
        .route("/approvals/:id/approve", post(approvals::approve_batch))
        .route(
            "/approvals/:id/approve/start",
            post(approvals::start_approve_batch),
        )
        .route("/approvals/:id", delete(approvals::reject_batch))
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "../tests/tasks.rs"]
mod tests;

#[cfg(test)]
mod edge_case_tests;
