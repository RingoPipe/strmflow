use super::super::{err_resp, internal_err, ApiResult, ApiState};
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};
use serde_json::json;

pub(super) async fn get_pool_sa_emails(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let (pool, emails) = st
        .coord
        .db
        .run_blocking(move |db| {
            let Some(pool) = db.get_pool(&id)? else {
                return Ok(None);
            };
            let mut emails = Vec::new();
            for aid in &pool.account_ids {
                if let Some(acc) = db.get_account(aid)? {
                    // Strictly export Service Account emails only (never personal OAuth emails or secrets)
                    if acc.is_service_account() && !acc.email.trim().is_empty() {
                        emails.push(acc.email.trim().to_string());
                    }
                }
            }
            Ok(Some((pool, emails)))
        })
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "号池不存在"))?;
    let chunks: Vec<Vec<String>> = emails.chunks(10).map(|c| c.to_vec()).collect();
    Ok(Json(json!({
        "pool_id": pool.id,
        "pool_name": pool.name,
        "count": emails.len(),
        "emails": emails,
        "chunks": chunks,
    })))
}
