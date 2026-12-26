use super::super::{err_resp, service_err, services, ApiResult, ApiState};
use super::{
    pool_internal_err, validate_pool_id, validate_pool_identifier, MAX_POOL_DRIVE_ID_CHARS,
};
use crate::gdrive::GoogleDriveHub;
use crate::models::{mask_email, GoogleAccount};
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::time::Instant;

pub(super) const POOL_ACCOUNT_TEST_CONCURRENCY: usize = 16;
const POOL_ACCOUNT_PROBE_TIMEOUT: Duration = Duration::from_secs(30);

static IN_FLIGHT_POOL_PROBES: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn pool_probe_registry() -> &'static Mutex<HashSet<String>> {
    IN_FLIGHT_POOL_PROBES.get_or_init(|| Mutex::new(HashSet::new()))
}

struct PoolProbeGuard {
    key: String,
}

impl PoolProbeGuard {
    fn try_acquire(kind: &str, pool_id: &str) -> Option<Self> {
        let key = format!("{kind}:{pool_id}");
        let mut set = pool_probe_registry().lock();
        if !set.insert(key.clone()) {
            return None;
        }
        Some(Self { key })
    }
}

impl Drop for PoolProbeGuard {
    fn drop(&mut self) {
        pool_probe_registry().lock().remove(&self.key);
    }
}

#[derive(Deserialize, Default)]
pub(super) struct ProbePoolRolesReq {
    #[serde(default)]
    pub drive_id: String,
}

fn sanitize_probe_message(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("private_key")
        || lower.contains("client_secret")
        || lower.contains("refresh_token")
        || lower.contains("access_token")
        || lower.contains("bearer ")
        || lower.contains("sqlite")
        || lower.contains("rusqlite")
        || lower.contains("begin private key")
    {
        return "凭证校验失败，请查看服务端日志".to_string();
    }
    raw.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(180)
        .collect()
}

pub(super) async fn reset_pool_health(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let pid = validate_pool_id(&id)?;
    let pool = st
        .coord
        .db
        .get_pool(pid)
        .await
        .map_err(pool_internal_err)?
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
    match tokio::time::timeout(
        POOL_ACCOUNT_PROBE_TIMEOUT,
        hub.auth().get_access_token(acc, true),
    )
    .await
    {
        Ok(Ok(_)) => {
            guard.mark_success();
            json!({
                "account_id": acc.id,
                "name": acc.name,
                "email": mask_email(&acc.email),
                "ok": true,
                "latency_ms": u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                "message": "令牌签发正常",
            })
        }
        Ok(Err(e)) => {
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
                "latency_ms": u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                "message": sanitize_probe_message(&msg),
            })
        }
        Err(_) => {
            let msg = format!(
                "令牌签发探测超时（{}s）",
                POOL_ACCOUNT_PROBE_TIMEOUT.as_secs()
            );
            let kind = crate::gdrive::classify_error("timeout");
            guard.mark_error();
            hub.pool()
                .record_pool_error(&acc.id, "", kind, cooldown_base_secs, &msg);
            json!({
                "account_id": acc.id,
                "name": acc.name,
                "email": mask_email(&acc.email),
                "ok": false,
                "latency_ms": u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                "message": msg,
            })
        }
    }
}

