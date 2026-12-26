use super::default_true_fn;
use crate::api::config::redact_account;
use crate::api::drives::stop_cleared_watch_targets;
use crate::api::services::accounts::{upsert_account_service, UpsertAccountInput};
use crate::api::{err_resp, internal_err, service_err, ApiResult, ApiState};
use crate::models::*;
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
pub(super) struct UpsertAccountReq {
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub auth_type: Option<GoogleAuthType>,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default)]
    pub sa_private_key: String,
    #[serde(default)]
    pub qps_limit: Option<f64>,
    #[serde(default = "default_true_fn")]
    pub enabled: bool,
    #[serde(default)]
    pub read_only_lock: Option<bool>,
}

pub(super) async fn list_accounts(State(st): State<ApiState>) -> ApiResult<Vec<GoogleAccount>> {
    let list = st
        .coord
        .db
        .list_accounts()
        .await
        .map_err(internal_err)?
        .into_iter()
        .map(redact_account)
        .collect();
    Ok(Json(list))
}

pub(super) async fn upsert_account(
    State(st): State<ApiState>,
    Json(req): Json<UpsertAccountReq>,
) -> ApiResult<GoogleAccount> {
    let acc = upsert_account_service(
        &st.coord,
        UpsertAccountInput {
            id: req.id,
            name: req.name,
            auth_type: req.auth_type,
            client_id: req.client_id,
            client_secret: req.client_secret,
            refresh_token: req.refresh_token,
            sa_private_key: req.sa_private_key,
            qps_limit: req.qps_limit,
            enabled: req.enabled,
            read_only_lock: req.read_only_lock,
        },
    )
    .await
    .map_err(service_err)?;
    Ok(Json(redact_account(acc)))
}

pub(super) async fn delete_account(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let id = id.trim();
    if id.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "账号 ID 不能为空"));
    }
    let cleared_watches = st.coord.db.delete_account(id).await.map_err(internal_err)?;
    stop_cleared_watch_targets(&st.coord, &cleared_watches).await;
    st.coord.gdrive.invalidate_account_cache(id);
    Ok(Json(json!({ "ok": true })))
}
