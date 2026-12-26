use super::super::{err_resp, ApiResult, ApiState};
use super::{pool_internal_err, validate_pool_id};
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};
use serde_json::json;
use std::collections::HashSet;

pub(super) async fn get_pool_sa_emails(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let pid = validate_pool_id(&id)?.to_string();
    let (pool, emails) = st
        .coord
        .db
        .run_blocking(move |db| {
            let Some(pool) = db.get_pool(&pid)? else {
                return Ok(None);
            };
            let acc_map = db.get_accounts_by_ids(&pool.account_ids)?;
            let mut seen = HashSet::new();
            let mut emails = Vec::new();
            for aid in &pool.account_ids {
                if let Some(acc) = acc_map.get(aid) {
                    // Strictly export Service Account emails only (never personal OAuth emails or secrets)
                    let email = acc.email.trim();
                    if acc.is_service_account()
                        && !email.is_empty()
                        && !email.chars().any(char::is_control)
                        && seen.insert(email.to_ascii_lowercase())
                    {
                        emails.push(email.to_string());
                    }
                }
            }
            Ok(Some((pool, emails)))
        })
        .await
        .map_err(pool_internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "号池不存在"))?;
    let chunks: Vec<Vec<String>> = emails.chunks(10).map(<[String]>::to_vec).collect();
    Ok(Json(json!({
        "pool_id": pool.id,
        "pool_name": pool.name,
        "count": emails.len(),
        "emails": emails,
        "chunks": chunks,
    })))
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::api::build_router;
    use crate::api::test_support::{build_test_api_state, read_json_body};
    use crate::models::{
        AccountPool, AppConfig, GoogleAccount, GoogleAuthType, PoolScheduleStrategy,
    };
    use axum::body::Body;
    use axum::http::{header, Request};
    use chrono::Utc;
    use tower::ServiceExt;

    #[tokio::test]
    async fn get_pool_sa_emails_returns_404_for_missing_pool_and_chunks_only_sa_emails() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "sa-email-token".into();
        let state = build_test_api_state(tmp.path(), &cfg);
        let app = build_router(state.clone());

        let missing = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/pools/nonexistent/sa-emails")
                    .header(header::AUTHORIZATION, "Bearer sa-email-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        // Seed 12 SA accounts, 1 SA with blank email, and 1 personal OAuth account.
        let mut account_ids = Vec::new();
        for i in 0..12 {
            let id = format!("sa-exp-{i}");
            let acc = GoogleAccount {
                id: id.clone(),
                name: format!("SA {i}"),
                email: format!("  sa-{i}@demo.iam.gserviceaccount.com  "),
                auth_type: GoogleAuthType::ServiceAccount,
                client_id: String::new(),
                client_secret: String::new(),
                refresh_token: String::new(),
                sa_private_key: String::new(),
                sa_project_id: "proj-exp".into(),
                sa_token_uri: String::new(),
                oauth_scopes: String::new(),
                qps_limit: None,
                enabled: true,
                read_only_lock: true,
                created_at: Utc::now(),
            };
            state.coord.db.upsert_account(&acc).await.unwrap();
            account_ids.push(id);
        }

        let blank_sa = GoogleAccount {
            id: "sa-blank".into(),
            name: "Blank SA".into(),
            email: "   ".into(),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: "proj-exp".into(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            created_at: Utc::now(),
        };
        let personal_oauth = GoogleAccount {
            id: "oauth-personal".into(),
            name: "Personal".into(),
            email: "private-owner@gmail.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "sec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            created_at: Utc::now(),
        };
        state.coord.db.upsert_account(&blank_sa).await.unwrap();
        state
            .coord
            .db
            .upsert_account(&personal_oauth)
            .await
            .unwrap();
        account_ids.push(blank_sa.id);
        account_ids.push(personal_oauth.id);
        account_ids.push("ghost-account-id".into());

        let pool = AccountPool {
            id: "pool-sa-export".into(),
            name: "Export Pool".into(),
            description: String::new(),
            account_ids,
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 4,
            cooldown_base_secs: 15,
            created_at: Utc::now(),
        };
        state.coord.db.upsert_pool(&pool).await.unwrap();

        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/pools/pool-sa-export/sa-emails")
                    .header(header::AUTHORIZATION, "Bearer sa-email-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = read_json_body(resp).await;
        assert_eq!(body["pool_id"], "pool-sa-export");
        assert_eq!(body["pool_name"], "Export Pool");
        assert_eq!(body["count"], 12);
        let emails = body["emails"].as_array().unwrap();
        assert_eq!(emails.len(), 12);
        assert_eq!(emails[0], "sa-0@demo.iam.gserviceaccount.com");
        assert!(!body.to_string().contains("private-owner@gmail.com"));

        let chunks = body["chunks"].as_array().unwrap();
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].as_array().unwrap().len(), 10);
        assert_eq!(chunks[1].as_array().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn get_pool_sa_emails_rejects_blank_id_and_deduplicates_duplicate_emails() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.api_token = "sa-dedup-token".into();
        let state = build_test_api_state(tmp.path(), &cfg);

        for (id, email) in [
            ("sa-dup-1", "shared@demo.iam.gserviceaccount.com"),
            ("sa-dup-2", "  SHARED@demo.iam.gserviceaccount.com  "),
            ("sa-ctrl-bad", "evil\r\n@demo.iam.gserviceaccount.com"),
            ("sa-uniq-3", "unique@demo.iam.gserviceaccount.com"),
        ] {
            let acc = GoogleAccount {
                id: id.into(),
                name: id.into(),
                email: email.into(),
                auth_type: GoogleAuthType::ServiceAccount,
                client_id: String::new(),
                client_secret: String::new(),
                refresh_token: String::new(),
                sa_private_key: String::new(),
                sa_project_id: "proj-dup".into(),
                sa_token_uri: String::new(),
                oauth_scopes: String::new(),
                qps_limit: None,
                enabled: true,
                read_only_lock: true,
                created_at: Utc::now(),
            };
            state.coord.db.upsert_account(&acc).await.unwrap();
        }
        state
            .coord
            .db
            .upsert_pool(&AccountPool {
                id: "pool-dup-emails".into(),
                name: "Dup Email Pool".into(),
                description: String::new(),
                account_ids: vec![
                    "sa-dup-1".into(),
                    "sa-dup-2".into(),
                    "sa-ctrl-bad".into(),
                    "sa-uniq-3".into(),
                ],
                strategy: PoolScheduleStrategy::LeastInflight,
                max_concurrency: 4,
                cooldown_base_secs: 15,
                created_at: Utc::now(),
            })
            .await
            .unwrap();

        let app = build_router(state);
        let bad_id = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/pools/%20%20/sa-emails")
                    .header(header::AUTHORIZATION, "Bearer sa-dedup-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad_id.status(), StatusCode::BAD_REQUEST);

        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/pools/pool-dup-emails/sa-emails")
                    .header(header::AUTHORIZATION, "Bearer sa-dedup-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = read_json_body(resp).await;
        assert_eq!(body["count"], 2);
        assert_eq!(
            body["emails"],
            json!([
                "shared@demo.iam.gserviceaccount.com",
                "unique@demo.iam.gserviceaccount.com"
            ])
        );
    }
}
