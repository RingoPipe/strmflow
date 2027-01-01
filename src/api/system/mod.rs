#![warn(clippy::too_many_lines)]

mod dashboard;
mod jobs;
mod logs;
mod metrics;
mod probes;
mod updater;

use super::ApiState;
use axum::{
    routing::{get, post},
    Router,
};

pub(super) use metrics::{http_metrics_middleware, record_http_metrics_for_future};

#[cfg(test)]
use crate::integrations::IntegrationDispatcher;
#[cfg(test)]
use crate::models::*;
#[cfg(test)]
use axum::extract::{ConnectInfo, Path as AxumPath};
#[cfg(test)]
use logs::clear_file_logs;
#[cfg(test)]
use std::convert::Infallible;

pub(super) fn public_router() -> Router<ApiState> {
    Router::new()
        .route("/healthz", get(probes::healthz))
        .route("/readyz", get(probes::readyz))
        .route("/metrics", get(metrics::get_metrics))
}

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route("/overview", get(dashboard::get_overview))
        .route("/jobs/active", get(jobs::list_active_jobs))
        .route("/jobs/:id/pause", post(jobs::pause_active_job))
        .route("/jobs/:id/resume", post(jobs::resume_active_job))
        .route("/jobs/:id/cancel", post(jobs::cancel_active_job))
        .route("/system/status", get(probes::get_system_status))
        .route(
            "/system/update/status",
            get(updater::get_system_update_status),
        )
        .route("/system/update/check", post(updater::check_system_update))
        .route("/system/update/apply", post(updater::apply_system_update))
        .route("/dashboard/media", get(dashboard::get_dashboard_media))
        .route(
            "/dashboard/layout",
            get(dashboard::get_dashboard_layout).put(dashboard::put_dashboard_layout),
        )
        .route(
            "/emby/poster/:server_id/:item_id",
            get(dashboard::proxy_emby_poster),
        )
        .route("/logs", get(logs::get_logs))
        .route(
            "/logs/level",
            get(logs::get_log_level).put(logs::set_log_level),
        )
        .route("/logs/clear-mem", post(logs::clear_mem_logs))
        .route("/logs/clear-files", post(logs::clear_file_logs))
        .route("/history", get(jobs::list_history))
        .route("/events", get(logs::sse_events))
}

fn format_uptime(secs: u64) -> String {
    let d = secs / 86400;
    let h = (secs % 86400) / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if d > 0 {
        format!("{}天 {}小时 {}分", d, h, m)
    } else if h > 0 {
        format!("{}小时 {}分", h, m)
    } else if m > 0 {
        format!("{}分 {}秒", m, s)
    } else {
        format!("{}秒", s)
    }
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "../tests/system/mod.rs"]
mod tests;

#[cfg(test)]
mod edge_case_tests;
