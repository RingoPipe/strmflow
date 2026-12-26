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

const fn default_pool_conc_api() -> usize {
    4
}

const fn default_pool_cd_api() -> u64 {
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
        created_at: existing.map_or_else(Utc::now, |e| e.created_at),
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

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::api::build_router;
    use crate::api::test_support::{build_test_api_state, read_json_body};
    use crate::models::{AppConfig, DriveRecord, GoogleAccount, GoogleAuthType};
    use axum::body::Body;
    use axum::http::{header, Request};
    use tower::ServiceExt;

    fn sample_sa_account(id: &str, email: &str) -> GoogleAccount {
        GoogleAccount {
            id: id.into(),
            name: id.into(),
            email: email.into(),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: "proj-1".into(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            created_at: Utc::now(),
        }
    }

    #[tokio::test]
    async fn upsert_pool_validates_name_dedups_accounts_clamps_cooldown_and_preserves_created_at() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "pool-crud-token".into();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state.clone());

        // Unauthenticated caller receives 401.
        let unauth = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/pools")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        // Blank name is rejected with 400.
        let blank_name = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/pools")
                    .header(header::AUTHORIZATION, "Bearer pool-crud-token")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({ "name": "   " }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(blank_name.status(), StatusCode::BAD_REQUEST);

        // Valid create trims fields, deduplicates account_ids in order, and clamps cooldown low.
        let created_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/pools")
                    .header(header::AUTHORIZATION, "Bearer pool-crud-token")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "name": "  Primary Pool  ",
                            "description": "  Main SA pool  ",
                            "account_ids": [" acc-1 ", "", "acc-2", "acc-1", "  "],
                            "cooldown_base_secs": 1
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(created_resp.status(), StatusCode::OK);
        let created = read_json_body(created_resp).await;
        let pool_id = created["id"].as_str().unwrap().to_string();
        assert!(pool_id.starts_with("pool-"));
        assert_eq!(created["name"], "Primary Pool");
        assert_eq!(created["description"], "Main SA pool");
        assert_eq!(created["account_ids"], json!(["acc-1", "acc-2"]));
        assert_eq!(created["max_concurrency"], 4);
        assert_eq!(created["cooldown_base_secs"], 5);
        let original_created_at = created["created_at"].as_str().unwrap().to_string();

        // Update via PUT /api/pools/:id clamps cooldown high and preserves created_at.
        let updated_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri(format!("/api/pools/{pool_id}"))
                    .header(header::AUTHORIZATION, "Bearer pool-crud-token")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "id": "ignored-body-id",
                            "name": "Updated Pool",
                            "account_ids": ["acc-2"],
                            "cooldown_base_secs": 9999
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(updated_resp.status(), StatusCode::OK);
        let updated = read_json_body(updated_resp).await;
        assert_eq!(updated["id"], pool_id);
        assert_eq!(updated["name"], "Updated Pool");
        assert_eq!(updated["cooldown_base_secs"], 600);
        assert_eq!(updated["created_at"], original_created_at);

        // GET /api/pools returns the saved pool, health, and drive_roles arrays.
        let list_resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/pools")
                    .header(header::AUTHORIZATION, "Bearer pool-crud-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(list_resp.status(), StatusCode::OK);
        let list_body = read_json_body(list_resp).await;
        assert_eq!(list_body["pools"].as_array().unwrap().len(), 1);
        assert!(list_body["health"].is_array());
        assert!(list_body["drive_roles"].is_array());
    }

    #[tokio::test]
    async fn delete_pool_handles_missing_and_optional_sa_member_deletion() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "pool-del-token".into();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state.clone());

        // Deleting a nonexistent pool returns 404.
        let missing = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri("/api/pools/no-such-pool")
                    .header(header::AUTHORIZATION, "Bearer pool-del-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        // Seed two pools with SA accounts and a bound drive.
        let sa_keep = sample_sa_account("sa-keep", "keep@demo.iam.gserviceaccount.com");
        let sa_drop = sample_sa_account("sa-drop", "drop@demo.iam.gserviceaccount.com");
        state.coord.db.upsert_account(&sa_keep).await.unwrap();
        state.coord.db.upsert_account(&sa_drop).await.unwrap();

        let pool_keep = AccountPool {
            id: "pool-keep-sa".into(),
            name: "Keep SA".into(),
            description: String::new(),
            account_ids: vec![sa_keep.id.clone()],
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 4,
            cooldown_base_secs: 15,
            created_at: Utc::now(),
        };
        let pool_drop = AccountPool {
            id: "pool-drop-sa".into(),
            name: "Drop SA".into(),
            description: String::new(),
            account_ids: vec![sa_drop.id.clone()],
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 4,
            cooldown_base_secs: 15,
            created_at: Utc::now(),
        };
        state.coord.db.upsert_pool(&pool_keep).await.unwrap();
        state.coord.db.upsert_pool(&pool_drop).await.unwrap();
        state
            .coord
            .db
            .upsert_drive(&DriveRecord {
                drive_id: "drv-bound".into(),
                account_id: sa_keep.id.clone(),
                watch_account_id: String::new(),
                pool_id: pool_keep.id.clone(),
                pull_concurrency_mode: "auto".into(),
                pull_concurrency: 0,
                pull_stream_cap: 0,
                pull_calibrated_at: None,
                drive_name: "Bound Drive".into(),
                remark: String::new(),
                is_team_drive: true,
                start_page_token: String::new(),
                watch_channel_id: String::new(),
                watch_resource_id: String::new(),
                watch_expiration: None,
                total_nodes: 0,
                last_full_sync_at: None,
                last_inc_sync_at: None,
                provider_type: Default::default(),
                provider_config_json: "{}".into(),
            })
            .await
            .unwrap();

        // Default delete (delete_sa_members=false) unbinds drives and retains SA account.
        let del_keep = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri("/api/pools/pool-keep-sa")
                    .header(header::AUTHORIZATION, "Bearer pool-del-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(del_keep.status(), StatusCode::OK);
        let del_keep_body = read_json_body(del_keep).await;
        assert_eq!(del_keep_body["ok"], true);
        assert_eq!(del_keep_body["deleted_sa_count"], 0);
        assert_eq!(del_keep_body["unbound_drives"], json!(["Bound Drive"]));
        assert!(state
            .coord
            .db
            .get_account("sa-keep")
            .await
            .unwrap()
            .is_some());

        // Delete with delete_sa_members=true removes the pool's SA member.
        let del_drop = app
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri("/api/pools/pool-drop-sa?delete_sa_members=true")
                    .header(header::AUTHORIZATION, "Bearer pool-del-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(del_drop.status(), StatusCode::OK);
        let del_drop_body = read_json_body(del_drop).await;
        assert_eq!(del_drop_body["deleted_sa_count"], 1);
        assert!(state
            .coord
            .db
            .get_account("sa-drop")
            .await
            .unwrap()
            .is_none());
    }
}
