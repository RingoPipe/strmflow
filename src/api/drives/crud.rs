use super::watch::stop_cleared_watch_targets;
use crate::api::services::drives::{update_drive_remark_service, DriveUpdateInput};
use crate::api::{default_true_fn, internal_err, service_err, ApiResult, ApiState};
use crate::db::DriveMetadataUpsert;
use crate::models::DriveRecord;
use axum::{
    extract::{Path as AxumPath, State},
    Json,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
pub(super) struct CreateDriveReq {
    pub drive_id: String,
    pub account_id: String,
    #[serde(default)]
    pub watch_account_id: String,
    #[serde(default)]
    pub pool_id: String,
    pub drive_name: String,
    #[serde(default)]
    pub remark: String,
    #[serde(default = "default_true_fn")]
    pub is_team_drive: bool,
}

pub(super) async fn list_drives(State(st): State<ApiState>) -> ApiResult<Vec<DriveRecord>> {
    Ok(Json(st.coord.db.list_drives().await.map_err(internal_err)?))
}

pub(super) async fn upsert_drive(
    State(st): State<ApiState>,
    Json(req): Json<CreateDriveReq>,
) -> ApiResult<DriveRecord> {
    let rec = st
        .coord
        .db
        .upsert_drive_metadata(DriveMetadataUpsert {
            drive_id: req.drive_id.trim().to_string(),
            account_id: req.account_id.trim().to_string(),
            watch_account_id: req.watch_account_id.trim().to_string(),
            pool_id: req.pool_id.trim().to_string(),
            drive_name: req.drive_name.trim().to_string(),
            remark: req.remark.trim().to_string(),
            is_team_drive: req.is_team_drive,
        })
        .await
        .map_err(internal_err)?;
    Ok(Json(rec))
}

#[derive(Deserialize)]
pub(super) struct UpdateDriveRemarkReq {
    pub account_id: Option<String>,
    pub watch_account_id: Option<String>,
    pub pool_id: Option<String>,
    pub pull_concurrency_mode: Option<String>,
    pub pull_concurrency: Option<usize>,
    pub pull_stream_cap: Option<usize>,
    pub drive_name: Option<String>,
    pub remark: String,
}

pub(super) async fn update_drive_remark(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<UpdateDriveRemarkReq>,
) -> ApiResult<serde_json::Value> {
    let outcome = update_drive_remark_service(
        &st.coord,
        &id,
        DriveUpdateInput {
            account_id: req.account_id,
            watch_account_id: req.watch_account_id,
            pool_id: req.pool_id,
            pull_concurrency_mode: req.pull_concurrency_mode,
            pull_concurrency: req.pull_concurrency,
            pull_stream_cap: req.pull_stream_cap,
            drive_name: req.drive_name,
            remark: req.remark,
        },
    )
    .await
    .map_err(service_err)?;

    Ok(Json(json!({
        "drive": outcome.drive,
        "notice": outcome.notice
    })))
}

pub(super) async fn delete_drive(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let cleared_watch = st.coord.db.delete_drive(&id).await.map_err(internal_err)?;
    crate::engine::clear_watch_renewal_throttle(&st.coord, &id);
    st.coord.clear_watch_health(&id);
    if let Some(target) = cleared_watch {
        stop_cleared_watch_targets(&st.coord, &[target]).await;
    }
    Ok(Json(json!({ "ok": true })))
}
