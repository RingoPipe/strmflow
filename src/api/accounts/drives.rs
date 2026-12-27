use crate::api::services::accounts::{
    sanitize_upstream_error_snippet, update_account_drive_roles_service,
};
use crate::api::{bad_request_err, err_resp, internal_err, service_err, ApiResult, ApiState};
use crate::models::mask_email;
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
pub(super) struct UpdateAccountDriveRolesReq {
    pub admin_account_id: String,
    pub drive_ids: Vec<String>,
    /// "reader" | "commenter" | "writer" | "fileOrganizer" | "organizer" | "remove"
    pub role: String,
}

pub(super) async fn update_account_drive_roles(
    State(st): State<ApiState>,
    AxumPath(target_id): AxumPath<String>,
    Json(req): Json<UpdateAccountDriveRolesReq>,
) -> ApiResult<serde_json::Value> {
    let target_id = target_id.trim();
    if target_id.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "账号 ID 不能为空"));
    }
    let outcome = update_account_drive_roles_service(
        &st.coord,
        target_id,
        &req.admin_account_id,
        &req.drive_ids,
        &req.role,
    )
    .await
    .map_err(service_err)?;

    Ok(Json(json!({
        "target_account_id": outcome.target_account_id,
        "target_email": outcome.target_email,
        "role": outcome.role,
        "results": outcome.results,
    })))
}

pub(super) async fn discover_drives(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let id = id.trim();
    if id.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "账号 ID 不能为空"));
    }
    let acc = st
        .coord
        .db
        .get_account(id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "账号不存在"))?;
    let email = st
        .coord
        .gdrive
        .auth()
        .fetch_account_email(&acc)
        .await
        .map_err(|e| bad_request_err(sanitize_upstream_error_snippet(&e.to_string())))?;
    let shared_drives = st
        .coord
        .gdrive
        .drive()
        .list_accessible_shared_drives(&acc)
        .await
        .map_err(|e| bad_request_err(sanitize_upstream_error_snippet(&e.to_string())))?;
    Ok(Json(json!({
        "email": mask_email(&email),
        "shared_drives": shared_drives
    })))
}
