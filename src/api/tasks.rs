use super::config::validate_sync_task;
use super::{bad_request_err, err_resp, fm_err, internal_err, ApiResult, ApiState};
use crate::engine::{ApprovalBatchInFlightError, ApprovalBatchNotFoundError};
use crate::filemanager;
use crate::models::*;
use axum::{
    extract::{Path as AxumPath, Query, State},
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
        .route("/tasks/:id/run/start", post(start_task_run))
        .route("/tasks/runs/:job_id", get(get_task_run_status))
        .route("/approvals", get(list_approvals))
        .route("/approvals/:id/approve", post(approve_batch))
        .route("/approvals/:id/approve/start", post(start_approve_batch))
        .route("/approvals/:id", delete(reject_batch))
}

async fn list_tasks(State(st): State<ApiState>) -> ApiResult<Vec<SyncTask>> {
    Ok(Json(st.coord.db.list_tasks().await.map_err(internal_err)?))
}

fn normalize_task_mount_paths(task: &mut SyncTask) {
    task.local_mount_root = task.local_mount_root.trim().to_string();
    task.mount_check_group_id = task.mount_check_group_id.trim().to_string();
    for mapping in &mut task.folder_mappings {
        mapping.local_mount_path = mapping.local_mount_path.trim().to_string();
    }
}

fn validate_task_mount_check_group_against_rules(
    mount_checks: &[CloudStatusRule],
    task: &SyncTask,
) -> Result<(), String> {
    let group_id = task.mount_check_group_id.trim();
    if group_id.is_empty() {
        return Ok(());
    }
    let exists = mount_checks.iter().any(|rule| rule.id.trim() == group_id);
    if !exists {
        return Err(format!(
            "掉盘检测规则 '{}' 不存在或已被删除，请重新选择有效的检测组或改为不启用",
            group_id
        ));
    }
    Ok(())
}

fn validate_task_mount_check_group(
    st: &ApiState,
    task: &SyncTask,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if task.mount_check_group_id.trim().is_empty() {
        return Ok(());
    }
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    validate_task_mount_check_group_against_rules(&cfg.mount_checks, task).map_err(bad_request_err)
}

async fn upsert_task_checked(
    st: &ApiState,
    task: &SyncTask,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    let task_for_db = task.clone();
    let check_outcome = st
        .coord
        .db
        .run_blocking_write(move |db| -> anyhow::Result<Result<(), String>> {
            if !task_for_db.mount_check_group_id.trim().is_empty() {
                let live_cfg = db.load_config()?;
                if let Err(msg) = validate_task_mount_check_group_against_rules(
                    &live_cfg.mount_checks,
                    &task_for_db,
                ) {
                    return Ok(Err(msg));
                }
            }
            db.upsert_task(&task_for_db)?;
            Ok(Ok(()))
        })
        .await
        .map_err(internal_err)?;
    check_outcome.map_err(bad_request_err)
}

async fn validate_task_local_roots(
    st: &ApiState,
    task: &SyncTask,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    let mut paths_to_validate: Vec<(String, String)> = Vec::new();
    if !task.strm_output_dir.trim().is_empty() {
        paths_to_validate.push(("strm_output_dir".to_string(), task.strm_output_dir.clone()));
    }
    if !task.local_mount_root.trim().is_empty() {
        paths_to_validate.push((
            "local_mount_root".to_string(),
            task.local_mount_root.clone(),
        ));
    }
    for (idx, m) in task.folder_mappings.iter().enumerate() {
        let sub = m.strm_sub_dir.trim();
        if !sub.is_empty()
            && (Path::new(sub).is_absolute() || Path::new(sub).has_root() || sub.contains(':'))
        {
            paths_to_validate.push((
                format!("folder_mappings[{}].strm_sub_dir", idx),
                sub.to_string(),
            ));
        }
        let mount_path = m.local_mount_path.trim();
        if !mount_path.is_empty() {
            paths_to_validate.push((
                format!("folder_mappings[{}].local_mount_path", idx),
                mount_path.to_string(),
            ));
        }
    }
    if paths_to_validate.is_empty() {
        return Ok(());
    }

    let sem = std::sync::Arc::clone(&st.blocking_fs_semaphore);
    let coord_bg = st.coord.clone();
    let validation_res = tokio::time::timeout(std::time::Duration::from_secs(12), async move {
        let fs_permit = sem.acquire_owned().await.map_err(|_| {
            err_resp(
                StatusCode::SERVICE_UNAVAILABLE,
                "blocking fs semaphore closed",
            )
        })?;
        match tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            let _permit = fs_permit;
            for (field, path) in &paths_to_validate {
                filemanager::validate_configured_local_root(&coord_bg, path, false)
                    .map_err(|err| anyhow::anyhow!("{} ({})", err, field))?;
            }
            Ok(())
        })
        .await
        {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(fm_err(e)),
            Err(join_err) => Err(internal_err(anyhow::anyhow!(
                "任务目录校验任务异常: {}",
                join_err
            ))),
        }
    })
    .await;

    match validation_res {
        Ok(Ok(())) => Ok(()),
        Ok(Err(err)) => Err(err),
        Err(_) => Err(err_resp(
            StatusCode::BAD_REQUEST,
            "任务目录校验超时（12s，疑似挂载卡死）",
        )),
    }
}

