use super::config::redact_account;
use super::services::{audit_accounts_service, update_account_drive_roles_service};
use super::{err_resp, internal_err, ApiResult, ApiState};
use crate::gdrive::GoogleDriveHub;
use crate::models::*;
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    routing::{delete, get, post},
    Json, Router,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use uuid::Uuid;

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
    let mut sections: Vec<(String, HashMap<String, String>)> = Vec::new();
    let mut cur_name = String::new();
    let mut cur_map: HashMap<String, String> = HashMap::new();

    for line in req.rclone_conf.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if !cur_name.is_empty() {
                sections.push((cur_name.clone(), cur_map.clone()));
                cur_map.clear();
            }
            cur_name = trimmed[1..trimmed.len() - 1].trim().to_string();
        } else if let Some((k, v)) = trimmed.split_once('=') {
            cur_map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    if !cur_name.is_empty() {
        sections.push((cur_name, cur_map));
    }
    if sections.is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "未解析到有效的 [remote] 配置段",
        ));
    }

    let mut accounts_added = 0usize;
    let mut drives_added = 0usize;
    let mut reuse_by_refresh: HashMap<String, String> = HashMap::new();

    for (sec_name, kv) in sections {
        let cid = kv.get("client_id").cloned().unwrap_or_default();
        let csec = kv.get("client_secret").cloned().unwrap_or_default();
        let tok_raw = kv.get("token").cloned().unwrap_or_default();
        if cid.is_empty() || csec.is_empty() || tok_raw.is_empty() {
            continue;
        }
        let Ok(tok_json) = serde_json::from_str::<serde_json::Value>(&tok_raw) else {
            continue;
        };
        let Some(rt) = tok_json.get("refresh_token").and_then(|v| v.as_str()) else {
            continue;
        };

        let acc_id = if let Some(existing_id) = reuse_by_refresh.get(rt) {
            existing_id.clone()
        } else {
            let mut acc = GoogleAccount {
                id: Uuid::new_v4().to_string(),
                name: format!("Rclone导入 ({})", sec_name),
                email: String::new(),
                auth_type: GoogleAuthType::OAuth,
                client_id: cid,
                client_secret: csec,
                refresh_token: rt.to_string(),
                sa_private_key: String::new(),
                sa_project_id: String::new(),
                sa_token_uri: String::new(),
                oauth_scopes: String::new(),
                qps_limit: None,
                enabled: true,
                read_only_lock: req.read_only_lock,
                created_at: Utc::now(),
            };
            if let Ok(email) = st.coord.gdrive.fetch_account_email(&acc).await {
                acc.email = email;
            }
            st.coord
                .db
                .upsert_account(&acc)
                .await
                .map_err(internal_err)?;
            reuse_by_refresh.insert(rt.to_string(), acc.id.clone());
            accounts_added += 1;
            acc.id
        };

        if req.auto_add_team_drives {
            if let Some(td) = kv.get("team_drive").filter(|s| !s.is_empty()) {
                let rec = DriveRecord {
                    drive_id: td.clone(),
                    account_id: acc_id,
                    watch_account_id: String::new(),
                    pool_id: String::new(),
                    pull_concurrency_mode: "auto".into(),
                    pull_concurrency: 0,
                    pull_stream_cap: 0,
                    pull_calibrated_at: None,
                    drive_name: sec_name.clone(),
                    remark: format!("来自 rclone [{}]", sec_name),
                    is_team_drive: true,
                    start_page_token: String::new(),
                    watch_channel_id: String::new(),
                    watch_resource_id: String::new(),
                    watch_expiration: None,
                    total_nodes: 0,
                    last_full_sync_at: None,
                    last_inc_sync_at: None,
                };
                st.coord.db.upsert_drive(&rec).await.map_err(internal_err)?;
                drives_added += 1;
            }
        }
    }

    Ok(Json(json!({
        "accounts_added": accounts_added,
        "drives_added": drives_added
    })))
}

