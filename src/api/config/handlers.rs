use super::redact_config;
use crate::api::services::config::put_config_service;
use crate::api::{internal_err, service_err, ApiResult, ApiState};
use crate::models::AppConfig;
use axum::{
    extract::{Query, State},
    Json,
};
use serde::Deserialize;

pub(super) async fn get_config(State(st): State<ApiState>) -> ApiResult<AppConfig> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    Ok(Json(redact_config(cfg)))
}

#[derive(Deserialize, Default)]
pub(super) struct PutConfigQuery {
    #[serde(default)]
    pub(super) restore: bool,
}

#[cfg(test)]
pub(super) async fn put_config(
    State(st): State<ApiState>,
    Json(incoming): Json<AppConfig>,
) -> ApiResult<AppConfig> {
    put_config_with_query(State(st), Query(PutConfigQuery::default()), Json(incoming)).await
}

pub(super) async fn put_config_with_query(
    State(st): State<ApiState>,
    Query(query): Query<PutConfigQuery>,
    Json(incoming): Json<AppConfig>,
) -> ApiResult<AppConfig> {
    let saved_cfg = put_config_service(&st, incoming, query.restore)
        .await
        .map_err(service_err)?;
    Ok(Json(redact_config(saved_cfg)))
}