pub(super) async fn test_pool_accounts(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let pid = validate_pool_id(&id)?.to_string();
    let _probe_guard = PoolProbeGuard::try_acquire("test", &pid).ok_or_else(|| {
        err_resp(
            StatusCode::CONFLICT,
            "该号池正在进行连通性探测，请勿重复触发",
        )
    })?;
    let (pool, members) = st
        .coord
        .db
        .run_blocking(move |db| {
            let Some(pool) = db.get_pool(&pid)? else {
                return Ok(None);
            };
            let acc_map = db.get_accounts_by_ids(&pool.account_ids)?;
            let members: Vec<GoogleAccount> = pool
                .account_ids
                .iter()
                .filter_map(|aid| acc_map.get(aid).cloned())
                .collect();
            Ok(Some((pool, members)))
        })
        .await
        .map_err(pool_internal_err)?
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
            () = crate::engine::wait_for_shutdown(&mut shutdown_rx) => {
                join_set.abort_all();
                break;
            }
            permit = sem.clone().acquire_owned() => permit.map_err(pool_internal_err)?,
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
            () = crate::engine::wait_for_shutdown(&mut shutdown_rx) => {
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
        if v.get("ok")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
        {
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
    let pid = validate_pool_id(&id)?;
    let _probe_guard = PoolProbeGuard::try_acquire("roles", pid).ok_or_else(|| {
        err_resp(
            StatusCode::CONFLICT,
            "该号池正在进行网盘权限探测，请勿重复触发",
        )
    })?;
    let req_drive_id = match body {
        Some(Json(b)) if !b.drive_id.trim().is_empty() => {
            validate_pool_identifier(&b.drive_id, MAX_POOL_DRIVE_ID_CHARS, "网盘 ID")?.to_string()
        }
        _ => String::new(),
    };
    let outcome = services::pools::probe_pool_drive_roles_service(
        &st.coord,
        pid,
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

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::api::build_router;
    use crate::api::test_support::{build_test_api_state, read_json_body};
    use crate::models::{AccountPool, AppConfig, GoogleAuthType, PoolScheduleStrategy};
    use axum::body::Body;
    use axum::http::{header, Request};
    use chrono::Utc;
    use tower::ServiceExt;

    #[tokio::test]
    async fn reset_pool_health_and_probe_roles_return_404_for_missing_pool() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "probe-404-token".into();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state);

        for uri in [
            "/api/pools/missing/reset-health",
            "/api/pools/missing/test",
            "/api/pools/missing/probe-roles",
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(uri)
                        .header(header::AUTHORIZATION, "Bearer probe-404-token")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::NOT_FOUND, "uri={uri}");
        }
    }

    #[tokio::test]
    async fn reset_pool_health_clears_recorded_errors_and_handles_empty_pool() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "reset-health-token".into();
        let state = build_test_api_state(tmp.path(), &cfg);

        let acc = GoogleAccount {
            id: "acc-health-1".into(),
            name: "Health SA".into(),
            email: "health@demo.iam.gserviceaccount.com".into(),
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
        };
        state.coord.db.upsert_account(&acc).await.unwrap();

        let pool = AccountPool {
            id: "pool-health".into(),
            name: "Health Pool".into(),
            description: String::new(),
            account_ids: vec![acc.id.clone()],
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 4,
            cooldown_base_secs: 30,
            created_at: Utc::now(),
        };
        let empty_pool = AccountPool {
            id: "pool-empty".into(),
            name: "Empty Pool".into(),
            description: String::new(),
            account_ids: Vec::new(),
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 4,
            cooldown_base_secs: 30,
            created_at: Utc::now(),
        };
        state.coord.db.upsert_pool(&pool).await.unwrap();
        state.coord.db.upsert_pool(&empty_pool).await.unwrap();

        let guard = state.coord.gdrive.pool().begin_account_call(&acc.id);
        guard.mark_error();
        let kind = crate::gdrive::classify_error("429 rateLimitExceeded");
        state
            .coord
            .gdrive
            .pool()
            .record_pool_error(&acc.id, "", kind, 30, "429 rateLimitExceeded");
        let before = state
            .coord
            .gdrive
            .pool()
            .get_account_health_snapshots(std::slice::from_ref(&acc));
        assert!(before[0].total_errors > 0 || before[0].consecutive_failures > 0);

        let app = build_router(state.clone());
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/pools/pool-health/reset-health")
                    .header(header::AUTHORIZATION, "Bearer reset-health-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = read_json_body(resp).await;
        assert_eq!(body["ok"], true);
        assert_eq!(body["reset_count"], 1);

        let after = state
            .coord
            .gdrive
            .pool()
            .get_account_health_snapshots(std::slice::from_ref(&acc));
        assert_eq!(after[0].consecutive_failures, 0);

        // Empty pool reset and test both return zero counts.
        let empty_reset = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/pools/pool-empty/reset-health")
                    .header(header::AUTHORIZATION, "Bearer reset-health-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(empty_reset.status(), StatusCode::OK);
        assert_eq!(read_json_body(empty_reset).await["reset_count"], 0);

        let empty_test = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/pools/pool-empty/test")
                    .header(header::AUTHORIZATION, "Bearer reset-health-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(empty_test.status(), StatusCode::OK);
        let empty_test_body = read_json_body(empty_test).await;
        assert_eq!(empty_test_body["total"], 0);
        assert_eq!(empty_test_body["ok_count"], 0);
        assert_eq!(empty_test_body["results"], json!([]));
    }

    #[tokio::test]
    async fn test_pool_accounts_skips_missing_members_preserves_order_and_records_errors() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "probe-order-token".into();
        let state = build_test_api_state(tmp.path(), &cfg);

        // Two invalid SA accounts (missing private key) fail fast without network I/O.
        for (id, name, email) in [
            ("sa-ord-1", "First SA", "first@demo.iam.gserviceaccount.com"),
            (
                "sa-ord-2",
                "Second SA",
                "second@demo.iam.gserviceaccount.com",
            ),
        ] {
            let acc = GoogleAccount {
                id: id.into(),
                name: name.into(),
                email: email.into(),
                auth_type: GoogleAuthType::ServiceAccount,
                client_id: String::new(),
                client_secret: String::new(),
                refresh_token: String::new(),
                sa_private_key: String::new(),
                sa_project_id: "proj-ord".into(),
                sa_token_uri: String::new(),
                oauth_scopes: String::new(),
                qps_limit: None,
                enabled: true,
                read_only_lock: true,
                created_at: Utc::now(),
            };
            state.coord.db.upsert_account(&acc).await.unwrap();
        }

        let pool = AccountPool {
            id: "pool-order".into(),
            name: "Order Pool".into(),
            description: String::new(),
            account_ids: vec![
                "sa-ord-1".into(),
                "deleted-account-id".into(),
                "sa-ord-2".into(),
            ],
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 4,
            cooldown_base_secs: 30,
            created_at: Utc::now(),
        };
        state.coord.db.upsert_pool(&pool).await.unwrap();

        let app = build_router(state);
        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/pools/pool-order/test")
                    .header(header::AUTHORIZATION, "Bearer probe-order-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = read_json_body(resp).await;
        assert_eq!(body["total"], 2);
        assert_eq!(body["ok_count"], 0);
        let results = body["results"].as_array().unwrap();
        assert_eq!(results[0]["account_id"], "sa-ord-1");
        assert_eq!(results[1]["account_id"], "sa-ord-2");
        assert_eq!(results[0]["ok"], false);
        assert_ne!(
            results[0]["email"].as_str().unwrap(),
            "first@demo.iam.gserviceaccount.com"
        );
        assert!(results[0]["message"].as_str().unwrap().chars().count() <= 180);
    }

    #[tokio::test]
    async fn pool_probe_endpoints_reject_invalid_ids_and_sanitize_messages() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "probe-val-token".into();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state);

        // Blank path IDs return 400 across all probe endpoints.
        for uri in [
            "/api/pools/%20%20/reset-health",
            "/api/pools/%20%20/test",
            "/api/pools/%20%20/probe-roles",
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(uri)
                        .header(header::AUTHORIZATION, "Bearer probe-val-token")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "uri={uri}");
        }

        // Invalid drive_id with traversal or control characters returns 400.
        for bad_drive in [
            "../secret",
            "drv\nforged",
            &"d".repeat(MAX_POOL_DRIVE_ID_CHARS + 1),
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/pools/pool-1/probe-roles")
                        .header(header::AUTHORIZATION, "Bearer probe-val-token")
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(json!({ "drive_id": bad_drive }).to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::BAD_REQUEST,
                "drive_id={bad_drive:?}"
            );
        }

        let sanitized = sanitize_probe_message("line1\nline2\r\t\0ok");
        assert!(!sanitized.chars().any(char::is_control));
        assert!(sanitized.contains("line1"));
        assert!(sanitized.contains("ok"));

        // Sensitive tokens, keys, and SQLite errors are redacted completely.
        for raw in [
            "oauth failed: Bearer ya29.secret_token",
            "invalid private_key PEM block",
            "client_secret mismatch",
            "sqlite error: no such table",
        ] {
            let redacted = sanitize_probe_message(raw);
            assert!(!redacted.contains("ya29"));
            assert!(!redacted.contains("private_key"));
            assert!(!redacted.contains("client_secret"));
            assert!(!redacted.contains("sqlite"));
        }
    }

    #[tokio::test]
    async fn pool_probe_endpoints_guard_concurrent_runs() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "probe-guard-token".into();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state);

        // In-flight probe guard returns 409 Conflict for duplicate probes on the same pool.
        let test_guard = PoolProbeGuard::try_acquire("test", "pool-busy").expect("acquire test");
        let roles_guard = PoolProbeGuard::try_acquire("roles", "pool-busy").expect("acquire roles");
        for uri in [
            "/api/pools/pool-busy/test",
            "/api/pools/pool-busy/probe-roles",
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(uri)
                        .header(header::AUTHORIZATION, "Bearer probe-guard-token")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::CONFLICT, "uri={uri}");
        }
        drop(test_guard);
        drop(roles_guard);
    }
}