async fn create_task(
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

async fn update_task(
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
    let task = st
        .coord
        .db
        .get_task(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Task not found"))?;
    match req.mode {
        SyncTriggerMode::IncrementalApi | SyncTriggerMode::RealtimeWebhook => {
            st.coord
                .db
                .get_drive(&task.drive_id)
                .await
                .map_err(internal_err)?
                .ok_or_else(|| bad_request_err(format!("Drive not found: {}", task.drive_id)))?;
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
            if req.mode == SyncTriggerMode::FullTree {
                st.coord
                    .db
                    .get_drive(&task.drive_id)
                    .await
                    .map_err(internal_err)?
                    .ok_or_else(|| {
                        bad_request_err(format!("Drive not found: {}", task.drive_id))
                    })?;
            }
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

async fn start_task_run(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<RunTaskReq>,
) -> ApiResult<TaskRunStartResponse> {
    let task = st
        .coord
        .db
        .get_task(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Task not found"))?;
    let resp = st
        .coord
        .spawn_task_run(
            &task,
            req.mode,
            req.refresh_tree_first,
            req.dry_run,
            req.duplicate_policy,
        )
        .map_err(internal_err)?;
    Ok(Json(resp))
}

async fn get_task_run_status(
    State(st): State<ApiState>,
    AxumPath(job_id): AxumPath<String>,
) -> ApiResult<TaskRunJobOutcome> {
    let outcome = st
        .coord
        .get_task_run_outcome(&job_id)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Task run job not found"))?;
    Ok(Json(outcome))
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

#[derive(Debug, Default, Deserialize)]
struct ApproveBatchReq {
    #[serde(default)]
    selected_keys: Option<Vec<String>>,
}

#[derive(Debug, Default, Deserialize)]
struct RejectBatchQuery {
    #[serde(default)]
    mute: bool,
}

async fn approve_batch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    body: Option<Json<ApproveBatchReq>>,
) -> ApiResult<SyncExecutionStats> {
    let selected_keys = body.and_then(|Json(req)| req.selected_keys);
    let rep = st
        .coord
        .approve_pending_batch_with_selection(&id, selected_keys)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(rep))
}

async fn start_approve_batch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    body: Option<Json<ApproveBatchReq>>,
) -> ApiResult<TaskRunStartResponse> {
    let selected_keys = body.and_then(|Json(req)| req.selected_keys);
    let resp = st
        .coord
        .spawn_approve_pending_batch_with_selection(&id, selected_keys)
        .await
        .map_err(|err| {
            if let Some(conflict) = err.downcast_ref::<ApprovalBatchInFlightError>() {
                err_resp(StatusCode::CONFLICT, conflict.to_string())
            } else if let Some(not_found) = err.downcast_ref::<ApprovalBatchNotFoundError>() {
                err_resp(StatusCode::NOT_FOUND, not_found.to_string())
            } else {
                bad_request_err(err)
            }
        })?;
    Ok(Json(resp))
}

async fn reject_batch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<RejectBatchQuery>,
) -> ApiResult<serde_json::Value> {
    st.coord
        .reject_pending_batch(&id, q.mute)
        .await
        .map_err(|err| {
            if let Some(conflict) = err.downcast_ref::<ApprovalBatchInFlightError>() {
                err_resp(StatusCode::CONFLICT, conflict.to_string())
            } else {
                internal_err(err)
            }
        })?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
#[path = "tests/tasks.rs"]
mod tests;
