use super::services::accounts::sanitize_upstream_error_snippet;
use super::{bad_request_err, err_resp, ApiResult, ApiState};
use crate::models::*;
use axum::{
    extract::{Query, State},
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use std::collections::HashSet;

const MAX_CHECK_DRIVES_IDS: usize = 500;
const MAX_CHECK_DRIVES_CANDIDATE_EMAILS: usize = 2_000;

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

fn normalize_non_empty_list(items: Vec<String>, case_insensitive: bool) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::with_capacity(items.len());
    let mut out = Vec::with_capacity(items.len());
    for raw in items {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let key = if case_insensitive {
            trimmed.to_ascii_lowercase()
        } else {
            trimmed.to_string()
        };
        if seen.insert(key) {
            out.push(trimmed.to_string());
        }
    }
    out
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
    let account_id = q.account_id.trim();
    if account_id.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "account_id 不能为空"));
    }
    let sa = st.sa_provision();
    let trimmed_project = q.project_id.trim();
    let inspect = (!trimmed_project.is_empty()).then_some(trimmed_project);
    let projects = sa
        .list_gcp_projects_with_stats(account_id, inspect)
        .await
        .map_err(|e| {
            let safe_msg = sanitize_upstream_error_snippet(&e.to_string());
            sa.emit_log(
                "ERROR",
                "AutoSA",
                format!("读取 GCP 项目失败: {}", safe_msg),
            );
            bad_request_err(safe_msg)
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
    let admin_id = req.drive_admin_account_id.trim();
    if admin_id.is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "drive_admin_account_id 不能为空",
        ));
    }
    let sa = st.sa_provision();
    let drive_ids = normalize_non_empty_list(req.drive_ids, false);
    if drive_ids.len() > MAX_CHECK_DRIVES_IDS {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("单次最多预检 {} 个共享盘", MAX_CHECK_DRIVES_IDS),
        ));
    }
    let mut cands = req.candidate_emails;
    if cands.len() > MAX_CHECK_DRIVES_CANDIDATE_EMAILS {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!(
                "单次最多传入 {} 个候选 SA 邮箱",
                MAX_CHECK_DRIVES_CANDIDATE_EMAILS
            ),
        ));
    }
    let pool_id = req.pool_id.trim().to_string();
    if !pool_id.is_empty() {
        let pool_emails = sa
            .db()
            .run_blocking(move |db| {
                let mut found = Vec::new();
                if let Some(pool) = db.get_pool(&pool_id)? {
                    let acc_map = db.get_accounts_by_ids(&pool.account_ids)?;
                    for aid in &pool.account_ids {
                        if let Some(acc) = acc_map.get(aid) {
                            if acc.is_service_account() && !acc.email.trim().is_empty() {
                                found.push(acc.email.clone());
                            }
                        }
                    }
                }
                Ok(found)
            })
            .await
            .map_err(|e| {
                tracing::error!(error = %e, "Failed to load pool candidate emails for SA drive check");
                err_resp(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "内部服务错误，请查看服务端日志",
                )
            })?;
        cands.extend(pool_emails);
    }
    let cands = normalize_non_empty_list(cands, true);
    let items = sa
        .check_drives_for_sa_provision(admin_id, &drive_ids, &cands)
        .await
        .map_err(|e| {
            let safe_msg = sanitize_upstream_error_snippet(&e.to_string());
            sa.emit_log(
                "ERROR",
                "AutoSA",
                format!("预检共享盘水位失败: {}", safe_msg),
            );
            bad_request_err(safe_msg)
        })?;
    Ok(Json(items))
}

async fn sa_provision_run(
    State(st): State<ApiState>,
    Json(req): Json<SaProvisionRunReq>,
) -> ApiResult<SaProvisionRunReport> {
    if st.is_shutting_down() {
        return Err(err_resp(StatusCode::SERVICE_UNAVAILABLE, "服务正在关闭"));
    }
    let sa = st.sa_provision();
    let report = sa.run_sa_provision(&req).await.map_err(|e| {
        let safe_msg = sanitize_upstream_error_snippet(&e.to_string());
        sa.emit_log(
            "ERROR",
            "AutoSA",
            format!("自动签发/授权 SA 失败: {}", safe_msg),
        );
        bad_request_err(safe_msg)
    })?;
    Ok(Json(report))
}

