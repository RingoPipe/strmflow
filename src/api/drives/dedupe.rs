use crate::api::{bad_request_err, err_resp, internal_err, ApiResult, ApiState};
use crate::models::{DriveDedupeOptions, DriveDedupeReport, DriveDuplicatesSummary};
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};

pub(super) async fn inspect_drive_duplicates(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<DriveDuplicatesSummary> {
    let summary = st
        .coord
        .db
        .run_blocking(move |db| {
            let Some(drive) = db.get_drive(&id)? else {
                return Ok(None);
            };
            let account_read_only = db
                .get_account(&drive.account_id)?
                .map(|a| a.read_only_lock)
                .unwrap_or(true);
            let summary = db.inspect_duplicate_siblings_summary(&id, account_read_only)?;
            Ok(Some(summary))
        })
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "网盘不存在"))?;
    Ok(Json(summary))
}

pub(super) async fn run_drive_dedupe(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(opts): Json<DriveDedupeOptions>,
) -> ApiResult<DriveDedupeReport> {
    let drive = st
        .coord
        .db
        .get_drive(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "网盘不存在"))?;
    if !drive.provider_type.capabilities().supports_cloud_dedupe {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "当前网盘来源不支持云端整合去重",
        ));
    }
    let report = st
        .coord
        .reconcile_drive_duplicates(&id, &opts)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(report))
}

pub(super) async fn start_drive_dedupe(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(opts): Json<DriveDedupeOptions>,
) -> ApiResult<serde_json::Value> {
    let drive = st
        .coord
        .db
        .get_drive(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "网盘不存在"))?;
    if !drive.provider_type.capabilities().supports_cloud_dedupe {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "当前网盘来源不支持云端整合去重",
        ));
    }
    let started = st
        .coord
        .spawn_reconcile_drive_duplicates(&id, opts)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(serde_json::json!({
        "started": started,
        "message": if started {
            "已启动后台批量整合去重任务，可在顶部进度条查看实时进度或随时停止"
        } else {
            "该网盘已有正在运行的批量整合去重任务"
        }
    })))
}
