use super::{
    drive_action_err, drive_internal_err, validate_drive_id, validate_optional_identifier,
    MAX_NODE_ID_CHARS,
};
use crate::api::{bad_request_err, err_resp, ApiResult, ApiState};
use crate::models::{CloudProviderType, DriveRecord, SyncExecutionStats};
use axum::{
    extract::{Path as AxumPath, Query, State},
    http::StatusCode,
    Json,
};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;
use std::sync::OnceLock;

static IN_FLIGHT_PULL_STARTS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn pull_start_registry() -> &'static Mutex<HashSet<String>> {
    IN_FLIGHT_PULL_STARTS.get_or_init(|| Mutex::new(HashSet::new()))
}

struct PullTreeStartGuard {
    drive_id: String,
}

impl PullTreeStartGuard {
    fn try_acquire(drive_id: &str) -> Option<Self> {
        let mut set = pull_start_registry().lock();
        if !set.insert(drive_id.to_string()) {
            return None;
        }
        Some(Self {
            drive_id: drive_id.to_string(),
        })
    }
}

impl Drop for PullTreeStartGuard {
    fn drop(&mut self) {
        pull_start_registry().lock().remove(&self.drive_id);
    }
}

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
    let drive_id = validate_drive_id(&id)?;
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "服务正在关闭，无法启动全量拉树",
        ));
    }
    let drive = st
        .coord
        .db
        .get_drive(drive_id)
        .await
        .map_err(drive_internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "网盘不存在"))?;
    let continue_round = q.continue_calibrate && !q.recalibrate;
    let Some(_start_guard) = PullTreeStartGuard::try_acquire(drive_id) else {
        return Ok(Json(json!({
            "started": false,
            "recalibrate": q.recalibrate,
            "continue_calibrate": continue_round,
            "message": "该网盘已在全量拉取目录树中，请勿重复启动"
        })));
    };
    if st.coord.has_active_job("tree_pull", drive_id) {
        return Ok(Json(json!({
            "started": false,
            "recalibrate": q.recalibrate,
            "continue_calibrate": continue_round,
            "message": "该网盘已在全量拉取目录树中，请勿重复启动"
        })));
    }
    if q.recalibrate && !drive.is_openlist() {
        st.coord
            .db
            .reset_drive_calibration(drive_id)
            .await
            .map_err(drive_internal_err)?;
    }
    let started = st
        .coord
        .spawn_pull_drive_full_tree_ex(drive_id, continue_round)
        .await
        .map_err(drive_action_err)?;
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
    let drive_id = validate_drive_id(&id)?.to_string();
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "服务正在关闭，无法重置探顶并发",
        ));
    }
    let _start_guard = PullTreeStartGuard::try_acquire(&drive_id).ok_or_else(|| {
        err_resp(
            StatusCode::CONFLICT,
            "该网盘正在启动全量拉树，请稍后再重置探顶并发",
        )
    })?;
    if st.coord.has_active_job("tree_pull", &drive_id) {
        return Err(err_resp(
            StatusCode::CONFLICT,
            "该网盘正在执行全量拉树，无法重置探顶并发",
        ));
    }
    let existing = st
        .coord
        .db
        .get_drive(&drive_id)
        .await
        .map_err(drive_internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "网盘不存在"))?;
    if existing.provider_type != CloudProviderType::GoogleDrive {
        return Err(bad_request_err("当前网盘源类型不支持拉树并发探顶校对"));
    }
    let drive = st
        .coord
        .db
        .run_blocking_write(move |db| {
            db.reset_drive_calibration(&drive_id)?;
            db.get_drive(&drive_id)
        })
        .await
        .map_err(drive_internal_err)?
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
    let drive_id = validate_drive_id(&id)?;
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "服务正在关闭，无法执行增量同步",
        ));
    }
    let drive = st
        .coord
        .db
        .get_drive(drive_id)
        .await
        .map_err(drive_internal_err)?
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
        .run_drive_incremental_sync(drive_id, "ManualIncremental", q.dry_run)
        .await
        .map_err(drive_action_err)?;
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
    let drive_id = validate_drive_id(&id)?.to_string();
    let trimmed_parent =
        validate_optional_identifier(&q.parent_id, MAX_NODE_ID_CHARS, "父节点 ID")?;
    let target_pid = if trimmed_parent.is_empty() {
        drive_id.clone()
    } else {
        trimmed_parent.to_string()
    };
    let target_pid_for_db = target_pid.clone();
    let (current_path, children) = st
        .coord
        .db
        .run_blocking(move |db| {
            let Some(_drive) = db.get_drive(&drive_id)? else {
                return Ok(None);
            };
            let belongs_to_drive = if target_pid_for_db == drive_id {
                true
            } else {
                db.get_node(&target_pid_for_db)?
                    .is_some_and(|node| node.drive_id == drive_id)
            };
            if !belongs_to_drive {
                return Ok(Some(("/".to_string(), Vec::new())));
            }
            let current_path = db
                .resolve_node_path(&target_pid_for_db)?
                .unwrap_or_else(|| "/".to_string());
            let children = db.browse_children(&drive_id, &target_pid_for_db)?;
            Ok(Some((current_path, children)))
        })
        .await
        .map_err(drive_internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "网盘不存在"))?;
    Ok(Json(json!({
        "parent_id": target_pid,
        "current_path": current_path,
        "items": children
    })))
}