// ---------------- Accounts, Service Accounts & Pools ----------------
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
    #[serde(default = "default_true_fn")]
    pub read_only_lock: bool,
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
    let existing = if let Some(ref id) = req.id.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty())
    {
        st.coord.db.get_account(id).await.map_err(internal_err)?
    } else {
        None
    };

    let auth_type = req
        .auth_type
        .or_else(|| existing.as_ref().map(|e| e.auth_type))
        .unwrap_or(GoogleAuthType::OAuth);

    let (client_id, client_secret, refresh_token, sa_private_key, sa_project_id, sa_token_uri) =
        if auth_type == GoogleAuthType::ServiceAccount {
            let pk = if !req.sa_private_key.trim().is_empty() {
                req.sa_private_key.trim().to_string()
            } else if let Some(ref ex) = existing {
                ex.sa_private_key.clone()
            } else {
                return Err(err_resp(
                    StatusCode::BAD_REQUEST,
                    "请通过批量导入 SA 或提供私钥",
                ));
            };
            (
                existing
                    .as_ref()
                    .map(|e| e.client_id.clone())
                    .unwrap_or_default(),
                String::new(),
                String::new(),
                pk,
                existing
                    .as_ref()
                    .map(|e| e.sa_project_id.clone())
                    .unwrap_or_default(),
                existing
                    .as_ref()
                    .map(|e| e.sa_token_uri.clone())
                    .unwrap_or_default(),
            )
        } else {
            let cid = if !req.client_id.trim().is_empty() {
                req.client_id.trim().to_string()
            } else if let Some(ref ex) = existing {
                ex.client_id.clone()
            } else {
                return Err(err_resp(StatusCode::BAD_REQUEST, "请填写 Client ID"));
            };
            let csec = if !req.client_secret.trim().is_empty() {
                req.client_secret.trim().to_string()
            } else if let Some(ref ex) = existing {
                ex.client_secret.clone()
            } else {
                return Err(err_resp(StatusCode::BAD_REQUEST, "请填写 Client Secret"));
            };
            let rtok = if !req.refresh_token.trim().is_empty() {
                req.refresh_token.trim().to_string()
            } else if let Some(ref ex) = existing {
                ex.refresh_token.clone()
            } else {
                return Err(err_resp(StatusCode::BAD_REQUEST, "请填写 Refresh Token"));
            };
            (cid, csec, rtok, String::new(), String::new(), String::new())
        };

    let mut acc = GoogleAccount {
        id: existing
            .as_ref()
            .map(|e| e.id.clone())
            .or_else(|| {
                req.id
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| Uuid::new_v4().to_string()),
        name: req.name.trim().to_string(),
        email: existing
            .as_ref()
            .map(|e| e.email.clone())
            .unwrap_or_default(),
        auth_type,
        client_id,
        client_secret,
        refresh_token,
        sa_private_key,
        sa_project_id,
        sa_token_uri,
        oauth_scopes: existing
            .as_ref()
            .map(|e| e.oauth_scopes.clone())
            .unwrap_or_default(),
        qps_limit: req.qps_limit.filter(|q| *q > 0.0),
        enabled: req.enabled,
        read_only_lock: req.read_only_lock,
        created_at: existing
            .as_ref()
            .map(|e| e.created_at)
            .unwrap_or_else(Utc::now),
    };
    st.coord.gdrive.invalidate_account_cache(&acc.id);
    if !acc.is_service_account() {
        if let Ok(email) = st.coord.gdrive.fetch_account_email(&acc).await {
            acc.email = email;
        }
    }
    st.coord
        .db
        .upsert_account(&acc)
        .await
        .map_err(internal_err)?;
    st.coord.emit_log(
        "SUCCESS",
        "Account",
        format!(
            "已保存 Google 凭证 '{}' ({})",
            acc.name,
            mask_email(&acc.email)
        ),
    );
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
    let parsed =
        GoogleDriveHub::parse_service_account_jsons(&req.sa_json_text).map_err(internal_err)?;
    for item in &parsed {
        crate::models::validate_google_token_uri(&item.token_uri)
            .map_err(|msg| err_resp(StatusCode::BAD_REQUEST, msg))?;
    }
    let prefix = req.name_prefix.trim().to_string();
    let qps_limit = req.qps_limit.filter(|q| *q > 0.0);
    let read_only_lock = req.read_only_lock;

    let items: Vec<crate::db::ServiceAccountImportItem> = parsed
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let email = item.client_email.trim().to_string();
            let default_label = if !prefix.is_empty() {
                format!("{} #{}", prefix, idx + 1)
            } else if !item.project_id.trim().is_empty() {
                let short = email.split('@').next().unwrap_or("sa");
                format!("SA · {} ({})", short, item.project_id.trim())
            } else {
                format!("SA · {}", email.split('@').next().unwrap_or("account"))
            };
            crate::db::ServiceAccountImportItem {
                email,
                default_label,
                client_id: item.client_id.trim().to_string(),
                sa_private_key: item.private_key.trim().to_string(),
                sa_project_id: item.project_id.trim().to_string(),
                sa_token_uri: item.token_uri.trim().to_string(),
                qps_limit,
                read_only_lock,
            }
        })
        .collect();

    // Validate every PKCS#8 private key on the blocking pool before writing anything to SQLite.
    let items_to_validate = items.clone();
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let now_ts = Utc::now().timestamp();
        for item in &items_to_validate {
            let dry_acc = GoogleAccount {
                id: String::new(),
                name: String::new(),
                email: item.email.clone(),
                auth_type: GoogleAuthType::ServiceAccount,
                client_id: item.client_id.clone(),
                client_secret: String::new(),
                refresh_token: String::new(),
                sa_private_key: item.sa_private_key.clone(),
                sa_project_id: item.sa_project_id.clone(),
                sa_token_uri: item.sa_token_uri.clone(),
                oauth_scopes: String::new(),
                qps_limit: item.qps_limit,
                enabled: true,
                read_only_lock: item.read_only_lock,
                created_at: Utc::now(),
            };
            GoogleDriveHub::sign_service_account_jwt(&dry_acc, now_ts)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| {
        internal_err(anyhow::anyhow!(
            "Service Account key validation task failed: {}",
            e
        ))
    })?
    .map_err(internal_err)?;

    let pool_id = req.pool_id.trim().to_string();
    let new_pool_name = req.new_pool_name.trim().to_string();
    let (created_count, updated_count, added_ids, attached_pool_id) = st
        .coord
        .db
        .run_blocking_write(move |db| {
            db.import_service_accounts_tx(&items, &pool_id, &new_pool_name)
        })
        .await
        .map_err(internal_err)?;

    for aid in &added_ids {
        st.coord.gdrive.invalidate_account_cache(aid);
    }

    st.coord.emit_log(
        "SUCCESS",
        "Account",
        format!(
            "批量导入 Service Account 完成：新增 {}，更新 {}",
            created_count, updated_count
        ),
    );
    Ok(Json(json!({
        "created": created_count,
        "updated": updated_count,
        "account_ids": added_ids,
        "pool_id": attached_pool_id,
    })))
}

async fn list_account_health(State(st): State<ApiState>) -> ApiResult<Vec<AccountHealthSnapshot>> {
    let accts = st.coord.db.list_accounts().await.map_err(internal_err)?;
    Ok(Json(st.coord.gdrive.get_account_health_snapshots(&accts)))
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
    .map_err(|e| e.into_api_error())?;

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
        .map_err(|e| e.into_api_error())?;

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
        let (deleted_acc, pruned, skipped) = st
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

        for aid in &deleted_acc {
            st.coord.gdrive.invalidate_account_cache(aid);
        }
        deleted_accounts = deleted_acc;
        dangling_pruned = pruned;
        skipped_bound = skipped;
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
    st.coord
        .db
        .delete_account(&id)
        .await
        .map_err(internal_err)?;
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
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Account not found"))?;
    let email = st
        .coord
        .gdrive
        .fetch_account_email(&acc)
        .await
        .map_err(internal_err)?;
    let shared_drives = st
        .coord
        .gdrive
        .list_accessible_shared_drives(&acc)
        .await
        .map_err(internal_err)?;
    Ok(Json(json!({
        "email": mask_email(&email),
        "shared_drives": shared_drives
    })))
}

#[cfg(test)]
#[path = "tests/accounts.rs"]
mod tests;
