#![warn(clippy::too_many_lines)]

use crate::engine::SyncCoordinator;
use crate::filemanager as fm_ops;
use crate::metrics::MetricsRuntimeOverrides;
use axum::{
    body::Body,
    extract::{OriginalUri, State},
    http::{header, HeaderMap, Request, StatusCode, Uri},
    middleware,
    response::{IntoResponse, Response},
    Json, Router,
};
use metrics_exporter_prometheus::PrometheusHandle;
use parking_lot::Mutex;
use rust_embed::RustEmbed;
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

mod accounts;
mod auth;
mod config;
mod drives;
mod filemanager;
mod integrations;
mod media_catalog;
mod oauth;
mod pools;
mod sa_provision;
mod services;
mod system;
mod tasks;
mod workflows;

#[cfg(test)]
mod test_support;

pub use auth::{AuthSession, LoginRateLimiter, LOGIN_VERIFY_CONCURRENCY};
pub use drives::{
    DriveDebounceState, WebhookGraceState, WEBHOOK_AUTH_REJECT_LOG_INTERVAL,
    WEBHOOK_CONFIG_GRACE_WINDOW,
};
pub use oauth::PendingOAuthState;

#[derive(RustEmbed)]
#[folder = "$STRMFLOW_UI_DIST"]
struct EmbeddedUiAssets;

pub const SYNC_ALL_INCREMENTAL_CONCURRENCY: usize = 8;
#[allow(dead_code)]
pub const WORKFLOW_WEBHOOK_ASYNC_CONCURRENCY: usize =
    crate::engine::DEFAULT_WORKFLOW_EXECUTION_CONCURRENCY;
pub const BLOCKING_FS_CONCURRENCY: usize = crate::engine::DEFAULT_BLOCKING_FS_CONCURRENCY;
pub const ARCHIVE_DOWNLOAD_CONCURRENCY: usize = 4;

#[derive(Clone)]
pub struct ApiState {
    pub coord: SyncCoordinator,
    pub webhook_debouncer: Arc<Mutex<HashMap<String, DriveDebounceState>>>,
    pub webhook_tasks: Arc<Mutex<tokio::task::JoinSet<()>>>,
    pub webhook_grace: Arc<Mutex<WebhookGraceState>>,
    pub oauth_states: Arc<Mutex<HashMap<String, PendingOAuthState>>>,
    pub allowed_local_roots: Vec<PathBuf>,
    pub auth_sessions: Arc<Mutex<HashMap<String, AuthSession>>>,
    pub login_rate_limiter: Arc<Mutex<LoginRateLimiter>>,
    pub login_verify_semaphore: Arc<tokio::sync::Semaphore>,
    pub metrics_handle: PrometheusHandle,
    pub metrics_overrides: MetricsRuntimeOverrides,
    pub import_root: PathBuf,
    pub sync_all_semaphore: Arc<tokio::sync::Semaphore>,
    pub workflow_webhook_semaphore: Arc<tokio::sync::Semaphore>,
    pub blocking_fs_semaphore: Arc<tokio::sync::Semaphore>,
    pub archive_download_semaphore: Arc<tokio::sync::Semaphore>,
    pub shutdown_rx: tokio::sync::watch::Receiver<bool>,
}

impl ApiState {
    pub fn sa_provision(&self) -> crate::sa_provision::SaProvisionService {
        crate::sa_provision::SaProvisionService::from_coordinator(&self.coord)
    }

    pub fn is_shutting_down(&self) -> bool {
        *self.shutdown_rx.borrow() || self.coord.is_shutting_down()
    }

    pub fn spawn_background_task<F>(&self, fut: F) -> bool
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        if self.is_shutting_down() {
            return false;
        }
        self.coord.spawn_background_task(fut)
    }
}

pub(super) type ApiResult<T> = Result<Json<T>, (StatusCode, Json<serde_json::Value>)>;

pub(super) fn err_resp(
    code: StatusCode,
    msg: impl ToString,
) -> (StatusCode, Json<serde_json::Value>) {
    (code, Json(json!({ "error": msg.to_string() })))
}

