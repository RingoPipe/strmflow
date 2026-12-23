use super::super::{err_resp, internal_err, service_err, services, ApiResult, ApiState};
use crate::gdrive::GoogleDriveHub;
use crate::models::{mask_email, GoogleAccount};
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use tokio::time::Instant;

pub(super) const POOL_ACCOUNT_TEST_CONCURRENCY: usize = 16;

#[derive(Deserialize, Default)]
pub(super) struct ProbePoolRolesReq {
    #[serde(default)]
    pub drive_id: String,
}

pub(super) async fn reset_pool_health(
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

async fn probe_single_account(
    hub: &GoogleDriveHub,
    acc: &GoogleAccount,
    cooldown_base_secs: u64,
) -> serde_json::Value {
    let started = Instant::now();
    let guard = hub.pool().begin_account_call(&acc.id);
    match hub.auth().get_access_token(acc, true).await {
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
            let kind = crate::gdrive::classify_error(&msg);
            guard.mark_error();
            hub.pool()
                .record_pool_error(&acc.id, "", kind, cooldown_base_secs, &msg);
            json!({
                "account_id": acc.id,
                "name": acc.name,
                "email": mask_email(&acc.email),
                "ok": false,
                "latency_ms": started.elapsed().as_millis() as u64,
                "message": msg.chars().take(180).collect::<String>(),
            })
        }
    }
}

pub(super) async fn test_pool_accounts(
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
        let cooldown_base_secs = pool.cooldown_base_secs;
        join_set.spawn(async move {
            let _permit = permit;
            let value = probe_single_account(&hub, &acc, cooldown_base_secs).await;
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

pub(super) async fn probe_pool_drive_roles(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    body: Option<Json<ProbePoolRolesReq>>,
) -> ApiResult<serde_json::Value> {
    let req_drive_id = body
        .map(|Json(b)| b.drive_id.trim().to_string())
        .unwrap_or_default();
    let outcome = services::pools::probe_pool_drive_roles_service(
        &st.coord,
        &id,
        &req_drive_id,
        st.shutdown_rx.clone(),
    )
    .await
    .map_err(service_err)?;

    Ok(Json(json!({
        "pool_id": outcome.pool_id,
        "drives_probed": outcome.drives_probed,
        "roles": outcome.roles,
        "summary_by_drive": outcome.summary_by_drive,
    })))
}
