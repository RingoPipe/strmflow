use crate::api::{bad_request_err, err_resp, internal_err, ApiResult, ApiState};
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

pub(super) async fn list_approvals(
    State(st): State<ApiState>,
) -> ApiResult<Vec<PendingApprovalBatch>> {
    Ok(Json(
        st.coord
            .db
            .list_pending_approvals()
            .await
            .map_err(internal_err)?,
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

pub(super) async fn approve_batch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    body: Option<Json<ApproveBatchReq>>,
) -> ApiResult<SyncExecutionStats> {
    let (selected_keys, merge_target_overrides) = match body {
        Some(Json(req)) => (req.selected_keys, req.merge_target_overrides),
        None => (None, None),
    };
    let is_media_migration = st
        .coord
        .db
        .get_pending_approval(&id)
        .await
        .ok()
        .flatten()
        .is_some_and(|b| b.kind == ApprovalBatchKind::MediaMigration);
    let rep = if is_media_migration {
        crate::media_catalog::approve_media_migration_batch(
            &st.coord,
            &id,
            selected_keys,
            merge_target_overrides,
        )
        .await
        .map_err(bad_request_err)?
    } else {
        st.coord
            .approve_pending_batch_with_selection(&id, selected_keys)
            .await
            .map_err(bad_request_err)?
    };
    Ok(Json(rep))
}

pub(super) async fn start_approve_batch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    body: Option<Json<ApproveBatchReq>>,
) -> ApiResult<TaskRunStartResponse> {
    let (selected_keys, merge_target_overrides) = match body {
        Some(Json(req)) => (req.selected_keys, req.merge_target_overrides),
        None => (None, None),
    };
    let is_media_migration = st
        .coord
        .db
        .get_pending_approval(&id)
        .await
        .ok()
        .flatten()
        .is_some_and(|b| b.kind == ApprovalBatchKind::MediaMigration);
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
    let resp = res.map_err(|err| {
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

pub(super) async fn reject_batch(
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