pub(super) fn bad_request_err(e: impl std::fmt::Display) -> (StatusCode, Json<serde_json::Value>) {
    err_resp(StatusCode::BAD_REQUEST, e.to_string())
}

pub(super) fn internal_err(e: impl std::fmt::Display) -> (StatusCode, Json<serde_json::Value>) {
    let msg = e.to_string();
    tracing::error!(error = %msg, "API internal error");
    err_resp(StatusCode::INTERNAL_SERVER_ERROR, msg)
}

pub(super) fn fm_err(e: impl std::fmt::Display) -> (StatusCode, Json<serde_json::Value>) {
    let msg = e.to_string();
    if fm_ops::is_access_denied_error(&msg) {
        err_resp(StatusCode::FORBIDDEN, msg)
    } else if fm_ops::is_blocking_fs_timeout_error(&msg) {
        err_resp(StatusCode::GATEWAY_TIMEOUT, msg)
    } else if fm_ops::is_blocking_fs_unavailable_error(&msg) {
        err_resp(StatusCode::SERVICE_UNAVAILABLE, msg)
    } else {
        err_resp(StatusCode::BAD_REQUEST, msg)
    }
}

fn service_err(err: services::ServiceError) -> (StatusCode, Json<serde_json::Value>) {
    match err {
        services::ServiceError::BadRequest(msg) => err_resp(StatusCode::BAD_REQUEST, msg),
        services::ServiceError::NotFound(msg) => err_resp(StatusCode::NOT_FOUND, msg),
        services::ServiceError::Conflict(msg) => err_resp(StatusCode::CONFLICT, msg),
        services::ServiceError::TooManyRequests(msg) => {
            err_resp(StatusCode::TOO_MANY_REQUESTS, msg)
        }
        services::ServiceError::GatewayTimeout(msg) => err_resp(StatusCode::GATEWAY_TIMEOUT, msg),
        services::ServiceError::ServiceUnavailable(msg) => {
            err_resp(StatusCode::SERVICE_UNAVAILABLE, msg)
        }
        services::ServiceError::Internal(msg) => internal_err(msg),
        services::ServiceError::FileManager(msg) => fm_err(msg),
    }
}

fn webhook_status(outcome: services::webhooks::WebhookOutcome) -> StatusCode {
    match outcome {
        services::webhooks::WebhookOutcome::Ok => StatusCode::OK,
        services::webhooks::WebhookOutcome::NoContent => StatusCode::NO_CONTENT,
        services::webhooks::WebhookOutcome::Forbidden => StatusCode::FORBIDDEN,
        services::webhooks::WebhookOutcome::ServiceUnavailable => StatusCode::SERVICE_UNAVAILABLE,
        services::webhooks::WebhookOutcome::InternalError => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

pub(super) fn default_true_fn() -> bool {
    true
}

pub fn build_router(state: ApiState) -> Router {
    build_router_with_archive_token_config(
        state,
        filemanager::DEFAULT_ARCHIVE_TOKEN_TTL,
        filemanager::DEFAULT_ARCHIVE_TOKEN_CAPACITY,
    )
}

pub fn build_router_with_archive_token_config(
    mut state: ApiState,
    archive_token_ttl: std::time::Duration,
    archive_token_capacity: usize,
) -> Router {
    if state.coord.allowed_local_roots.is_empty() && !state.allowed_local_roots.is_empty() {
        state.coord.allowed_local_roots = state.allowed_local_roots.clone();
        state.coord.refresh_validated_log_dir();
    }
    if !Arc::ptr_eq(
        &state.coord.blocking_fs_semaphore(),
        &state.blocking_fs_semaphore,
    ) {
        state.coord = state
            .coord
            .with_blocking_fs_semaphore(Arc::clone(&state.blocking_fs_semaphore));
    }
    let archive_tokens = Arc::new(filemanager::ArchiveTokenStore::new(
        archive_token_ttl,
        archive_token_capacity,
    ));
    let protected_api = Router::new()
        .merge(system::router())
        .merge(config::router())
        .merge(oauth::router())
        .merge(accounts::router())
        .merge(pools::router())
        .merge(sa_provision::router())
        .merge(drives::router())
        .merge(tasks::router())
        .merge(workflows::router())
        .merge(integrations::router())
        .merge(media_catalog::router())
        .merge(filemanager::router(archive_tokens))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::auth_guard_middleware,
        ))
        .fallback(api_fallback_router);

    Router::new()
        .merge(system::public_router())
        .merge(auth::public_router())
        .merge(oauth::public_router())
        .merge(integrations::public_router())
        .merge(workflows::public_router())
        .nest("/api", protected_api)
        .merge(drives::public_router())
        .route_layer(middleware::from_fn(system::http_metrics_middleware))
        .fallback(fallback_router)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth::domain_restriction_middleware,
        ))
        .with_state(state)
}

