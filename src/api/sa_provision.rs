use super::{bad_request_err, internal_err, ApiResult, ApiState};
use crate::models::*;
use axum::{
    extract::{Query, State},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route(
            "/sa-provision/gcp-projects",
            get(sa_provision_list_gcp_projects),
        )
        .route(
            "/sa-provision/check-drives",
            post(sa_provision_check_drives),
        )
        .route("/sa-provision/run", post(sa_provision_run))
        .route("/sa-provision/revoke", post(sa_provision_revoke))
        .route(
            "/sa-provision/org-groups",
            get(sa_provision_list_org_groups),
        )
        .route(
            "/sa-provision/free-groups",
            get(sa_provision_list_free_groups),
        )
        .route("/sa-provision/cleanup", post(sa_provision_cleanup))
}

#[derive(Deserialize)]
struct GcpProjectsQuery {
    pub account_id: String,
    #[serde(default)]
    pub project_id: String,
}

async fn sa_provision_list_gcp_projects(
    State(st): State<ApiState>,
    Query(q): Query<GcpProjectsQuery>,
) -> ApiResult<Vec<GcpProjectBrief>> {
    let sa = st.sa_provision();
    let inspect = if q.project_id.trim().is_empty() {
        None
    } else {
        Some(q.project_id.trim())
    };
    let projects = sa
        .list_gcp_projects_with_stats(&q.account_id, inspect)
        .await
        .map_err(|e| {
            sa.emit_log("ERROR", "AutoSA", format!("读取 GCP 项目失败: {}", e));
            bad_request_err(e)
        })?;
    Ok(Json(projects))
}

#[derive(Deserialize)]
struct CheckDrivesProvisionReq {
    pub drive_admin_account_id: String,
    #[serde(default)]
    pub drive_ids: Vec<String>,
    #[serde(default)]
    pub pool_id: String,
    #[serde(default)]
    pub candidate_emails: Vec<String>,
}

async fn sa_provision_check_drives(
    State(st): State<ApiState>,
    Json(req): Json<CheckDrivesProvisionReq>,
) -> ApiResult<Vec<DriveAdminCheckItem>> {
    let sa = st.sa_provision();
    let mut cands = req.candidate_emails;
    if !req.pool_id.trim().is_empty() {
        let pool_id = req.pool_id.trim().to_string();
        let pool_emails = sa
            .db()
            .run_blocking(move |db| {
                let mut found = Vec::new();
                if let Some(pool) = db.get_pool(&pool_id)? {
                    for aid in &pool.account_ids {
                        if let Some(acc) = db.get_account(aid)? {
                            if acc.is_service_account() && !acc.email.trim().is_empty() {
                                found.push(acc.email);
                            }
                        }
                    }
                }
                Ok(found)
            })
            .await
            .map_err(internal_err)?;
        cands.extend(pool_emails);
    }
    let items = sa
        .check_drives_for_sa_provision(&req.drive_admin_account_id, &req.drive_ids, &cands)
        .await
        .map_err(|e| {
            sa.emit_log("ERROR", "AutoSA", format!("预检共享盘水位失败: {}", e));
            bad_request_err(e)
        })?;
    Ok(Json(items))
}

async fn sa_provision_run(
    State(st): State<ApiState>,
    Json(req): Json<SaProvisionRunReq>,
) -> ApiResult<SaProvisionRunReport> {
    let sa = st.sa_provision();
    let report = sa.run_sa_provision(&req).await.map_err(|e| {
        sa.emit_log("ERROR", "AutoSA", format!("自动签发/授权 SA 失败: {}", e));
        bad_request_err(e)
    })?;
    Ok(Json(report))
}

async fn sa_provision_revoke(
    State(st): State<ApiState>,
    Json(req): Json<SaProvisionRevokeReq>,
) -> ApiResult<SaProvisionRevokeReport> {
    let sa = st.sa_provision();
    let report = sa.revoke_sa_drive_permissions(&req).await.map_err(|e| {
        sa.emit_log("ERROR", "AutoSA", format!("收回共享盘权限失败: {}", e));
        bad_request_err(e)
    })?;
    Ok(Json(report))
}

#[derive(Deserialize)]
struct OrgGroupsQuery {
    pub account_id: String,
}

async fn sa_provision_list_org_groups(
    State(st): State<ApiState>,
    Query(q): Query<OrgGroupsQuery>,
) -> ApiResult<Vec<OrgGroupBrief>> {
    let sa = st.sa_provision();
    let groups = sa
        .list_org_groups_for_account(&q.account_id)
        .await
        .map_err(|e| {
            sa.emit_log("ERROR", "AutoSA", format!("读取域名群组列表失败: {}", e));
            bad_request_err(e)
        })?;
    Ok(Json(groups))
}

#[derive(Deserialize)]
struct FreeGroupsQuery {
    #[serde(default)]
    pub drive_admin_account_id: String,
}

async fn sa_provision_list_free_groups(
    State(st): State<ApiState>,
    Query(q): Query<FreeGroupsQuery>,
) -> ApiResult<Vec<serde_json::Value>> {
    let sa = st.sa_provision();
    let admin = if q.drive_admin_account_id.trim().is_empty() {
        None
    } else {
        Some(q.drive_admin_account_id.trim())
    };
    let groups = sa
        .list_free_groups_for_account(admin)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(groups))
}

async fn sa_provision_cleanup(
    State(st): State<ApiState>,
    Json(req): Json<SaCleanupReq>,
) -> ApiResult<SaCleanupReport> {
    let sa = st.sa_provision();
    let report = sa.run_sa_cleanup(&req).await.map_err(|e| {
        sa.emit_log("ERROR", "AutoSA", format!("完整清理 SA 失败: {}", e));
        bad_request_err(e)
    })?;
    Ok(Json(report))
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "tests/sa_provision.rs"]
mod tests;
