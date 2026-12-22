use super::config::redact_account;
use super::services::accounts::{
    audit_accounts_service, import_rclone_conf_service, import_service_accounts_service,
    update_account_drive_roles_service, upsert_account_service, ImportRcloneConfInput,
    ImportServiceAccountsInput, UpsertAccountInput,
};
use super::{bad_request_err, err_resp, internal_err, service_err, ApiResult, ApiState};
use crate::models::*;
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    routing::{delete, get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::json;

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route("/accounts/import-rclone", post(import_rclone_conf))
        .route("/accounts/import-sa", post(import_service_accounts))
        .route("/accounts/health", get(list_account_health))
        .route("/accounts/audit", post(audit_accounts))
        .route("/accounts/cleanup-invalid", post(cleanup_invalid_accounts))
        .route("/accounts", get(list_accounts).post(upsert_account))
        .route("/accounts/:id", delete(delete_account))
        .route("/accounts/:id/discover-drives", post(discover_drives))
        .route(
            "/accounts/:id/reset-health",
            post(reset_single_account_health),
        )
        .route(
            "/accounts/:id/drive-roles",
            post(update_account_drive_roles),
        )
}

#[derive(Deserialize)]
struct ImportRcloneConfReq {
    pub rclone_conf: String,
    #[serde(default = "default_true_fn")]
    pub read_only_lock: bool,
    #[serde(default = "default_true_fn")]
    pub auto_add_team_drives: bool,
}

async fn import_rclone_conf(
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
struct UpsertAccountReq {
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
fn default_true_fn() -> bool {
    true
}

async fn list_accounts(State(st): State<ApiState>) -> ApiResult<Vec<GoogleAccount>> {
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

async fn upsert_account(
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

#[derive(Deserialize)]
struct ImportSaReq {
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

async fn import_service_accounts(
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

async fn list_account_health(State(st): State<ApiState>) -> ApiResult<Vec<AccountHealthSnapshot>> {
    let accts = st.coord.db.list_accounts().await.map_err(internal_err)?;
    Ok(Json(
        st.coord.gdrive.pool().get_account_health_snapshots(&accts),
    ))
}

async fn reset_single_account_health(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    st.coord.gdrive.reset_accounts_health(&[id]);
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct UpdateAccountDriveRolesReq {
    pub admin_account_id: String,
    pub drive_ids: Vec<String>,
    /// "reader" | "commenter" | "writer" | "fileOrganizer" | "organizer" | "remove"
    pub role: String,
}

async fn update_account_drive_roles(
    State(st): State<ApiState>,
    AxumPath(target_id): AxumPath<String>,
    Json(req): Json<UpdateAccountDriveRolesReq>,
) -> ApiResult<serde_json::Value> {
    let outcome = update_account_drive_roles_service(
        &st.coord,
        &target_id,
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

#[derive(Deserialize)]
struct AuditAccountsReq {
    #[serde(default)]
    pub pool_id: String,
}

async fn audit_accounts(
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
struct CleanupInvalidAccountsReq {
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

fn default_cleanup_mode() -> String {
    "delete_accounts".to_string()
}

async fn cleanup_invalid_accounts(
    State(st): State<ApiState>,
    Json(req): Json<CleanupInvalidAccountsReq>,
) -> ApiResult<serde_json::Value> {
    let mode = req.mode.trim();
    if mode != "delete_accounts" && mode != "remove_from_pool" {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "无效的清理模式，仅支持 delete_accounts 或 remove_from_pool",
        ));
    }
    let target_set: std::collections::HashSet<String> = req
        .account_ids
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let mut deleted_accounts: Vec<String> = Vec::new();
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
        let targets_for_db = target_set.clone();
        let outcome = st
            .coord
            .db
            .run_blocking_write(move |db| {
                db.cleanup_remove_from_pool_tx(&pid, &targets_for_db, prune_dangling)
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
        let targets_for_db = target_set.clone();
        let outcome = st
            .coord
            .db
            .run_blocking_write(move |db| {
                db.cleanup_delete_accounts_tx(
                    &targets_for_db,
                    allow_bound,
                    prune_dangling,
                    &target_pid,
                )
            })
            .await
            .map_err(internal_err)?;

        super::drives::stop_cleared_watch_targets(&st.coord, &outcome.cleared_watches).await;
        for aid in &outcome.deleted_accounts {
            st.coord.gdrive.invalidate_account_cache(aid);
        }
        deleted_accounts = outcome.deleted_accounts;
        dangling_pruned = outcome.dangling_pruned;
        skipped_bound = outcome.skipped_bound;
    }

    st.coord.emit_log(
        "SUCCESS",
        "AccountAudit",
        format!(
            "无效账号清理完成 (mode={}): 删除本地账号 {}，移出号池 {}，清理悬空引用 {}，受保护跳过 {}",
            mode,
            deleted_accounts.len(),
            removed_from_pool,
            dangling_pruned,
            skipped_bound.len()
        ),
    );

    Ok(Json(json!({
        "ok": true,
        "mode": mode,
        "deleted_count": deleted_accounts.len(),
        "removed_from_pool": removed_from_pool,
        "dangling_pruned": dangling_pruned,
        "skipped_bound": skipped_bound,
    })))
}

async fn delete_account(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let cleared_watches = st
        .coord
        .db
        .delete_account(&id)
        .await
        .map_err(internal_err)?;
    super::drives::stop_cleared_watch_targets(&st.coord, &cleared_watches).await;
    st.coord.gdrive.invalidate_account_cache(&id);
    Ok(Json(json!({ "ok": true })))
}

async fn discover_drives(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let acc = st
        .coord
        .db
        .get_account(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "账号不存在"))?;
    let email = st
        .coord
        .gdrive
        .auth()
        .fetch_account_email(&acc)
        .await
        .map_err(bad_request_err)?;
    let shared_drives = st
        .coord
        .gdrive
        .drive()
        .list_accessible_shared_drives(&acc)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(json!({
        "email": mask_email(&email),
        "shared_drives": shared_drives
    })))
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "tests/accounts.rs"]
mod tests;
