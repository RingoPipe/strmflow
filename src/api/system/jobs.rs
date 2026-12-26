use super::super::{bad_request_err, internal_err, ApiResult, ApiState};
use crate::models::{ActiveJob, SyncExecutionStats};
use axum::{
    extract::{Path as AxumPath, State},
    Json,
};
use serde_json::json;

const MAX_JOB_ID_LEN: usize = 128;

fn validate_job_id(raw: &str) -> Result<&str, &'static str> {
    if raw.chars().any(char::is_control) {
        return Err("无效的任务 ID");
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_JOB_ID_LEN {
        return Err("无效的任务 ID");
    }
    Ok(trimmed)
}

pub(super) async fn list_active_jobs(State(st): State<ApiState>) -> ApiResult<Vec<ActiveJob>> {
    Ok(Json(st.coord.list_active_jobs()))
}

pub(super) async fn pause_active_job(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let job_id = validate_job_id(&id).map_err(bad_request_err)?;
    st.coord.pause_job(job_id).map_err(bad_request_err)?;
    Ok(Json(json!({ "ok": true, "state": "paused" })))
}

pub(super) async fn resume_active_job(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let job_id = validate_job_id(&id).map_err(bad_request_err)?;
    st.coord.resume_job(job_id).map_err(bad_request_err)?;
    Ok(Json(json!({ "ok": true, "state": "running" })))
}

pub(super) async fn cancel_active_job(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let job_id = validate_job_id(&id).map_err(bad_request_err)?;
    st.coord.cancel_job(job_id).map_err(bad_request_err)?;
    Ok(Json(json!({ "ok": true, "state": "cancelling" })))
}

pub(super) async fn list_history(
    State(st): State<ApiState>,
) -> ApiResult<Vec<(String, SyncExecutionStats)>> {
    Ok(Json(
        st.coord.db.list_history(80).await.map_err(internal_err)?,
    ))
}
