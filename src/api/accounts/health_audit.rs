use super::default_true_fn;
use crate::api::drives::stop_cleared_watch_targets;
use crate::api::services::accounts::audit_accounts_service;
use crate::api::{err_resp, internal_err, service_err, ApiResult, ApiState};
use crate::models::AccountHealthSnapshot;
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::json;

pub(super) async fn list_account_health(
    State(st): State<ApiState>,
) -> ApiResult<Vec<AccountHealthSnapshot>> {
    let accts = st.coord.db.list_accounts().await.map_err(internal_err)?;
    Ok(Json(
        st.coord.gdrive.pool().get_account_health_snapshots(&accts),
    ))
}

pub(super) async fn reset_single_account_health(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let id = id.trim();
    if id.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "账号 ID 不能为空"));
    }
    st.coord.gdrive.reset_accounts_health(&[id.to_string()]);
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub(super) struct AuditAccountsReq {
    #[serde(default)]
    pub pool_id: String,
}

pub(super) async fn audit_accounts(
    State(st): State<ApiState>,
    Json(req): Json<AuditAccountsReq>,
) -> ApiResult<serde_json::Value> {
    let outcome = audit_accounts_service(&st.coord, &req.pool_id)
        .await
        .map_err(service_err)?;

    Ok(Json(json!({
        "pool_id": outcome.pool_id,
        "pool_name": outcome.pool_name,
        "total": outcome.total,
        "ok_count": outcome.ok_count,
        "dead_count": outcome.dead_count,
        "no_drive_count": outcome.no_drive_count,
        "transient_count": outcome.transient_count,
        "dangling_account_ids": outcome.dangling_account_ids,
        "items": outcome.items,
    })))
}

#[derive(Deserialize)]
pub(super) struct CleanupInvalidAccountsReq {
    #[serde(default)]
    pub account_ids: Vec<String>,
    #[serde(default)]
    pub pool_id: String,
    /// "delete_accounts" | "remove_from_pool"
    #[serde(default = "default_cleanup_mode")]
    pub mode: String,
    #[serde(default = "default_true_fn")]
    pub prune_dangling_refs: bool,
    #[serde(default)]
    pub allow_bound_drives: bool,
}

const MAX_CLEANUP_ACCOUNT_IDS: usize = 5_000;

fn default_cleanup_mode() -> String {
    "delete_accounts".to_string()
}

pub(super) async fn cleanup_invalid_accounts(
    State(st): State<ApiState>,
    Json(req): Json<CleanupInvalidAccountsReq>,
) -> ApiResult<serde_json::Value> {
    if st.is_shutting_down() {
        return Err(err_resp(StatusCode::SERVICE_UNAVAILABLE, "服务正在关闭"));
    }
    let mode = req.mode.trim();
    if mode != "delete_accounts" && mode != "remove_from_pool" {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "无效的清理模式，仅支持 delete_accounts 或 remove_from_pool",
        ));
    }
    if req.account_ids.len() > MAX_CLEANUP_ACCOUNT_IDS {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("单次最多清理 {} 个账号", MAX_CLEANUP_ACCOUNT_IDS),
        ));
    }
    let target_set: std::collections::HashSet<String> = req
        .account_ids
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let mut deleted_count = 0usize;
    let mut removed_from_pool = 0usize;
    let dangling_pruned;
    let mut skipped_bound: Vec<serde_json::Value> = Vec::new();

    if mode == "remove_from_pool" {
        let pid = req.pool_id.trim().to_string();
        if pid.is_empty() {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                "remove_from_pool 模式必须指定 pool_id",
            ));
        }
        let prune_dangling = req.prune_dangling_refs;
        let outcome = st
            .coord
            .db
            .run_blocking_write(move |db| {
                db.cleanup_remove_from_pool_tx(&pid, &target_set, prune_dangling)
            })
            .await
            .map_err(internal_err)?;
        let (removed, pruned) =
            outcome.ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "号池不存在"))?;
        removed_from_pool = removed;
        dangling_pruned = pruned;
    } else {
        let allow_bound = req.allow_bound_drives;
        let prune_dangling = req.prune_dangling_refs;
        let target_pid = req.pool_id.trim().to_string();
        let outcome = st
            .coord
            .db
            .run_blocking_write(move |db| {
                db.cleanup_delete_accounts_tx(&target_set, allow_bound, prune_dangling, &target_pid)
            })
            .await
            .map_err(internal_err)?;

        stop_cleared_watch_targets(&st.coord, &outcome.cleared_watches).await;
        for aid in &outcome.deleted_accounts {
            st.coord.gdrive.invalidate_account_cache(aid);
        }
        deleted_count = outcome.deleted_accounts.len();
        dangling_pruned = outcome.dangling_pruned;
        skipped_bound = outcome.skipped_bound;
    }

    st.coord.emit_log(
        "SUCCESS",
        "AccountAudit",
        format!(
            "无效账号清理完成 (mode={}): 删除本地账号 {}，移出号池 {}，清理悬空引用 {}，受保护跳过 {}",
            mode,
            deleted_count,
            removed_from_pool,
            dangling_pruned,
            skipped_bound.len()
        ),
    );

    Ok(Json(json!({
        "ok": true,
        "mode": mode,
        "deleted_count": deleted_count,
        "removed_from_pool": removed_from_pool,
        "dangling_pruned": dangling_pruned,
        "skipped_bound": skipped_bound,
    })))
}
