#![warn(clippy::too_many_lines)]

mod approvals;
mod crud;
mod runs;
mod validation;

use super::ApiState;
use axum::{
    routing::{delete, get, post, put},
    Router,
};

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
