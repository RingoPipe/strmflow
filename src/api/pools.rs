use super::{err_resp, internal_err, ApiResult, ApiState};
use crate::gdrive::GoogleDriveHub;
use crate::models::*;
use axum::{
    extract::{Path as AxumPath, Query, State},
    http::StatusCode,
    routing::{get, post, put},
    Json, Router,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use tokio::time::Instant;
use uuid::Uuid;

const POOL_ACCOUNT_TEST_CONCURRENCY: usize = 16;

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route("/pools", get(list_pools).post(upsert_pool))
        .route("/pools/:id", put(upsert_pool_by_id).delete(delete_pool))
        .route("/pools/:id/reset-health", post(reset_pool_health))
        .route("/pools/:id/test", post(test_pool_accounts))
        .route("/pools/:id/probe-roles", post(probe_pool_drive_roles))
        .route("/pools/:id/sa-emails", get(get_pool_sa_emails))
}

#[derive(Deserialize)]
struct UpsertPoolReq {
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

async fn list_pools(State(st): State<ApiState>) -> ApiResult<serde_json::Value> {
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
    let health = st.coord.gdrive.get_account_health_snapshots(&accts);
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

async fn upsert_pool(
    State(st): State<ApiState>,
    Json(req): Json<UpsertPoolReq>,
) -> ApiResult<AccountPool> {
    let id = req.id.clone();
    save_pool_inner(&st, id, req).await
}

async fn upsert_pool_by_id(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<UpsertPoolReq>,
) -> ApiResult<AccountPool> {
    save_pool_inner(&st, Some(id), req).await
}

#[derive(Deserialize, Default)]
struct DeletePoolQuery {
    #[serde(default)]
    pub delete_sa_members: bool,
}

async fn delete_pool(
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

async fn reset_pool_health(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let pool = st
        .coord
        .db
        .get_pool(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "号池不存在"))?;
    st.coord.gdrive.reset_accounts_health(&pool.account_ids);
    Ok(Json(
        json!({ "ok": true, "reset_count": pool.account_ids.len() }),
    ))
}

async fn test_pool_accounts(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let (pool, members) = st
        .coord
        .db
        .run_blocking(move |db| {
            let Some(pool) = db.get_pool(&id)? else {
                return Ok(None);
            };
            let mut members = Vec::new();
            for aid in &pool.account_ids {
                if let Some(acc) = db.get_account(aid)? {
                    members.push(acc);
                }
            }
            Ok(Some((pool, members)))
        })
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "号池不存在"))?;

    let sem = Arc::new(tokio::sync::Semaphore::new(POOL_ACCOUNT_TEST_CONCURRENCY));
    let mut join_set = tokio::task::JoinSet::new();
    let mut shutdown_rx = st.shutdown_rx.clone();
    for (idx, acc) in members.into_iter().enumerate() {
        if st.is_shutting_down() {
            join_set.abort_all();
            break;
        }
        let permit = tokio::select! {
            biased;
            _ = crate::engine::wait_for_shutdown(&mut shutdown_rx) => {
                join_set.abort_all();
                break;
            }
            permit = sem.clone().acquire_owned() => permit.map_err(internal_err)?,
        };
        if st.is_shutting_down() {
            drop(permit);
            join_set.abort_all();
            break;
        }
        let hub = st.coord.gdrive.clone();
        join_set.spawn(async move {
            let _permit = permit;
            let started = Instant::now();
            let guard = hub.begin_account_call(&acc.id);
            let value = match hub.get_access_token(&acc, true).await {
                Ok(_) => {
                    guard.mark_success();
                    json!({
                        "account_id": acc.id,
                        "name": acc.name,
                        "email": mask_email(&acc.email),
                        "ok": true,
                        "latency_ms": started.elapsed().as_millis() as u64,
                        "message": "令牌签发正常",
                    })
                }
                Err(e) => {
                    let msg = e.to_string();
                    let kind = GoogleDriveHub::classify_error(&msg);
                    guard.mark_error();
                    hub.record_pool_error(&acc.id, "", kind, pool.cooldown_base_secs, &msg);
                    json!({
                        "account_id": acc.id,
                        "name": acc.name,
                        "email": mask_email(&acc.email),
                        "ok": false,
                        "latency_ms": started.elapsed().as_millis() as u64,
                        "message": msg.chars().take(180).collect::<String>(),
                    })
                }
            };
            (idx, value)
        });
    }

    let mut indexed = Vec::with_capacity(join_set.len());
    loop {
        if st.is_shutting_down() {
            join_set.abort_all();
            break;
        }
        tokio::select! {
            biased;
            _ = crate::engine::wait_for_shutdown(&mut shutdown_rx) => {
                join_set.abort_all();
                break;
            }
            res = join_set.join_next() => {
                let Some(res) = res else {
                    break;
                };
                if let Ok(item) = res {
                    indexed.push(item);
                }
            }
        }
    }
    indexed.sort_by_key(|(idx, _)| *idx);
    let mut results = Vec::with_capacity(indexed.len());
    let mut ok_count = 0usize;
    for (_, v) in indexed {
        if v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false) {
            ok_count += 1;
        }
        results.push(v);
    }
    Ok(Json(json!({
        "pool_id": pool.id,
        "total": results.len(),
        "ok_count": ok_count,
        "results": results,
    })))
}

