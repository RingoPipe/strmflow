use super::super::{err_resp, ApiResult, ApiState};
use super::{
    pool_internal_err, validate_pool_id, validate_pool_identifier, validate_pool_text,
    MAX_POOL_ACCOUNT_IDS, MAX_POOL_CONCURRENCY, MAX_POOL_DESCRIPTION_CHARS, MAX_POOL_ID_CHARS,
    MAX_POOL_NAME_CHARS,
};
use crate::models::{AccountPool, PoolScheduleStrategy};
use axum::{
    extract::{Path as AxumPath, Query, State},
    http::StatusCode,
    Json,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;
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
            let drive_roles = match db.list_account_drive_roles() {
                Ok(roles) => roles,
                Err(err) => {
                    tracing::warn!(
                        error = %err,
                        "Failed to load account drive roles while listing pools"
                    );
                    Vec::new()
                }
            };
            Ok((pools, accts, drive_roles))
        })
        .await
        .map_err(pool_internal_err)?;
    let health = st.coord.gdrive.pool().get_account_health_snapshots(&accts);
    Ok(Json(json!({
        "pools": pools,
        "health": health,
        "drive_roles": drive_roles,
    })))
}

fn dedup_and_validate_account_ids(
    account_ids: Vec<String>,
) -> Result<Vec<String>, (StatusCode, Json<serde_json::Value>)> {
    if account_ids.len() > MAX_POOL_ACCOUNT_IDS {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("单个号池最多包含 {MAX_POOL_ACCOUNT_IDS} 个账号"),
        ));
    }
    let mut seen = HashSet::with_capacity(account_ids.len());
    let mut dedup_ids = Vec::with_capacity(account_ids.len());
    for aid in account_ids {
        let trimmed = aid.trim();
        if trimmed.is_empty() {
            continue;
        }
        let validated = validate_pool_identifier(trimmed, MAX_POOL_ID_CHARS, "账号 ID")?;
        if seen.insert(validated.to_string()) {
            dedup_ids.push(validated.to_string());
        }
    }
    Ok(dedup_ids)
}

async fn save_pool_inner(
    st: &ApiState,
    id_opt: Option<String>,
    req: UpsertPoolReq,
) -> ApiResult<AccountPool> {
    let name = validate_pool_text(&req.name, MAX_POOL_NAME_CHARS, true, "号池名称")?;
    if name.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "请填写号池名称"));
    }
    let description = validate_pool_text(
        &req.description,
        MAX_POOL_DESCRIPTION_CHARS,
        false,
        "号池描述",
    )?;
    let normalized_id = match id_opt {
        Some(raw) if !raw.trim().is_empty() => Some(validate_pool_id(&raw)?.to_string()),
        _ => None,
    };
    let dedup_ids = dedup_and_validate_account_ids(req.account_ids)?;
    let name_owned = name.to_string();
    let description_owned = description.to_string();
    let strategy = req.strategy;
    let max_concurrency = req.max_concurrency.min(MAX_POOL_CONCURRENCY);
    let cooldown_base_secs = req.cooldown_base_secs.clamp(5, 600);
    let pool = st
        .coord
        .db
        .run_blocking_write(move |db| {
            let existing = match normalized_id.as_deref() {
                Some(pid) => db.get_pool(pid)?,
                None => None,
            };
            let pool = AccountPool {
                id: existing
                    .as_ref()
                    .map(|e| e.id.clone())
                    .or(normalized_id)
                    .unwrap_or_else(|| format!("pool-{}", Uuid::new_v4().simple())),
                name: name_owned,
                description: description_owned,
                account_ids: dedup_ids,
                strategy,
                max_concurrency,
                cooldown_base_secs,
                created_at: existing.map_or_else(Utc::now, |e| e.created_at),
            };
            db.upsert_pool(&pool)?;
            Ok(pool)
        })
        .await
        .map_err(pool_internal_err)?;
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
    let validated_id = validate_pool_id(&id)?.to_string();
    save_pool_inner(&st, Some(validated_id), req).await
}

