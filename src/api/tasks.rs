use super::config::validate_sync_task;
use super::{err_resp, fm_err, internal_err, ApiResult, ApiState};
use crate::engine::SyncCoordinator;
use crate::filemanager;
use crate::models::*;
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    routing::{delete, get, post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::json;
use std::path::Path;
use uuid::Uuid;

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route("/tasks", get(list_tasks).post(create_task))
        .route("/tasks/:id", put(update_task).delete(delete_task))
        .route("/tasks/:id/run", post(run_task_now))
        .route("/approvals", get(list_approvals))
        .route("/approvals/:id/approve", post(approve_batch))
        .route("/approvals/:id", delete(reject_batch))
}

async fn list_tasks(State(st): State<ApiState>) -> ApiResult<Vec<SyncTask>> {
    Ok(Json(st.coord.db.list_tasks().await.map_err(internal_err)?))
}

fn validate_task_local_roots(
    coord: &SyncCoordinator,
    task: &SyncTask,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if !task.strm_output_dir.trim().is_empty() {
        filemanager::validate_configured_local_root(coord, &task.strm_output_dir, false)
            .map_err(fm_err)?;
    }
    if !task.local_mount_root.trim().is_empty() {
        filemanager::validate_configured_local_root(coord, &task.local_mount_root, false)
            .map_err(fm_err)?;
    }
    for m in &task.folder_mappings {
        let sub = m.strm_sub_dir.trim();
        if !sub.is_empty()
            && (Path::new(sub).is_absolute() || Path::new(sub).has_root() || sub.contains(':'))
        {
            filemanager::validate_configured_local_root(coord, sub, false).map_err(fm_err)?;
        }
        let mount_path = m.local_mount_path.trim();
        if !mount_path.is_empty() {
            filemanager::validate_configured_local_root(coord, mount_path, false)
                .map_err(fm_err)?;
        }
    }
    Ok(())
}

async fn create_task(
    State(st): State<ApiState>,
    Json(mut task): Json<SyncTask>,
) -> ApiResult<SyncTask> {
    validate_sync_task(&task).map_err(|msg| err_resp(StatusCode::BAD_REQUEST, msg))?;
    validate_task_local_roots(&st.coord, &task)?;
    if task.id.trim().is_empty() {
        task.id = Uuid::new_v4().to_string();
    }
    st.coord.db.upsert_task(&task).await.map_err(internal_err)?;
    st.coord
        .emit_log("SUCCESS", "Task", format!("已保存同步任务 '{}'", task.name));
    Ok(Json(task))
}

async fn update_task(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(mut task): Json<SyncTask>,
) -> ApiResult<SyncTask> {
    validate_sync_task(&task).map_err(|msg| err_resp(StatusCode::BAD_REQUEST, msg))?;
    validate_task_local_roots(&st.coord, &task)?;
    task.id = id;
    st.coord.db.upsert_task(&task).await.map_err(internal_err)?;
    st.coord
        .emit_log("INFO", "Task", format!("已更新同步任务 '{}'", task.name));
    Ok(Json(task))
}

async fn delete_task(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    st.coord.db.delete_task(&id).await.map_err(internal_err)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct RunTaskReq {
    pub mode: SyncTriggerMode,
    #[serde(default)]
    pub refresh_tree_first: bool,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub duplicate_policy: DuplicateStrmPolicy,
}

async fn run_task_now(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<RunTaskReq>,
) -> ApiResult<SyncExecutionStats> {
    match req.mode {
        SyncTriggerMode::IncrementalApi | SyncTriggerMode::RealtimeWebhook => {
            let task = st
                .coord
                .db
                .get_task(&id)
                .await
                .map_err(internal_err)?
                .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Task not found"))?;
            let mut list = st
                .coord
                .run_drive_incremental_sync(&task.drive_id, "TaskIncremental", req.dry_run)
                .await
                .map_err(internal_err)?;
            let found = list
                .iter()
                .position(|r| r.task_id == id)
                .map(|i| list.remove(i))
                .unwrap_or_else(|| SyncExecutionStats {
                    task_id: task.id,
                    task_name: task.name,
                    mode: "incremental_api".into(),
                    dry_run: req.dry_run,
                    sample_actions: vec!["网盘游标无新增变更".into()],
                    ..Default::default()
                });
            Ok(Json(found))
        }
        SyncTriggerMode::FullTree | SyncTriggerMode::FullLocal => {
            let rep = st
                .coord
                .run_task_full_sync_with_policy(
                    &id,
                    req.mode,
                    req.refresh_tree_first,
                    req.dry_run,
                    req.duplicate_policy,
                )
                .await
                .map_err(internal_err)?;
            Ok(Json(rep))
        }
    }
}

async fn list_approvals(State(st): State<ApiState>) -> ApiResult<Vec<PendingApprovalBatch>> {
    Ok(Json(
        st.coord
            .db
            .list_pending_approvals()
            .await
            .map_err(internal_err)?,
    ))
}

async fn approve_batch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<SyncExecutionStats> {
    let rep = st
        .coord
        .approve_pending_batch(&id)
        .await
        .map_err(internal_err)?;
    Ok(Json(rep))
}

async fn reject_batch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let _ = st
        .coord
        .db
        .take_pending_approval(&id)
        .await
        .map_err(internal_err)?;
    st.coord
        .emit_log("INFO", "CircuitBreaker", "已丢弃挂起的批量删除批次");
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
#[path = "tests/tasks.rs"]
mod tests;