async fn sa_provision_revoke(
    State(st): State<ApiState>,
    Json(req): Json<SaProvisionRevokeReq>,
) -> ApiResult<SaProvisionRevokeReport> {
    if st.is_shutting_down() {
        return Err(err_resp(StatusCode::SERVICE_UNAVAILABLE, "服务正在关闭"));
    }
    let sa = st.sa_provision();
    let report = sa.revoke_sa_drive_permissions(&req).await.map_err(|e| {
        let safe_msg = sanitize_upstream_error_snippet(&e.to_string());
        sa.emit_log(
            "ERROR",
            "AutoSA",
            format!("收回共享盘权限失败: {}", safe_msg),
        );
        bad_request_err(safe_msg)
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
    let account_id = q.account_id.trim();
    if account_id.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "account_id 不能为空"));
    }
    let sa = st.sa_provision();
    let groups = sa
        .list_org_groups_for_account(account_id)
        .await
        .map_err(|e| {
            let safe_msg = sanitize_upstream_error_snippet(&e.to_string());
            sa.emit_log(
                "ERROR",
                "AutoSA",
                format!("读取域名群组列表失败: {}", safe_msg),
            );
            bad_request_err(safe_msg)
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
    let trimmed_admin = q.drive_admin_account_id.trim();
    let admin = (!trimmed_admin.is_empty()).then_some(trimmed_admin);
    let groups = sa
        .list_free_groups_for_account(admin)
        .await
        .map_err(|e| bad_request_err(sanitize_upstream_error_snippet(&e.to_string())))?;
    Ok(Json(groups))
}

async fn sa_provision_cleanup(
    State(st): State<ApiState>,
    Json(req): Json<SaCleanupReq>,
) -> ApiResult<SaCleanupReport> {
    if st.is_shutting_down() {
        return Err(err_resp(StatusCode::SERVICE_UNAVAILABLE, "服务正在关闭"));
    }
    let sa = st.sa_provision();
    let report = sa.run_sa_cleanup(&req).await.map_err(|e| {
        let safe_msg = sanitize_upstream_error_snippet(&e.to_string());
        sa.emit_log("ERROR", "AutoSA", format!("完整清理 SA 失败: {}", safe_msg));
        bad_request_err(safe_msg)
    })?;
    Ok(Json(report))
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "tests/sa_provision.rs"]
mod tests;

#[cfg(test)]
mod edge_case_tests {
    use super::*;
    use crate::api::build_router;
    use crate::api::test_support::build_test_api_state;
    use axum::body::Body;
    use axum::http::{header, Request};
    use serde_json::json;
    use tower::ServiceExt;

    #[test]
    fn normalize_non_empty_list_trims_and_deduplicates() {
        let emails = normalize_non_empty_list(
            vec![
                "  ".into(),
                " SA1@Demo.iam.gserviceaccount.com ".into(),
                "sa1@demo.iam.gserviceaccount.com".into(),
                "sa2@demo.iam.gserviceaccount.com".into(),
            ],
            true,
        );
        assert_eq!(
            emails,
            vec![
                "SA1@Demo.iam.gserviceaccount.com",
                "sa2@demo.iam.gserviceaccount.com"
            ]
        );

        let drives = normalize_non_empty_list(
            vec![" ".into(), "td-1".into(), " td-1 ".into(), "TD-1".into()],
            false,
        );
        assert_eq!(drives, vec!["td-1", "TD-1"]);
    }

    #[tokio::test]
    async fn sa_provision_rejects_blank_account_ids_and_shutdown_mutations() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "test-admin-token".into();
        let mut state = build_test_api_state(tmp.path(), &cfg);
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        state.shutdown_rx = shutdown_rx;
        let app = build_router(state.clone());

        for uri in [
            "/api/sa-provision/gcp-projects?account_id=%20%20",
            "/api/sa-provision/org-groups?account_id=%20",
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("GET")
                        .uri(uri)
                        .header(header::AUTHORIZATION, "Bearer test-admin-token")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "GET {}", uri);
        }

        let blank_admin_check = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/sa-provision/check-drives")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, "Bearer test-admin-token")
                    .body(Body::from(
                        json!({
                            "drive_admin_account_id": "   ",
                            "drive_ids": [],
                            "pool_id": "",
                            "candidate_emails": []
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(blank_admin_check.status(), StatusCode::BAD_REQUEST);

        shutdown_tx.send(true).unwrap();

        let shutdown_cases = [
            (
                "/api/sa-provision/run",
                json!({
                    "generate_sas": false,
                    "gcp_account_id": "a",
                    "project_id": "",
                    "drive_admin_account_id": "b",
                    "drive_ids": []
                }),
            ),
            (
                "/api/sa-provision/revoke",
                json!({
                    "drive_admin_account_id": "b",
                    "drive_ids": [],
                    "dry_run": true
                }),
            ),
            (
                "/api/sa-provision/cleanup",
                json!({
                    "dry_run": true,
                    "pool_id": "",
                    "account_ids": []
                }),
            ),
        ];
        for (uri, payload) in shutdown_cases {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(uri)
                        .header(header::CONTENT_TYPE, "application/json")
                        .header(header::AUTHORIZATION, "Bearer test-admin-token")
                        .body(Body::from(payload.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::SERVICE_UNAVAILABLE,
                "POST {} during shutdown must return 503",
                uri
            );
        }

        state.coord.shutdown_log_writer().await;
    }
}
