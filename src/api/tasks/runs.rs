use super::task_internal_err;
use super::validation::validate_resource_id;
use crate::api::{bad_request_err, err_resp, fm_err, ApiResult, ApiState};
use crate::filemanager;
use crate::models::{
    DuplicateStrmPolicy, SyncExecutionStats, SyncTask, SyncTriggerMode, TaskRunJobOutcome,
    TaskRunStartResponse,
};
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) struct RunTaskReq {
    pub mode: SyncTriggerMode,
    #[serde(default)]
    pub refresh_tree_first: bool,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub duplicate_policy: DuplicateStrmPolicy,
}

async fn validate_task_run_target(
    st: &ApiState,
    task: &SyncTask,
    mode: SyncTriggerMode,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if mode == SyncTriggerMode::FullLocal {
        return Ok(());
    }
    let drive_id = task.drive_id.trim();
    if drive_id.is_empty() {
        return Err(bad_request_err("任务未关联有效网盘"));
    }
    let drive = st
        .coord
        .db
        .get_drive(drive_id)
        .await
        .map_err(task_internal_err)?
        .ok_or_else(|| bad_request_err(format!("网盘不存在: {}", drive_id)))?;
    if matches!(
        mode,
        SyncTriggerMode::IncrementalApi | SyncTriggerMode::RealtimeWebhook
    ) && !drive
        .provider_type
        .capabilities()
        .supports_incremental_cursor
    {
        return Err(bad_request_err(
            "当前网盘源类型不支持增量游标同步，请使用全量目录树同步",
        ));
    }
    Ok(())
}

fn map_task_run_err(err: anyhow::Error) -> (StatusCode, Json<serde_json::Value>) {
    let msg = err.to_string();
    if msg.contains("服务正在关闭") {
        err_resp(StatusCode::SERVICE_UNAVAILABLE, msg)
    } else if filemanager::is_access_denied_error(&msg) {
        fm_err(err)
    } else {
        task_internal_err(err)
    }
}

pub(super) async fn run_task_now(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<RunTaskReq>,
) -> ApiResult<SyncExecutionStats> {
    let id = validate_resource_id("task_id", &id)?;
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "服务正在关闭，无法启动同步任务",
        ));
    }
    let task = st
        .coord
        .db
        .get_task(&id)
        .await
        .map_err(task_internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "同步任务不存在"))?;
    validate_task_run_target(&st, &task, req.mode).await?;

    match req.mode {
        SyncTriggerMode::IncrementalApi | SyncTriggerMode::RealtimeWebhook => {
            let mut list = st
                .coord
                .run_drive_incremental_sync(&task.drive_id, "TaskIncremental", req.dry_run)
                .await
                .map_err(map_task_run_err)?;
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
                .map_err(map_task_run_err)?;
            Ok(Json(rep))
        }
    }
}

pub(super) async fn start_task_run(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<RunTaskReq>,
) -> ApiResult<TaskRunStartResponse> {
    let id = validate_resource_id("task_id", &id)?;
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "服务正在关闭，无法启动同步任务",
        ));
    }
    let task = st
        .coord
        .db
        .get_task(&id)
        .await
        .map_err(task_internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "同步任务不存在"))?;
    validate_task_run_target(&st, &task, req.mode).await?;
    let resp = st
        .coord
        .spawn_task_run(
            &task,
            req.mode,
            req.refresh_tree_first,
            req.dry_run,
            req.duplicate_policy,
        )
        .map_err(map_task_run_err)?;
    Ok(Json(resp))
}

pub(super) async fn get_task_run_status(
    State(st): State<ApiState>,
    AxumPath(job_id): AxumPath<String>,
) -> ApiResult<TaskRunJobOutcome> {
    let job_id = validate_resource_id("job_id", &job_id)?;
    let outcome = st
        .coord
        .get_task_run_outcome(&job_id)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "任务运行记录不存在"))?;
    Ok(Json(outcome))
}
