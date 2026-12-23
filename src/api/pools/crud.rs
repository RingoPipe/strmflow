use super::super::{err_resp, internal_err, ApiResult, ApiState};
use crate::models::{AccountPool, PoolScheduleStrategy};
use axum::{
    extract::{Path as AxumPath, Query, State},
    http::StatusCode,
    Json,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

#[derive(Deserialize)]
pub(super) struct UpsertPoolReq {
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub account_ids: Vec<String>,
    #[serde(default)]
    pub strategy: PoolScheduleStrategy,
    #[serde(default = "default_pool_conc_api")]
    pub max_concurrency: usize,
    #[serde(default = "default_pool_cd_api")]
    pub cooldown_base_secs: u64,
}

fn default_pool_conc_api() -> usize {
    4
}

fn default_pool_cd_api() -> u64 {
    15
}

#[derive(Deserialize, Default)]
pub(super) struct DeletePoolQuery {
    #[serde(default)]
    pub delete_sa_members: bool,
}

pub(super) async fn list_pools(State(st): State<ApiState>) -> ApiResult<serde_json::Value> {
    let (pools, accts, drive_roles) = st
        .coord
        .db
        .run_blocking(|db| {
            let pools = db.list_pools()?;
            let accts = db.list_accounts()?;
            let drive_roles = db.list_account_drive_roles().unwrap_or_default();
            Ok((pools, accts, drive_roles))
        })
        .await
        .map_err(internal_err)?;
    let health = st.coord.gdrive.pool().get_account_health_snapshots(&accts);
    Ok(Json(json!({
        "pools": pools,
        "health": health,
        "drive_roles": drive_roles,
    })))
}

async fn save_pool_inner(
    st: &ApiState,
    id_opt: Option<String>,
    req: UpsertPoolReq,
) -> ApiResult<AccountPool> {
    let name = req.name.trim();
    if name.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "请填写号池名称"));
    }
    let existing = if let Some(pid) = id_opt.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        st.coord.db.get_pool(pid).await.map_err(internal_err)?
    } else {
        None
    };
    let mut dedup_ids = Vec::new();
    for aid in req.account_ids {
        let a = aid.trim().to_string();
        if !a.is_empty() && !dedup_ids.contains(&a) {
            dedup_ids.push(a);
        }
    }
    let pool = AccountPool {
        id: existing
            .as_ref()
            .map(|e| e.id.clone())
            .or_else(|| {
                id_opt
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| format!("pool-{}", Uuid::new_v4().simple())),
        name: name.to_string(),
        description: req.description.trim().to_string(),
        account_ids: dedup_ids,
        strategy: req.strategy,
        max_concurrency: req.max_concurrency,
        cooldown_base_secs: req.cooldown_base_secs.clamp(5, 600),
        created_at: existing.map(|e| e.created_at).unwrap_or_else(Utc::now),
    };
    st.coord.db.upsert_pool(&pool).await.map_err(internal_err)?;
    st.coord.emit_log(
        "INFO",
        "AccountPool",
        format!(
            "已保存号池 '{}'（{} 个账号，策略 {:?}）",
            pool.name,
            pool.account_ids.len(),
            pool.strategy
        ),
    );
    Ok(Json(pool))
}

pub(super) async fn upsert_pool(
    State(st): State<ApiState>,
    Json(req): Json<UpsertPoolReq>,
) -> ApiResult<AccountPool> {
    let id = req.id.clone();
    save_pool_inner(&st, id, req).await
}

pub(super) async fn upsert_pool_by_id(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<UpsertPoolReq>,
) -> ApiResult<AccountPool> {
    save_pool_inner(&st, Some(id), req).await
}

pub(super) async fn delete_pool(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<DeletePoolQuery>,
) -> ApiResult<serde_json::Value> {
    let pid = id.trim();
    st.coord
        .db
        .get_pool(pid)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "号池不存在"))?;
    let (deleted_sa_count, unbound_drives) = st
        .sa_provision()
        .delete_pool_with_options(pid, q.delete_sa_members)
        .await
        .map_err(internal_err)?;
    Ok(Json(json!({
        "ok": true,
        "deleted_sa_count": deleted_sa_count,
        "unbound_drives": unbound_drives,
    })))
}
