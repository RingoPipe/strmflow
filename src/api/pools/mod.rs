#![warn(clippy::too_many_lines)]

mod crud;
mod probe;
mod sa;

use super::ApiState;
use axum::{
    routing::{get, post, put},
    Router,
};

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
