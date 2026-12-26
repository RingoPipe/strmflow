use crate::api::{bad_request_err, err_resp, internal_err, ApiResult, ApiState};
use crate::models::{CloudProviderType, DriveRecord, SyncExecutionStats};
use axum::{
    extract::{Path as AxumPath, Query, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
pub(super) struct PullTreeQuery {
    #[serde(default)]
    recalibrate: bool,
    #[serde(default)]
    continue_calibrate: bool,
}

pub(super) async fn trigger_pull_tree(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<PullTreeQuery>,
) -> ApiResult<serde_json::Value> {
    let drive = st
        .coord
        .db
        .get_drive(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "网盘不存在"))?;
    if q.recalibrate && !drive.is_openlist() {
        st.coord
            .db
            .reset_drive_calibration(&id)
            .await
            .map_err(internal_err)?;
    }
    let continue_round = q.continue_calibrate && !q.recalibrate;
    let started = st
        .coord
        .spawn_pull_drive_full_tree_ex(&id, continue_round)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(json!({
        "started": started,
        "recalibrate": q.recalibrate,
        "continue_calibrate": continue_round,
        "message": if started {
            if q.recalibrate {
                "已重置流数并在后台启动快速探顶校对拉树"
            } else if continue_round {
                "已在后台启动下一轮续探：直接从当前已验证流数起步向上探顶"
            } else {
                "全量目录树拉取已在后台启动，可在网盘页或运行日志查看实时进度"
            }
        } else {
            "该网盘已在全量拉取目录树中，请勿重复启动"
        }
    })))
}

pub(super) async fn recalibrate_drive(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<DriveRecord> {
    let existing = st
        .coord
        .db
        .get_drive(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "网盘不存在"))?;
    if existing.provider_type != CloudProviderType::GoogleDrive {
        return Err(bad_request_err("当前网盘源类型不支持拉树并发探顶校对"));
    }
    let drive = st
        .coord
        .db
        .run_blocking_write(move |db| {
            db.reset_drive_calibration(&id)?;
            db.get_drive(&id)
        })
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "网盘不存在"))?;
    st.coord.emit_log(
        "INFO",
        "Drive",
        format!(
            "已重置网盘 '{}' 的探顶锁定并发，下次全量拉树将重新自动校对",
            drive.drive_name
        ),
    );
    Ok(Json(drive.redacted_for_api()))
}

#[derive(Deserialize)]
pub(super) struct DryRunQuery {
    #[serde(default)]
    dry_run: bool,
}

pub(super) async fn trigger_drive_incremental(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<DryRunQuery>,
) -> ApiResult<Vec<SyncExecutionStats>> {
    let drive = st
        .coord
        .db
        .get_drive(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "网盘不存在"))?;
    if !drive
        .provider_type
        .capabilities()
        .supports_incremental_cursor
    {
        return Err(bad_request_err(
            "当前网盘源类型不支持增量游标同步，请使用全量拉取目录树",
        ));
    }
    let res = st
        .coord
        .run_drive_incremental_sync(&id, "ManualIncremental", q.dry_run)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(res))
}

#[derive(Deserialize)]
pub(super) struct BrowseQuery {
    #[serde(default)]
    parent_id: String,
}

pub(super) async fn browse_drive_tree(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<BrowseQuery>,
) -> ApiResult<serde_json::Value> {
    let target_pid = if q.parent_id.is_empty() {
        id.clone()
    } else {
        q.parent_id.clone()
    };
    let target_pid_for_db = target_pid.clone();
    let (current_path, children) = st
        .coord
        .db
        .run_blocking(move |db| {
            let current_path = db
                .resolve_node_path(&target_pid_for_db)?
                .unwrap_or_else(|| "/".to_string());
            let children = db.browse_children(&id, &target_pid_for_db)?;
            Ok((current_path, children))
        })
        .await
        .map_err(internal_err)?;
    Ok(Json(json!({
        "parent_id": target_pid,
        "current_path": current_path,
        "items": children
    })))
}