pub(super) async fn delete_pool(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<DeletePoolQuery>,
) -> ApiResult<serde_json::Value> {
    let pid = validate_pool_id(&id)?;
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "服务正在关闭，无法删除号池",
        ));
    }
    st.coord
        .db
        .get_pool(pid)
        .await
        .map_err(pool_internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "号池不存在"))?;
    let (deleted_sa_count, unbound_drives) = st
        .sa_provision()
        .delete_pool_with_options(pid, q.delete_sa_members)
        .await
        .map_err(pool_internal_err)?;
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

    #[tokio::test]
    async fn upsert_and_delete_pool_enforce_input_bounds_and_id_sanitization() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "pool-bounds-token".into();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state);

        // Overlong name, control chars in name, overlong description, and traversal ID return 400.
        let oversized_ids: Vec<String> = (0..=MAX_POOL_ACCOUNT_IDS)
            .map(|i| format!("acc-{i}"))
            .collect();
        for (label, payload) in [
            (
                "overlong name",
                json!({ "name": "a".repeat(MAX_POOL_NAME_CHARS + 1) }),
            ),
            ("control char in name", json!({ "name": "Pool\nInjected" })),
            (
                "overlong description",
                json!({ "name": "Valid", "description": "d".repeat(MAX_POOL_DESCRIPTION_CHARS + 1) }),
            ),
            (
                "traversal pool id",
                json!({ "id": "../escape", "name": "Valid" }),
            ),
            (
                "control char account id",
                json!({ "name": "Valid", "account_ids": ["acc\0bad"] }),
            ),
            (
                "too many account_ids",
                json!({ "name": "Valid", "account_ids": oversized_ids }),
            ),
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/pools")
                        .header(header::AUTHORIZATION, "Bearer pool-bounds-token")
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(payload.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "case={label}");
        }

        // Whitespace-only path ID on PUT and DELETE is rejected with 400.
        for (method, uri, body) in [
            (
                "PUT",
                "/api/pools/%20%20",
                Body::from(json!({ "name": "Valid" }).to_string()),
            ),
            ("DELETE", "/api/pools/%20%20", Body::empty()),
        ] {
            let mut builder = Request::builder()
                .method(method)
                .uri(uri)
                .header(header::AUTHORIZATION, "Bearer pool-bounds-token");
            if method == "PUT" {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
            }
            let resp = app
                .clone()
                .oneshot(builder.body(body).unwrap())
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "{method} {uri}");
        }

        // max_concurrency preserves 0 (auto) and clamps values above MAX_POOL_CONCURRENCY.
        let auto_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/pools")
                    .header(header::AUTHORIZATION, "Bearer pool-bounds-token")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({ "name": "Auto Pool", "max_concurrency": 0 }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(auto_resp.status(), StatusCode::OK);
        assert_eq!(read_json_body(auto_resp).await["max_concurrency"], 0);

        let high_resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/pools")
                    .header(header::AUTHORIZATION, "Bearer pool-bounds-token")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({ "name": "High Pool", "max_concurrency": 9999 }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(high_resp.status(), StatusCode::OK);
        assert_eq!(
            read_json_body(high_resp).await["max_concurrency"],
            MAX_POOL_CONCURRENCY
        );
    }

    #[test]
    fn pool_internal_err_omits_raw_internal_details() {
        let (status, Json(body)) = pool_internal_err("sqlite constraint failed: secret_col");
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        let msg = body["error"].as_str().unwrap_or_default();
        assert!(!msg.contains("sqlite"));
        assert!(!msg.contains("secret_col"));
    }

    #[tokio::test]
    async fn delete_pool_returns_503_during_shutdown() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "pool-shutdown-token".into();
        let mut state = build_test_api_state(tmp.path(), &cfg);
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        state.shutdown_rx = shutdown_rx;
        let app = build_router(state);

        shutdown_tx.send(true).unwrap();
        let resp = app
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri("/api/pools/pool-1")
                    .header(header::AUTHORIZATION, "Bearer pool-shutdown-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    }
}
