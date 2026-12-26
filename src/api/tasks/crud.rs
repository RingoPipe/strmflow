use super::task_internal_err;
use super::validation::{
    normalize_task_fields, upsert_task_checked, validate_resource_id, validate_task_local_roots,
    validate_task_mount_check_group, validate_task_payload,
};
use crate::api::config::validate_sync_task;
use crate::api::{bad_request_err, ApiResult, ApiState};
use crate::models::SyncTask;
use axum::{
    extract::{Path as AxumPath, State},
    Json,
};
use serde_json::json;
use uuid::Uuid;

pub(super) async fn list_tasks(State(st): State<ApiState>) -> ApiResult<Vec<SyncTask>> {
    Ok(Json(
        st.coord.db.list_tasks().await.map_err(task_internal_err)?,
    ))
}

pub(super) async fn create_task(
    State(st): State<ApiState>,
    Json(mut task): Json<SyncTask>,
) -> ApiResult<SyncTask> {
    normalize_task_fields(&mut task);
    validate_sync_task(&task).map_err(bad_request_err)?;
    validate_task_payload(&task).map_err(bad_request_err)?;
    validate_task_mount_check_group(&st, &task)?;
    validate_task_local_roots(&st, &task).await?;
    if task.id.is_empty() {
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
    let id = validate_resource_id("task_id", &id)?;
    normalize_task_fields(&mut task);
    task.id = id;
    validate_sync_task(&task).map_err(bad_request_err)?;
    validate_task_payload(&task).map_err(bad_request_err)?;
    validate_task_mount_check_group(&st, &task)?;
    validate_task_local_roots(&st, &task).await?;
    upsert_task_checked(&st, &task).await?;
    st.coord
        .emit_log("INFO", "Task", format!("已更新同步任务 '{}'", task.name));
    Ok(Json(task))
}

pub(super) async fn delete_task(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let id = validate_resource_id("task_id", &id)?;
    st.coord
        .db
        .delete_task(&id)
        .await
        .map_err(task_internal_err)?;
    Ok(Json(json!({ "ok": true })))
}
