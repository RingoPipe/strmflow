use super::validation::validate_resource_id;
use super::{looks_like_internal_err_msg, task_internal_err};
use crate::api::{bad_request_err, err_resp, ApiResult, ApiState};
use crate::engine::{ApprovalBatchInFlightError, ApprovalBatchNotFoundError};
use crate::models::{
    ApprovalBatchKind, PendingApprovalBatch, SyncExecutionStats, TaskRunStartResponse,
};
use axum::{
    extract::{Path as AxumPath, Query, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;

const MAX_APPROVAL_SELECTION_ITEMS: usize = 50_000;
const MAX_APPROVAL_ITEM_KEY_CHARS: usize = 1024;
const MAX_APPROVAL_OVERRIDE_TARGET_CHARS: usize = 2048;

pub(super) async fn list_approvals(
    State(st): State<ApiState>,
) -> ApiResult<Vec<PendingApprovalBatch>> {
    Ok(Json(
        st.coord
            .db
            .list_pending_approvals()
            .await
            .map_err(task_internal_err)?,
    ))
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct ApproveBatchReq {
    #[serde(default)]
    selected_keys: Option<Vec<String>>,
    #[serde(default)]
    merge_target_overrides: Option<HashMap<String, String>>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct RejectBatchQuery {
    #[serde(default)]
    mute: bool,
}

fn validate_approve_batch_req(
    selected_keys: Option<&[String]>,
    merge_target_overrides: Option<&HashMap<String, String>>,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if let Some(keys) = selected_keys {
        if keys.is_empty() {
            return Err(bad_request_err("selected_keys 不能为空数组"));
        }
        if keys.len() > MAX_APPROVAL_SELECTION_ITEMS {
            return Err(bad_request_err(format!(
                "selected_keys 数量不能超过 {}",
                MAX_APPROVAL_SELECTION_ITEMS
            )));
        }
        for key in keys {
            let trimmed = key.trim();
            if trimmed.is_empty()
                || trimmed.chars().count() > MAX_APPROVAL_ITEM_KEY_CHARS
                || key.contains('\0')
                || key.chars().any(char::is_control)
            {
                return Err(bad_request_err("selected_keys 包含无效或非法控制字符项"));
            }
        }
    }
    if let Some(overrides) = merge_target_overrides {
        if overrides.len() > MAX_APPROVAL_SELECTION_ITEMS {
            return Err(bad_request_err(format!(
                "merge_target_overrides 数量不能超过 {}",
                MAX_APPROVAL_SELECTION_ITEMS
            )));
        }
        for (key, target) in overrides {
            if key.trim().is_empty()
                || key.trim().chars().count() > MAX_APPROVAL_ITEM_KEY_CHARS
                || target.chars().count() > MAX_APPROVAL_OVERRIDE_TARGET_CHARS
                || key.contains('\0')
                || key.chars().any(char::is_control)
                || target.contains('\0')
                || target.chars().any(char::is_control)
            {
                return Err(bad_request_err(
                    "merge_target_overrides 包含无效键或非法控制字符",
                ));
            }
        }
    }
    Ok(())
}

fn validate_batch_kind_preconditions(
    batch: Option<&PendingApprovalBatch>,
    merge_target_overrides: Option<&HashMap<String, String>>,
) -> Result<bool, (StatusCode, Json<serde_json::Value>)> {
    let is_media_migration = batch.is_some_and(|b| b.kind == ApprovalBatchKind::MediaMigration);
    if batch.is_some()
        && !is_media_migration
        && merge_target_overrides.is_some_and(|m| !m.is_empty())
    {
        return Err(bad_request_err(
            "仅媒体迁移审批支持 merge_target_overrides 参数",
        ));
    }
    Ok(is_media_migration)
}

fn map_approval_err(
    err: anyhow::Error,
    map_not_found: bool,
) -> (StatusCode, Json<serde_json::Value>) {
    if let Some(conflict) = err.downcast_ref::<ApprovalBatchInFlightError>() {
        return err_resp(StatusCode::CONFLICT, conflict.to_string());
    }
    if map_not_found {
        if let Some(not_found) = err.downcast_ref::<ApprovalBatchNotFoundError>() {
            return err_resp(StatusCode::NOT_FOUND, not_found.to_string());
        }
    }
    let msg = err.to_string();
    if msg.contains("服务正在关闭") {
        err_resp(StatusCode::SERVICE_UNAVAILABLE, msg)
    } else if msg.contains("正在执行中") {
        err_resp(StatusCode::CONFLICT, msg)
    } else if looks_like_internal_err_msg(&msg) {
        task_internal_err(err)
    } else {
        bad_request_err(err)
    }
}

pub(super) async fn approve_batch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    body: Option<Json<ApproveBatchReq>>,
) -> ApiResult<SyncExecutionStats> {
    let id = validate_resource_id("approval_id", &id)?;
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "服务正在关闭，无法执行审批任务",
        ));
    }
    let (selected_keys, merge_target_overrides) = match body {
        Some(Json(req)) => (req.selected_keys, req.merge_target_overrides),
        None => (None, None),
    };
    validate_approve_batch_req(selected_keys.as_deref(), merge_target_overrides.as_ref())?;
    let batch = st
        .coord
        .db
        .get_pending_approval(&id)
        .await
        .map_err(task_internal_err)?;
    let is_media_migration =
        validate_batch_kind_preconditions(batch.as_ref(), merge_target_overrides.as_ref())?;
    let res = if is_media_migration {
        crate::media_catalog::approve_media_migration_batch(
            &st.coord,
            &id,
            selected_keys,
            merge_target_overrides,
        )
        .await
    } else {
        st.coord
            .approve_pending_batch_with_selection(&id, selected_keys)
            .await
    };
    let rep = res.map_err(|err| map_approval_err(err, false))?;
    Ok(Json(rep))
}

pub(super) async fn start_approve_batch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    body: Option<Json<ApproveBatchReq>>,
) -> ApiResult<TaskRunStartResponse> {
    let id = validate_resource_id("approval_id", &id)?;
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "服务正在关闭，无法启动审批任务",
        ));
    }
    let (selected_keys, merge_target_overrides) = match body {
        Some(Json(req)) => (req.selected_keys, req.merge_target_overrides),
        None => (None, None),
    };
    validate_approve_batch_req(selected_keys.as_deref(), merge_target_overrides.as_ref())?;
    let batch = st
        .coord
        .db
        .get_pending_approval(&id)
        .await
        .map_err(task_internal_err)?;
    let is_media_migration =
        validate_batch_kind_preconditions(batch.as_ref(), merge_target_overrides.as_ref())?;
    let res = if is_media_migration {
        crate::media_catalog::spawn_approve_media_migration_batch(
            &st.coord,
            &id,
            selected_keys,
            merge_target_overrides,
        )
        .await
    } else {
        st.coord
            .spawn_approve_pending_batch_with_selection(&id, selected_keys)
            .await
    };
    let resp = res.map_err(|err| map_approval_err(err, true))?;
    Ok(Json(resp))
}

pub(super) async fn reject_batch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<RejectBatchQuery>,
) -> ApiResult<serde_json::Value> {
    let id = validate_resource_id("approval_id", &id)?;
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "服务正在关闭，无法驳回审批批次",
        ));
    }
    st.coord
        .reject_pending_batch(&id, q.mute)
        .await
        .map_err(|err| {
            if let Some(conflict) = err.downcast_ref::<ApprovalBatchInFlightError>() {
                err_resp(StatusCode::CONFLICT, conflict.to_string())
            } else {
                task_internal_err(err)
            }
        })?;
    Ok(Json(json!({ "ok": true })))
}
