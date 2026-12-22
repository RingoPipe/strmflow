use super::{
    blank_cleanup_req, make_oauth_admin, make_test_account, make_test_drive, new_mock_http_service,
};
use crate::models::{AccountPool, PoolScheduleStrategy};
use chrono::Utc;
use std::sync::Arc;

#[tokio::test]
async fn test_cleanup_stage_1_failure_gating_list_group_and_per_account() {
    use axum::extract::Path;
    use axum::http::StatusCode;
    use axum::routing::{delete, get};
    use axum::{Json, Router};
    use serde_json::json;
    use std::sync::atomic::{AtomicU8, Ordering};

    // Mode 0: list permissions fails; Mode 1: group revoke fails; Mode 2: per-SA partial revoke failure
    let mode = Arc::new(AtomicU8::new(0));
    let mode_list = Arc::clone(&mode);
    let mode_del = Arc::clone(&mode);

    let router = Router::new()
        .route(
            "/drive/v3/files/drv_s1/permissions",
            get(move || {
                let m = mode_list.load(Ordering::SeqCst);
                async move {
                    if m == 0 {
                        return (
                            StatusCode::FORBIDDEN,
                            Json(json!({"error": {"code": 403, "message": "list denied"}})),
                        );
                    }
                    let perms = if m == 1 {
                        json!({
                            "permissions": [
                                {
                                    "id": "perm_grp",
                                    "type": "group",
                                    "role": "reader",
                                    "emailAddress": "sa-group@example.com",
                                    "displayName": "SA Group"
                                }
                            ]
                        })
                    } else {
                        json!({
                            "permissions": [
                                {
                                    "id": "perm_ok",
                                    "type": "user",
                                    "role": "reader",
                                    "emailAddress": "sa-ok@demo-proj.iam.gserviceaccount.com",
                                    "displayName": "SA OK"
                                },
                                {
                                    "id": "perm_fail",
                                    "type": "user",
                                    "role": "reader",
                                    "emailAddress": "sa-fail@demo-proj.iam.gserviceaccount.com",
                                    "displayName": "SA Fail"
                                }
                            ]
                        })
                    };
                    (StatusCode::OK, Json(perms))
                }
            }),
        )
        .route(
            "/drive/v3/files/drv_s1/permissions/:perm_id",
            delete(move |Path(perm_id): Path<String>| {
                let m = mode_del.load(Ordering::SeqCst);
                async move {
                    if (m == 1 && perm_id == "perm_grp") || (m == 2 && perm_id == "perm_fail") {
                        return (
                            StatusCode::FORBIDDEN,
                            "permission revoke denied".to_string(),
                        );
                    }
                    (StatusCode::NO_CONTENT, String::new())
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let (tmp_dir, _db, bdb, gdrive, svc, _runtime) =
        new_mock_http_service("strmflow_s1_gate", &base_url);
    let admin = make_oauth_admin("admin_s1", "admin@example.com");
    let sa_ok = make_test_account(
        "sa_ok",
        "sa-ok@demo-proj.iam.gserviceaccount.com",
        true,
        "demo-proj",
    );
    let sa_fail = make_test_account(
        "sa_fail",
        "sa-fail@demo-proj.iam.gserviceaccount.com",
        true,
        "demo-proj",
    );
    for a in [&admin, &sa_ok, &sa_fail] {
        bdb.upsert_account(a).unwrap();
    }
    gdrive.seed_test_access_token("admin_s1", "mock-token");
    bdb.upsert_pool(&AccountPool {
        id: "pool_s1".into(),
        name: "PoolS1".into(),
        description: String::new(),
        account_ids: vec!["sa_ok".into(), "sa_fail".into()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();
    bdb.upsert_drive(&make_test_drive(
        "drv_s1", "DriveS1", "admin_s1", "", "pool_s1",
    ))
    .unwrap();

    let mut req = blank_cleanup_req();
    req.dry_run = false;
    req.pool_id = "pool_s1".into();
    req.revoke_drive_permissions = true;
    req.drive_admin_account_id = "admin_s1".into();
    req.drive_ids = vec!["drv_s1".into()];
    req.group_email = "sa-group@example.com".into();
    req.delete_local_sas = true;
    req.delete_pool = true;

    // Listing drive permissions fails: retain all local SAs and the pool
    mode.store(0, Ordering::SeqCst);
    let rep_list_err = svc.run_sa_cleanup(&req).await.unwrap();
    assert_eq!(rep_list_err.local_sas_deleted, 0);
    assert!(!rep_list_err.pool_deleted);
    assert!(bdb.get_account("sa_ok").unwrap().is_some());
    assert!(bdb.get_account("sa_fail").unwrap().is_some());
    assert!(bdb.get_pool("pool_s1").unwrap().is_some());
    assert!(rep_list_err
        .steps
        .iter()
        .any(|s| s.stage == "drive_revoke" && !s.ok));
    assert!(rep_list_err
        .steps
        .iter()
        .any(|s| s.stage == "local_cleanup" && !s.ok));

    // Shared group revoke fails: retain all local SAs and the pool
    mode.store(1, Ordering::SeqCst);
    let rep_grp_err = svc.run_sa_cleanup(&req).await.unwrap();
    assert_eq!(rep_grp_err.local_sas_deleted, 0);
    assert!(!rep_grp_err.pool_deleted);
    assert!(bdb.get_account("sa_ok").unwrap().is_some());
    assert!(bdb.get_account("sa_fail").unwrap().is_some());
    assert!(bdb.get_pool("pool_s1").unwrap().is_some());
    assert!(rep_grp_err
        .steps
        .iter()
        .any(|s| s.stage == "drive_revoke" && !s.ok));
    assert!(rep_grp_err
        .steps
        .iter()
        .any(|s| s.stage == "local_cleanup" && !s.ok));

    // Individual SA revoke fails only for sa_fail: delete sa_ok, retain sa_fail and pool
    mode.store(2, Ordering::SeqCst);
    req.group_email.clear();
    let rep_partial = svc.run_sa_cleanup(&req).await.unwrap();
    assert_eq!(rep_partial.drive_revoked, 1);
    assert_eq!(rep_partial.local_sas_deleted, 1);
    assert!(!rep_partial.pool_deleted);
    assert!(bdb.get_account("sa_ok").unwrap().is_none());
    assert!(bdb.get_account("sa_fail").unwrap().is_some());
    assert!(bdb.get_pool("pool_s1").unwrap().is_some());
    assert!(rep_partial
        .steps
        .iter()
        .any(|s| s.stage == "drive_revoke" && !s.ok));
    assert!(rep_partial
        .steps
        .iter()
        .any(|s| s.stage == "local_cleanup" && !s.ok));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_cleanup_stage_2_failure_gating_list_member_and_delete_group() {
    use axum::extract::Path;
    use axum::http::StatusCode;
    use axum::routing::{delete, get};
    use axum::{Json, Router};
    use serde_json::json;
    use std::sync::atomic::{AtomicU8, Ordering};

    // Mode 0: list members fails; Mode 1: remove sa_fail fails; Mode 2: delete group fails
    let mode = Arc::new(AtomicU8::new(0));
    let mode_list = Arc::clone(&mode);
    let mode_rm = Arc::clone(&mode);
    let mode_del = Arc::clone(&mode);

    let router = Router::new()
        .route(
            "/admin/directory/v1/groups/:group/members",
            get(move || {
                let m = mode_list.load(Ordering::SeqCst);
                async move {
                    if m == 0 {
                        return (
                            StatusCode::FORBIDDEN,
                            Json(json!({"error": {"code": 403, "message": "admin list denied"}})),
                        );
                    }
                    (
                        StatusCode::OK,
                        Json(json!({
                            "members": [
                                {"email": "sa-ok@demo-proj.iam.gserviceaccount.com"},
                                {"email": "sa-fail@demo-proj.iam.gserviceaccount.com"}
                            ]
                        })),
                    )
                }
            }),
        )
        .route(
            "/admin/directory/v1/groups/:group/members/:member",
            delete(move |Path((_group, member)): Path<(String, String)>| {
                let m = mode_rm.load(Ordering::SeqCst);
                async move {
                    if m == 1 && member.contains("sa-fail") {
                        return (StatusCode::FORBIDDEN, "remove member denied".to_string());
                    }
                    (StatusCode::NO_CONTENT, String::new())
                }
            }),
        )
        .route(
            "/admin/directory/v1/groups/:group",
            delete(move || {
                let m = mode_del.load(Ordering::SeqCst);
                async move {
                    if m == 2 {
                        return (StatusCode::FORBIDDEN, "delete group denied".to_string());
                    }
                    (StatusCode::NO_CONTENT, String::new())
                }
            }),
        )
        .route(
            "/v1/groups:lookup",
            get(|| async {
                (
                    StatusCode::FORBIDDEN,
                    Json(json!({"error": {"code": 403, "message": "ci lookup denied"}})),
                )
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let (tmp_dir, _db, bdb, gdrive, svc, _runtime) =
        new_mock_http_service("strmflow_s2_gate", &base_url);
    let org_admin = make_oauth_admin("org_admin", "org@example.com");
    let sa_ok = make_test_account(
        "sa_ok",
        "sa-ok@demo-proj.iam.gserviceaccount.com",
        true,
        "demo-proj",
    );
    let sa_fail = make_test_account(
        "sa_fail",
        "sa-fail@demo-proj.iam.gserviceaccount.com",
        true,
        "demo-proj",
    );
    for a in [&org_admin, &sa_ok, &sa_fail] {
        bdb.upsert_account(a).unwrap();
    }
    gdrive.seed_test_access_token("org_admin", "mock-token");
    bdb.upsert_pool(&AccountPool {
        id: "pool_s2".into(),
        name: "PoolS2".into(),
        description: String::new(),
        account_ids: vec!["sa_ok".into(), "sa_fail".into()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();

    let mut req = blank_cleanup_req();
    req.dry_run = false;
    req.pool_id = "pool_s2".into();
    req.group_email = "sa-pool@example.com".into();
    req.remove_from_org_group = true;
    req.delete_org_group = true;
    req.org_group_account_id = "org_admin".into();
    req.delete_local_sas = true;
    req.delete_pool = true;

    // Listing group members fails: retain all local SAs and the pool
    mode.store(0, Ordering::SeqCst);
    let rep_list_err = svc.run_sa_cleanup(&req).await.unwrap();
    assert_eq!(rep_list_err.local_sas_deleted, 0);
    assert!(!rep_list_err.pool_deleted);
    assert!(bdb.get_account("sa_ok").unwrap().is_some());
    assert!(bdb.get_account("sa_fail").unwrap().is_some());
    assert!(bdb.get_pool("pool_s2").unwrap().is_some());
    assert!(rep_list_err
        .steps
        .iter()
        .any(|s| s.stage == "org_group_members" && !s.ok));
    assert!(rep_list_err
        .steps
        .iter()
        .any(|s| s.stage == "local_cleanup" && !s.ok));

    // Removing sa_fail fails while sa_ok succeeds: delete sa_ok, retain sa_fail and pool
    mode.store(1, Ordering::SeqCst);
    req.delete_org_group = false;
    let rep_rm_err = svc.run_sa_cleanup(&req).await.unwrap();
    assert_eq!(rep_rm_err.org_group_members_removed, 1);
    assert_eq!(rep_rm_err.local_sas_deleted, 1);
    assert!(!rep_rm_err.pool_deleted);
    assert!(bdb.get_account("sa_ok").unwrap().is_none());
    assert!(bdb.get_account("sa_fail").unwrap().is_some());
    assert!(bdb.get_pool("pool_s2").unwrap().is_some());
    assert!(rep_rm_err
        .steps
        .iter()
        .any(|s| s.stage == "org_group_members" && !s.ok));
    assert!(rep_rm_err
        .steps
        .iter()
        .any(|s| s.stage == "local_cleanup" && !s.ok));

    // Group deletion fails after member removal succeeds: local SA deleted, pool retained
    mode.store(2, Ordering::SeqCst);
    req.delete_org_group = true;
    let rep_del_err = svc.run_sa_cleanup(&req).await.unwrap();
    assert_eq!(rep_del_err.local_sas_deleted, 1);
    assert!(!rep_del_err.org_group_deleted);
    assert!(!rep_del_err.pool_deleted);
    assert!(bdb.get_account("sa_fail").unwrap().is_none());
    assert!(bdb.get_pool("pool_s2").unwrap().is_some());
    assert!(rep_del_err
        .steps
        .iter()
        .any(|s| s.stage == "org_group_delete" && !s.ok));
    assert!(rep_del_err
        .steps
        .iter()
        .any(|s| s.stage == "local_cleanup" && !s.ok));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_cleanup_stage_2_delete_group_without_member_removal_retains_local_sas_and_pool() {
    use axum::http::StatusCode;
    use axum::routing::{delete, get};
    use axum::{Json, Router};
    use serde_json::json;

    let router = Router::new()
        .route(
            "/admin/directory/v1/groups/:group",
            delete(|| async { (StatusCode::FORBIDDEN, "delete group denied".to_string()) }),
        )
        .route(
            "/v1/groups:lookup",
            get(|| async {
                (
                    StatusCode::FORBIDDEN,
                    Json(json!({"error": {"code": 403, "message": "ci lookup denied"}})),
                )
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let (tmp_dir, _db, bdb, gdrive, svc, _runtime) =
        new_mock_http_service("strmflow_s2_del_only", &base_url);
    let org_admin = make_oauth_admin("org_admin", "org@example.com");
    let sa_1 = make_test_account(
        "sa_1",
        "sa-1@demo-proj.iam.gserviceaccount.com",
        true,
        "demo-proj",
    );
    let sa_2 = make_test_account(
        "sa_2",
        "sa-2@demo-proj.iam.gserviceaccount.com",
        true,
        "demo-proj",
    );
    for a in [&org_admin, &sa_1, &sa_2] {
        bdb.upsert_account(a).unwrap();
    }
    gdrive.seed_test_access_token("org_admin", "mock-token");
    bdb.upsert_pool(&AccountPool {
        id: "pool_s2_del".into(),
        name: "PoolS2DelOnly".into(),
        description: String::new(),
        account_ids: vec!["sa_1".into(), "sa_2".into()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();

    // remove_from_org_group = false, delete_org_group = true fails -> retain all local SAs and pool
    let mut req = blank_cleanup_req();
    req.dry_run = false;
    req.pool_id = "pool_s2_del".into();
    req.group_email = "sa-pool@example.com".into();
    req.remove_from_org_group = false;
    req.delete_org_group = true;
    req.org_group_account_id = "org_admin".into();
    req.delete_local_sas = true;
    req.delete_pool = true;

    let rep = svc.run_sa_cleanup(&req).await.unwrap();
    assert!(!rep.org_group_deleted);
    assert_eq!(rep.local_sas_deleted, 0);
    assert!(!rep.pool_deleted);
    assert!(bdb.get_account("sa_1").unwrap().is_some());
    assert!(bdb.get_account("sa_2").unwrap().is_some());
    assert!(bdb.get_pool("pool_s2_del").unwrap().is_some());
    assert!(rep
        .steps
        .iter()
        .any(|s| s.stage == "org_group_delete" && !s.ok));
    assert!(rep
        .steps
        .iter()
        .any(|s| s.stage == "local_cleanup" && !s.ok));

    // Even when delete_pool = false, local SAs remain retained and local_cleanup reports ok: false
    req.delete_pool = false;
    let rep_no_pool = svc.run_sa_cleanup(&req).await.unwrap();
    assert_eq!(rep_no_pool.local_sas_deleted, 0);
    assert!(bdb.get_account("sa_1").unwrap().is_some());
    assert!(bdb.get_account("sa_2").unwrap().is_some());
    assert!(rep_no_pool
        .steps
        .iter()
        .any(|s| s.stage == "local_cleanup" && !s.ok));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_cleanup_stage_3_list_error_unknown_state_and_partial_delete_gating() {
    use axum::extract::Path;
    use axum::http::StatusCode;
    use axum::routing::{delete, get};
    use axum::{Json, Router};
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let fail_list = Arc::new(AtomicBool::new(true));
    let delete_hits = Arc::new(AtomicUsize::new(0));
    let fail_list_c = Arc::clone(&fail_list);
    let delete_hits_c = Arc::clone(&delete_hits);

    let router = Router::new()
        .route(
            "/v1/projects/:pid/serviceAccounts",
            get(move || {
                let should_fail = fail_list_c.load(Ordering::SeqCst);
                async move {
                    if should_fail {
                        return (
                            StatusCode::FORBIDDEN,
                            Json(json!({"error": {"code": 403, "message": "iam list denied"}})),
                        );
                    }
                    (
                        StatusCode::OK,
                        Json(json!({
                            "accounts": [
                                {"email": "sa-ok@proj-s3.iam.gserviceaccount.com"},
                                {"email": "sa-fail@proj-s3.iam.gserviceaccount.com"}
                            ]
                        })),
                    )
                }
            }),
        )
        .route(
            "/v1/projects/:pid/serviceAccounts/:email",
            delete(move |Path((_pid, email)): Path<(String, String)>| {
                let hits = Arc::clone(&delete_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    if email.contains("sa-fail") {
                        return (StatusCode::FORBIDDEN, "iam delete denied".to_string());
                    }
                    (StatusCode::NO_CONTENT, String::new())
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let (tmp_dir, _db, bdb, gdrive, svc, _runtime) =
        new_mock_http_service("strmflow_s3_gate", &base_url);
    let gcp_acc = make_oauth_admin("gcp_s3", "gcp@example.com");
    let sa_ok = make_test_account(
        "sa_ok",
        "sa-ok@proj-s3.iam.gserviceaccount.com",
        true,
        "proj-s3",
    );
    let sa_fail = make_test_account(
        "sa_fail",
        "sa-fail@proj-s3.iam.gserviceaccount.com",
        true,
        "proj-s3",
    );
    for a in [&gcp_acc, &sa_ok, &sa_fail] {
        bdb.upsert_account(a).unwrap();
    }
    gdrive.seed_test_access_token("gcp_s3", "mock-token");
    bdb.upsert_pool(&AccountPool {
        id: "pool_s3".into(),
        name: "PoolS3".into(),
        description: String::new(),
        account_ids: vec!["sa_ok".into(), "sa_fail".into()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();

    let mut req = blank_cleanup_req();
    req.dry_run = false;
    req.pool_id = "pool_s3".into();
    req.delete_gcp_sas = true;
    req.gcp_account_id = "gcp_s3".into();
    req.delete_local_sas = true;
    req.delete_pool = true;

    // Listing GCP SAs fails: emit unknown-state errors, skip delete_service_account, retain local records and pool
    let rep_list_err = svc.run_sa_cleanup(&req).await.unwrap();
    assert_eq!(delete_hits.load(Ordering::SeqCst), 0);
    assert_eq!(rep_list_err.gcp_sas.len(), 2);
    for item in &rep_list_err.gcp_sas {
        assert!(
            item.exists_in_gcp,
            "unknown state must keep exists_in_gcp=true"
        );
        assert!(!item.deleted);
        assert!(!item.error.is_empty());
        assert!(
            !item.error.contains("云端已不存在"),
            "must not falsely report absent: {}",
            item.error
        );
    }
    assert_eq!(rep_list_err.local_sas_deleted, 0);
    assert!(!rep_list_err.pool_deleted);
    assert!(bdb.get_account("sa_ok").unwrap().is_some());
    assert!(bdb.get_account("sa_fail").unwrap().is_some());
    assert!(bdb.get_pool("pool_s3").unwrap().is_some());
    assert!(rep_list_err
        .steps
        .iter()
        .any(|s| s.stage == "gcp_sa_delete" && !s.ok));
    assert!(rep_list_err
        .steps
        .iter()
        .any(|s| s.stage == "local_cleanup" && !s.ok));

    // Partial Stage 3 deletion: sa_ok succeeds, sa_fail fails -> Stage 4 deletes only sa_ok and retains pool
    fail_list.store(false, Ordering::SeqCst);
    let rep_partial = svc.run_sa_cleanup(&req).await.unwrap();
    assert_eq!(delete_hits.load(Ordering::SeqCst), 2);
    assert_eq!(rep_partial.gcp_sas_deleted, 1);
    assert_eq!(rep_partial.local_sas_deleted, 1);
    assert!(!rep_partial.pool_deleted);
    assert!(bdb.get_account("sa_ok").unwrap().is_none());
    assert!(bdb.get_account("sa_fail").unwrap().is_some());
    assert!(bdb.get_pool("pool_s3").unwrap().is_some());
    assert!(rep_partial
        .steps
        .iter()
        .any(|s| s.stage == "gcp_sa_delete" && !s.ok));
    assert!(rep_partial
        .steps
        .iter()
        .any(|s| s.stage == "local_cleanup" && !s.ok));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