#[derive(Deserialize, Default)]
struct ProbePoolRolesReq {
    #[serde(default)]
    pub drive_id: String,
}

async fn probe_pool_drive_roles(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    body: Option<Json<ProbePoolRolesReq>>,
) -> ApiResult<serde_json::Value> {
    let (pool, all_drives, members) = st
        .coord
        .db
        .run_blocking(move |db| {
            let Some(pool) = db.get_pool(&id)? else {
                return Ok(None);
            };
            let all_drives = db.list_drives()?;
            let acc_map = db.get_accounts_by_ids(&pool.account_ids)?;
            let members: Vec<GoogleAccount> = pool
                .account_ids
                .iter()
                .filter_map(|aid| acc_map.get(aid).cloned())
                .collect();
            Ok(Some((pool, all_drives, members)))
        })
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "号池不存在"))?;
    let req_drive_id = body
        .map(|Json(b)| b.drive_id.trim().to_string())
        .unwrap_or_default();

    let target_drives: Vec<DriveRecord> = if !req_drive_id.is_empty() {
        all_drives
            .into_iter()
            .filter(|d| d.drive_id == req_drive_id)
            .collect()
    } else {
        let bound: Vec<DriveRecord> = all_drives
            .iter()
            .filter(|d| d.pool_id == pool.id)
            .cloned()
            .collect();
        if !bound.is_empty() {
            bound
        } else {
            all_drives
        }
    };

    if target_drives.is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "暂无可检测的目标网盘，请先在「网盘与目录树」添加网盘",
        ));
    }

    let sem = Arc::new(tokio::sync::Semaphore::new(16));
    let mut join_set = tokio::task::JoinSet::new();
    let mut shutdown_rx = st.shutdown_rx.clone();
    let mut next_idx = 0usize;
    'outer: for drv in &target_drives {
        for acc in &members {
            if st.is_shutting_down() {
                join_set.abort_all();
                break 'outer;
            }
            let permit = tokio::select! {
                biased;
                _ = crate::engine::wait_for_shutdown(&mut shutdown_rx) => {
                    join_set.abort_all();
                    break 'outer;
                }
                permit = sem.clone().acquire_owned() => permit.map_err(internal_err)?,
            };
            if st.is_shutting_down() {
                drop(permit);
                join_set.abort_all();
                break 'outer;
            }
            let idx = next_idx;
            next_idx += 1;
            let hub = st.coord.gdrive.clone();
            let acc_c = acc.clone();
            let did = drv.drive_id.clone();
            let is_td = drv.is_team_drive;
            join_set.spawn(async move {
                let _permit = permit;
                (idx, hub.probe_account_drive_role(&acc_c, &did, is_td).await)
            });
        }
    }

    let mut indexed_roles = Vec::with_capacity(join_set.len());
    loop {
        if st.is_shutting_down() {
            join_set.abort_all();
            break;
        }
        tokio::select! {
            biased;
            _ = crate::engine::wait_for_shutdown(&mut shutdown_rx) => {
                join_set.abort_all();
                break;
            }
            res = join_set.join_next() => {
                let Some(res) = res else {
                    break;
                };
                if let Ok(item) = res {
                    indexed_roles.push(item);
                }
            }
        }
    }
    indexed_roles.sort_by_key(|(idx, _)| *idx);
    let roles: Vec<AccountDriveRole> = indexed_roles.into_iter().map(|(_, r)| r).collect();
    if !roles.is_empty() {
        let _ = st.coord.db.upsert_account_drive_roles_batch(&roles).await;
    }

    // Build per-drive summary counts for quick toast & UI display
    let mut summary_by_drive = Vec::new();
    for drv in &target_drives {
        let mut manager = 0usize;
        let mut content_manager = 0usize;
        let mut contributor = 0usize;
        let mut commenter = 0usize;
        let mut viewer = 0usize;
        let mut no_access = 0usize;
        let mut error = 0usize;
        for r in roles.iter().filter(|x| x.drive_id == drv.drive_id) {
            match r.role.as_str() {
                "manager" => manager += 1,
                "content_manager" => content_manager += 1,
                "contributor" => contributor += 1,
                "commenter" => commenter += 1,
                "viewer" => viewer += 1,
                "no_access" => no_access += 1,
                _ => error += 1,
            }
        }
        summary_by_drive.push(json!({
            "drive_id": drv.drive_id,
            "drive_name": drv.drive_name,
            "manager": manager,
            "content_manager": content_manager,
            "contributor": contributor,
            "commenter": commenter,
            "viewer": viewer,
            "no_access": no_access,
            "error": error,
        }));
    }

    st.coord.emit_log(
        "INFO",
        "AccountPool",
        format!(
            "号池 '{}' 网盘权限检测完成：共检测 {} 个网盘 × {} 个成员",
            pool.name,
            target_drives.len(),
            members.len()
        ),
    );

    Ok(Json(json!({
        "pool_id": pool.id,
        "drives_probed": target_drives.len(),
        "roles": roles,
        "summary_by_drive": summary_by_drive,
    })))
}

async fn get_pool_sa_emails(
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

#[cfg(test)]
#[path = "tests/pools.rs"]
mod tests;
