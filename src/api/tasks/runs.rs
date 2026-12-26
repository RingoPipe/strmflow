use crate::api::{bad_request_err, err_resp, internal_err, ApiResult, ApiState};
use crate::models::{
    DuplicateStrmPolicy, SyncExecutionStats, SyncTriggerMode, TaskRunJobOutcome,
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

pub(super) async fn run_task_now(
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
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "同步任务不存在"))?;
    match req.mode {
        SyncTriggerMode::IncrementalApi | SyncTriggerMode::RealtimeWebhook => {
            let drive = st
                .coord
                .db
                .get_drive(&task.drive_id)
                .await
                .map_err(internal_err)?
                .ok_or_else(|| bad_request_err(format!("网盘不存在: {}", task.drive_id)))?;
            if !drive
                .provider_type
                .capabilities()
                .supports_incremental_cursor
            {
                return Err(bad_request_err(
                    "当前网盘源类型不支持增量游标同步，请使用全量目录树同步",
                ));
            }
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
                    .ok_or_else(|| bad_request_err(format!("网盘不存在: {}", task.drive_id)))?;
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

pub(super) async fn start_task_run(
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
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "同步任务不存在"))?;
    if matches!(
        req.mode,
        SyncTriggerMode::IncrementalApi | SyncTriggerMode::RealtimeWebhook
    ) {
        let drive = st
            .coord
            .db
            .get_drive(&task.drive_id)
            .await
            .map_err(internal_err)?
            .ok_or_else(|| bad_request_err(format!("网盘不存在: {}", task.drive_id)))?;
        if !drive
            .provider_type
            .capabilities()
            .supports_incremental_cursor
        {
            return Err(bad_request_err(
                "当前网盘源类型不支持增量游标同步，请使用全量目录树同步",
            ));
        }
    }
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

pub(super) async fn get_task_run_status(
    State(st): State<ApiState>,
    AxumPath(job_id): AxumPath<String>,
) -> ApiResult<TaskRunJobOutcome> {
    let outcome = st
        .coord
        .get_task_run_outcome(&job_id)
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "任务运行记录不存在"))?;
    Ok(Json(outcome))
}
