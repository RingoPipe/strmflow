#![warn(clippy::too_many_lines)]

mod handlers;
mod redaction;
mod secrets;
mod validation;

#[cfg(test)]
pub(super) use super::services::config::{merge_preserved_config_secrets, validate_app_config};
use super::ApiState;
use axum::{
    body::Body,
    http::{header, HeaderValue, Request},
    middleware::{self, Next},
    response::Response,
    routing::get,
    Router,
};

pub(super) use redaction::{
    redact_account, redact_config, redact_workflow, redact_workflow_node_headers,
};
pub(super) use secrets::{
    merge_oauth_draft_secrets, merge_preserved_headers, merge_preserved_proxy_url,
    merge_preserved_workflow_node_headers, resolve_oauth_draft_secrets, target_origin_matches,
    telegram_origin_matches, wechat_origin_matches,
};
pub(super) use validation::validate_sync_task;

#[cfg(test)]
use crate::models::*;
#[cfg(test)]
use handlers::put_config;
#[cfg(test)]
use redaction::redact_proxy_url;

async fn no_store_cache_control(req: Request<Body>, next: Next) -> Response {
    let mut resp = next.run(req).await;
    resp.headers_mut()
        .entry(header::CACHE_CONTROL)
        .or_insert_with(|| HeaderValue::from_static("no-store"));
    resp
}

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route(
            "/config",
            get(handlers::get_config).put(handlers::put_config_with_query),
        )
        .route_layer(middleware::from_fn(no_store_cache_control))
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "../tests/config/mod.rs"]
mod tests;

#[cfg(test)]
mod edge_case_tests;
