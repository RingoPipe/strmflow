use super::{
    drive_action_err, drive_internal_err, validate_drive_id, validate_optional_identifier,
    MAX_DEDUPE_CONCURRENCY, MAX_DRIVE_IDENTIFIER_CHARS, MAX_PATH_PREFIX_CHARS,
};
use crate::api::{err_resp, ApiResult, ApiState};
use crate::models::{DriveDedupeOptions, DriveDedupeReport, DriveDuplicatesSummary};
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};

fn validate_dedupe_options(
    opts: &mut DriveDedupeOptions,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    let prefix = opts.path_prefix.trim();
    if prefix.chars().count() > MAX_PATH_PREFIX_CHARS
        || prefix.chars().any(char::is_control)
        || prefix.contains('\\')
        || prefix.split('/').any(|seg| seg == "..")
    {
        return Err(err_resp(StatusCode::BAD_REQUEST, "去重路径前缀格式无效"));
    }
    opts.path_prefix = prefix.to_string();
    opts.write_pool_id = validate_optional_identifier(
        &opts.write_pool_id,
        MAX_DRIVE_IDENTIFIER_CHARS,
        "写入号池 ID",
    )?
    .to_string();
    if opts.concurrency > MAX_DEDUPE_CONCURRENCY {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("去重并发数不能超过 {MAX_DEDUPE_CONCURRENCY}"),
        ));
    }
    Ok(())
}

async fn ensure_dedupe_capable_drive(
    st: &ApiState,
    drive_id: &str,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    let drive = st
        .coord
        .db
        .get_drive(drive_id)
        .await
        .map_err(drive_internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "网盘不存在"))?;
    if !drive.provider_type.capabilities().supports_cloud_dedupe {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "当前网盘来源不支持云端整合去重",
        ));
    }
    Ok(())
}

pub(super) async fn inspect_drive_duplicates(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<DriveDuplicatesSummary> {
    let drive_id = validate_drive_id(&id)?.to_string();
    let summary = st
        .coord
        .db
        .run_blocking(move |db| {
            let Some(drive) = db.get_drive(&drive_id)? else {
                return Ok(None);
            };
            let account_read_only = db
                .get_account(&drive.account_id)?
                .map(|a| a.read_only_lock)
                .unwrap_or(true);
            let summary = db.inspect_duplicate_siblings_summary(&drive_id, account_read_only)?;
            Ok(Some(summary))
        })
        .await
        .map_err(drive_internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "网盘不存在"))?;
    Ok(Json(summary))
}

pub(super) async fn run_drive_dedupe(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(mut opts): Json<DriveDedupeOptions>,
) -> ApiResult<DriveDedupeReport> {
    let drive_id = validate_drive_id(&id)?;
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "服务正在关闭，无法执行去重任务",
        ));
    }
    validate_dedupe_options(&mut opts)?;
    ensure_dedupe_capable_drive(&st, drive_id).await?;
    let report = st
        .coord
        .reconcile_drive_duplicates(drive_id, &opts)
        .await
        .map_err(drive_action_err)?;
    Ok(Json(report))
}

pub(super) async fn start_drive_dedupe(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(mut opts): Json<DriveDedupeOptions>,
) -> ApiResult<serde_json::Value> {
    let drive_id = validate_drive_id(&id)?;
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "服务正在关闭，无法启动去重任务",
        ));
    }
    validate_dedupe_options(&mut opts)?;
    ensure_dedupe_capable_drive(&st, drive_id).await?;
    let started = st
        .coord
        .spawn_reconcile_drive_duplicates(drive_id, opts)
        .await
        .map_err(drive_action_err)?;
    Ok(Json(serde_json::json!({
        "started": started,
        "message": if started {
            "已启动后台批量整合去重任务，可在顶部进度条查看实时进度或随时停止"
        } else {
            "该网盘已有正在运行的批量整合去重任务"
        }
    })))
}
