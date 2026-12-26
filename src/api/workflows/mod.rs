#![warn(clippy::too_many_lines)]

mod dto;
mod handlers;
mod orchestration;

use super::ApiState;
use axum::{
    routing::{get, post, put},
    Router,
};

#[cfg(test)]
use super::config::{merge_preserved_workflow_node_headers, redact_workflow};
#[cfg(test)]
use crate::models::*;

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route(
            "/workflows",
            get(handlers::list_workflows).post(handlers::create_workflow),
        )
        .route(
            "/workflows/:id",
            put(handlers::update_workflow).delete(handlers::delete_workflow),
        )
        .route(
            "/workflows/:id/rotate-token",
            post(handlers::rotate_workflow_token),
        )
        .route("/workflows/:id/run", post(handlers::run_workflow_manual))
        .route("/workflows/:id/runs", get(handlers::list_workflow_runs_api))
}

pub(super) fn public_router() -> Router<ApiState> {
    Router::new().route(
        "/api/workflows/:id/trigger",
        post(handlers::trigger_workflow_webhook),
    )
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "../tests/workflows.rs"]
mod tests;

#[cfg(test)]
mod edge_case_tests;
