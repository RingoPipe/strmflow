mod crud;
mod drives;
mod health_audit;
mod import;

use super::ApiState;
use axum::{
    routing::{delete, get, post},
    Router,
};

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route("/accounts/import-rclone", post(import::import_rclone_conf))
        .route("/accounts/import-sa", post(import::import_service_accounts))
        .route("/accounts/health", get(health_audit::list_account_health))
        .route("/accounts/audit", post(health_audit::audit_accounts))
        .route(
            "/accounts/cleanup-invalid",
            post(health_audit::cleanup_invalid_accounts),
        )
        .route(
            "/accounts",
            get(crud::list_accounts).post(crud::upsert_account),
        )
        .route("/accounts/:id", delete(crud::delete_account))
        .route(
            "/accounts/:id/discover-drives",
            post(drives::discover_drives),
        )
        .route(
            "/accounts/:id/reset-health",
            post(health_audit::reset_single_account_health),
        )
        .route(
            "/accounts/:id/drive-roles",
            post(drives::update_account_drive_roles),
        )
}

pub(super) fn default_true_fn() -> bool {
    true
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "../tests/accounts.rs"]
mod tests;

#[cfg(test)]
mod edge_case_tests;