async fn api_fallback_router(
    State(st): State<ApiState>,
    OriginalUri(orig_uri): OriginalUri,
    req: Request<Body>,
) -> Response {
    if let Some(resp) =
        oauth::maybe_handle_dynamic_oauth_callback(&st, req.method(), &orig_uri).await
    {
        return resp;
    }
    StatusCode::NOT_FOUND.into_response()
}

async fn fallback_router(
    State(st): State<ApiState>,
    headers: HeaderMap,
    uri: Uri,
    req: Request<Body>,
) -> Response {
    let path = uri.path();
    if let Some(resp) = oauth::maybe_handle_dynamic_oauth_callback(&st, req.method(), &uri).await {
        return resp;
    }
    if req.method() == axum::http::Method::POST {
        let cfg = match st.coord.db.load_config() {
            Ok(cfg) => cfg,
            Err(err) => {
                tracing::error!(
                    "Fallback router failed to load configuration; rejecting POST request fail-closed: {}",
                    err
                );
                return err_resp(StatusCode::SERVICE_UNAVAILABLE, "配置不可用").into_response();
            }
        };
        let is_current_webhook_path = path == cfg.server.gd_webhook_path;
        let is_grace_webhook_path =
            !is_current_webhook_path && st.webhook_grace.lock().matches_grace_path(path);
        if is_current_webhook_path || is_grace_webhook_path {
            return system::record_http_metrics_for_future(
                req.method(),
                "/gd-webhook",
                drives::handle_gd_webhook(State(st), headers),
            )
            .await;
        }
        return (StatusCode::NOT_FOUND, "Not Found").into_response();
    }

    let rel = path.trim_start_matches('/');
    let asset_key = if rel.is_empty() { "index.html" } else { rel };

    if let Some(content) = EmbeddedUiAssets::get(asset_key) {
        let mime = mime_guess::from_path(asset_key)
            .first_or_octet_stream()
            .essence_str()
            .to_string();
        let cache_control = if asset_key == "index.html"
            || asset_key.starts_with("favicon")
            || asset_key == "apple-touch-icon.png"
        {
            "no-cache, no-store, must-revalidate"
        } else if asset_key.starts_with("assets/") {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        return (
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, cache_control.to_string()),
            ],
            content.data.into_owned(),
        )
            .into_response();
    }
    if is_static_asset_path(rel) {
        return (
            StatusCode::NOT_FOUND,
            [(header::CACHE_CONTROL, "no-store")],
            "Not Found",
        )
            .into_response();
    }
    if let Some(index) = EmbeddedUiAssets::get("index.html") {
        return (
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (header::CACHE_CONTROL, "no-cache, no-store, must-revalidate"),
            ],
            index.data.into_owned(),
        )
            .into_response();
    }
    (StatusCode::NOT_FOUND, "Not Found").into_response()
}

fn is_static_asset_path(rel: &str) -> bool {
    if rel.starts_with("assets/") {
        return true;
    }
    let last_segment = rel.rsplit('/').next().unwrap_or("");
    let Some((_, ext)) = last_segment.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "js" | "mjs"
            | "css"
            | "map"
            | "svg"
            | "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "gif"
            | "ico"
            | "woff"
            | "woff2"
            | "ttf"
            | "json"
            | "wasm"
    )
}
