use super::super::{ApiResult, ApiState};
use super::format_uptime;
use axum::{extract::State, http::StatusCode, response::IntoResponse, Json};
use serde_json::json;

pub(super) async fn healthz() -> impl IntoResponse {
    (
        StatusCode::OK,
        Json(json!({
            "status": "ok",
            "boot_id": crate::updater::process_boot_id(),
            "version": crate::updater::current_version(),
        })),
    )
}

pub(super) async fn readyz(State(st): State<ApiState>) -> impl IntoResponse {
    if *st.shutdown_rx.borrow() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "status": "draining" })),
        );
    }
    match st.coord.db.health_check().await {
        Ok(()) => (StatusCode::OK, Json(json!({ "status": "ready" }))),
        Err(err) => {
            tracing::warn!("Readiness probe SQLite check failed: {}", err);
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "status": "unready" })),
            )
        }
    }
}

pub(super) async fn get_system_status(State(st): State<ApiState>) -> ApiResult<serde_json::Value> {
    let up_secs = st.coord.started_at.elapsed().as_secs();
    let buffered_logs = st.coord.get_buffered_logs().len();
    let dropped_log_events = st.coord.dropped_log_events();
    let disk_log_write_errors = st.coord.disk_log_write_errors();
    match st.coord.db.count_completed_runs().await {
        Ok((today_cnt, hist_cnt)) => Ok(Json(json!({
            "status": "online",
            "db_ok": true,
            "version": env!("CARGO_PKG_VERSION"),
            "uptime_seconds": up_secs,
            "uptime_display": format_uptime(up_secs),
            "today_completed_tasks": today_cnt,
            "history_completed_tasks": hist_cnt,
            "buffered_logs": buffered_logs,
            "dropped_log_events": dropped_log_events,
            "disk_log_write_errors": disk_log_write_errors,
        }))),
        Err(err) => {
            tracing::error!("get_system_status failed to query SQLite: {}", err);
            Err((
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({
                    "status": "degraded",
                    "db_ok": false,
                    "error": "数据库不可用",
                    "version": env!("CARGO_PKG_VERSION"),
                    "uptime_seconds": up_secs,
                    "uptime_display": format_uptime(up_secs),
                    "today_completed_tasks": 0,
                    "history_completed_tasks": 0,
                    "buffered_logs": buffered_logs,
                    "dropped_log_events": dropped_log_events,
                    "disk_log_write_errors": disk_log_write_errors,
                })),
            ))
        }
    }
}
