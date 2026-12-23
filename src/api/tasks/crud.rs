use super::validation::{
    normalize_task_mount_paths, upsert_task_checked, validate_task_local_roots,
    validate_task_mount_check_group,
};
use crate::api::config::validate_sync_task;
use crate::api::{err_resp, internal_err, ApiResult, ApiState};
use crate::models::SyncTask;
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};
use serde_json::json;
use uuid::Uuid;

pub(super) async fn list_tasks(State(st): State<ApiState>) -> ApiResult<Vec<SyncTask>> {
    Ok(Json(st.coord.db.list_tasks().await.map_err(internal_err)?))
}

pub(super) async fn create_task(
    State(st): State<ApiState>,
    Json(mut task): Json<SyncTask>,
) -> ApiResult<SyncTask> {
    normalize_task_mount_paths(&mut task);
    validate_sync_task(&task).map_err(|msg| err_resp(StatusCode::BAD_REQUEST, msg))?;
    validate_task_mount_check_group(&st, &task)?;
    validate_task_local_roots(&st, &task).await?;
    if task.id.trim().is_empty() {
        task.id = Uuid::new_v4().to_string();
    }
    upsert_task_checked(&st, &task).await?;
    st.coord
        .emit_log("SUCCESS", "Task", format!("已保存同步任务 '{}'", task.name));
    Ok(Json(task))
}

pub(super) async fn update_task(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(mut task): Json<SyncTask>,
) -> ApiResult<SyncTask> {
    normalize_task_mount_paths(&mut task);
    validate_sync_task(&task).map_err(|msg| err_resp(StatusCode::BAD_REQUEST, msg))?;
    validate_task_mount_check_group(&st, &task)?;
    validate_task_local_roots(&st, &task).await?;
    task.id = id;
    upsert_task_checked(&st, &task).await?;
    st.coord
        .emit_log("INFO", "Task", format!("已更新同步任务 '{}'", task.name));
    Ok(Json(task))
}

pub(super) async fn delete_task(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    st.coord.db.delete_task(&id).await.map_err(internal_err)?;
    Ok(Json(json!({ "ok": true })))
}
