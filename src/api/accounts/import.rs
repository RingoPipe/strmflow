use super::default_true_fn;
use crate::api::services::accounts::{
    import_rclone_conf_service, import_service_accounts_service, ImportRcloneConfInput,
    ImportServiceAccountsInput,
};
use crate::api::{service_err, ApiResult, ApiState};
use axum::{extract::State, Json};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
pub(super) struct ImportRcloneConfReq {
    pub rclone_conf: String,
    #[serde(default = "default_true_fn")]
    pub read_only_lock: bool,
    #[serde(default = "default_true_fn")]
    pub auto_add_team_drives: bool,
}

pub(super) async fn import_rclone_conf(
    State(st): State<ApiState>,
    Json(req): Json<ImportRcloneConfReq>,
) -> ApiResult<serde_json::Value> {
    let outcome = import_rclone_conf_service(
        &st.coord,
        ImportRcloneConfInput {
            rclone_conf: req.rclone_conf,
            read_only_lock: req.read_only_lock,
            auto_add_team_drives: req.auto_add_team_drives,
        },
    )
    .await
    .map_err(service_err)?;

    Ok(Json(json!({
        "accounts_added": outcome.accounts_added,
        "drives_added": outcome.drives_added
    })))
}

#[derive(Deserialize)]
pub(super) struct ImportSaReq {
    pub sa_json_text: String,
    #[serde(default)]
    pub name_prefix: String,
    #[serde(default = "default_true_fn")]
    pub read_only_lock: bool,
    #[serde(default)]
    pub qps_limit: Option<f64>,
    #[serde(default)]
    pub pool_id: String,
    #[serde(default)]
    pub new_pool_name: String,
}

pub(super) async fn import_service_accounts(
    State(st): State<ApiState>,
    Json(req): Json<ImportSaReq>,
) -> ApiResult<serde_json::Value> {
    let outcome = import_service_accounts_service(
        &st.coord,
        ImportServiceAccountsInput {
            sa_json_text: req.sa_json_text,
            name_prefix: req.name_prefix,
            read_only_lock: req.read_only_lock,
            qps_limit: req.qps_limit,
            pool_id: req.pool_id,
            new_pool_name: req.new_pool_name,
        },
    )
    .await
    .map_err(service_err)?;

    Ok(Json(json!({
        "created": outcome.created,
        "updated": outcome.updated,
        "account_ids": outcome.account_ids,
        "pool_id": outcome.pool_id,
    })))
}
