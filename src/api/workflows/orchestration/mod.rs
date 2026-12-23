mod manual;
mod validation;
mod webhook;

use axum::{http::StatusCode, Json};

pub(super) type ApiErr = (StatusCode, Json<serde_json::Value>);

pub(super) use manual::{run_sync_manual_workflow, spawn_async_manual_workflow};
pub(super) use validation::{
    acquire_workflow_concurrency_permit, normalize_and_validate_workflow_update,
    prepare_new_workflow, verify_workflow_webhook_token, webhook_entry_node_ids,
};
pub(super) use webhook::{run_sync_webhook_workflow, spawn_async_webhook_workflow};
