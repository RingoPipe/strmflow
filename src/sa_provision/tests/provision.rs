use super::{
    blank_provision_req, make_oauth_admin, make_sa_key_b64, make_test_account, make_test_drive,
    new_mock_http_service, new_test_service, MockProvisionRuntime,
};
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::{AccountPool, PoolScheduleStrategy};
use crate::sa_provision::provision::resolve_provision_auth_mode;
use crate::sa_provision::SaProvisionService;
use chrono::Utc;
use parking_lot::Mutex;
use std::sync::Arc;
use uuid::Uuid;

#[tokio::test]
async fn test_run_sa_provision_rejects_unsupported_auth_mode_and_active_job_duplication() {
    let (tmp_dir, _db, svc, runtime) = new_test_service("strmflow_sa_prov_guard");

    // Default auth_mode resolution when blank
    let blank_no_drives = blank_provision_req("");
    assert_eq!(
        resolve_provision_auth_mode(&blank_no_drives).unwrap(),
        "generate_only"
    );
    let mut blank_with_drives = blank_provision_req("");
    blank_with_drives.drive_ids = vec!["drv_1".into()];
    assert_eq!(
        resolve_provision_auth_mode(&blank_with_drives).unwrap(),
        "direct_sa"
    );

    // Unsupported auth_mode must be rejected before starting a job
    let bad_req = blank_provision_req("magic_mode");
    let err = svc.run_sa_provision(&bad_req).await.unwrap_err();
    assert!(
        err.to_string().contains("不支持的授权模式: magic_mode"),
        "unexpected error: {}",
        err
    );
    assert!(!svc.has_active_job("sa_provision", "global"));

    // Active job duplication must be rejected while another sa_provision job holds the slot
    let active_guard = svc.begin_job(
        "sa_provision",
        "global",
        "全自动 SA 签发器",
        "测试占位",
        "running",
    );
    let dup_req = blank_provision_req("generate_only");
    let dup_err = svc.run_sa_provision(&dup_req).await.unwrap_err();
    assert!(
        dup_err.to_string().contains("正在运行"),
        "unexpected duplicate-job error: {}",
        dup_err
    );
    drop(active_guard);

    // Once released, generate_only with generate_sas=false completes cleanly with 0 targets
    let report = svc.run_sa_provision(&dup_req).await.unwrap();
    assert_eq!(report.auth_mode, "generate_only");
    assert_eq!(report.created_sa_count, 0);
    assert!(!report.cancelled);
    assert!(!svc.has_active_job("sa_provision", "global"));
    assert!(
        runtime
            .logs
            .lock()
            .iter()
            .any(|(level, scope, _)| level == "SUCCESS" && scope == "AutoSA"),
        "expected completion log emitted through SaProvisionRuntime"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_sa_provision_service_from_coordinator_shares_job_tracking_and_logs() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "strmflow_sa_coord_bridge_{}",
        Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);
    let svc = SaProvisionService::from_coordinator(&coord);

    // Active job held by SyncCoordinator blocks SaProvisionService::run_sa_provision.
    let guard = coord.begin_job("sa_provision", "global", "Test", "Test", "running");
    assert!(svc.has_active_job("sa_provision", "global"));
    let req = blank_provision_req("generate_only");
    assert!(svc.run_sa_provision(&req).await.is_err());
    drop(guard);

    // Completing a provision run emits logs into SyncCoordinator's realtime log buffer.
    let rep = svc.run_sa_provision(&req).await.unwrap();
    assert_eq!(rep.auth_mode, "generate_only");
    assert!(
        coord
            .get_buffered_logs()
            .iter()
            .any(|ev| ev.scope == "AutoSA" && ev.level == "SUCCESS"),
        "expected SaProvisionService logs to flow into SyncCoordinator log buffer"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_provision_phase_a_rollback_on_key_and_jwt_errors_and_pool_attach() {
    use axum::extract::Path;
    use axum::http::StatusCode;
    use axum::routing::{delete, get, post};
    use axum::{Json, Router};
    use serde_json::json;

    let deleted_sas: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let deleted_sas_c = Arc::clone(&deleted_sas);

    let router = Router::new()
        .route(
            "/v1/projects/:pid/services/:svc",
            get(|| async { (StatusCode::OK, Json(json!({"state": "ENABLED"}))) }),
        )
        .route(
            "/v1/projects/:pid/serviceAccounts",
            get(|| async { (StatusCode::OK, Json(json!({"accounts": []}))) }).post(
                |Path(pid): Path<String>, Json(body): Json<serde_json::Value>| async move {
                    let aid = body
                        .get("accountId")
                        .and_then(|v| v.as_str())
                        .unwrap_or("sa");
                    let email = format!("{}@{}.iam.gserviceaccount.com", aid, pid);
                    (StatusCode::OK, Json(json!({"email": email})))
                },
            ),
        )
        .route(
            "/v1/projects/:pid/serviceAccounts/:email/keys",
            post(|Path((pid, email)): Path<(String, String)>| async move {
                if email.starts_with("sf-sa-02@") {
                    return (
                        StatusCode::FORBIDDEN,
                        Json(json!({"error": {"code": 403, "message": "PERMISSION_DENIED"}})),
                    );
                }
                let pem = if email.starts_with("sf-sa-03@") {
                    "not-a-valid-private-key"
                } else {
                    crate::gdrive::test_sa_private_key_pem()
                };
                let b64 = make_sa_key_b64(&pid, &email, pem);
                (StatusCode::OK, Json(json!({"privateKeyData": b64})))
            }),
        )
        .route(
            "/v1/projects/:pid/serviceAccounts/:email",
            delete(move |Path((_pid, email)): Path<(String, String)>| {
                let del = Arc::clone(&deleted_sas_c);
                async move {
                    del.lock().push(email);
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
        new_mock_http_service("strmflow_prov_key_jwt", &base_url);
    let gcp_acc = make_oauth_admin("gcp_prov", "gcp@example.com");
    bdb.upsert_account(&gcp_acc).unwrap();
    gdrive.seed_test_access_token("gcp_prov", "mock-token");
    bdb.upsert_pool(&AccountPool {
        id: "pool_target".into(),
        name: "TargetPool".into(),
        description: String::new(),
        account_ids: vec![],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();

    let mut req = blank_provision_req("generate_only");
    req.generate_sas = true;
    req.gcp_account_id = "gcp_prov".into();
    req.project_id = "proj-demo".into();
    req.sa_count = 3;
    req.sa_name_prefix = "sf-sa".into();
    req.pool_id = "pool_target".into();

    let report = svc.run_sa_provision(&req).await.unwrap();
    assert_eq!(report.created_sa_count, 1);
    assert_eq!(
        report.created_sa_emails,
        vec!["sf-sa-01@proj-demo.iam.gserviceaccount.com".to_string()]
    );
    let deleted = deleted_sas.lock().clone();
    assert_eq!(
        deleted,
        vec![
            "sf-sa-02@proj-demo.iam.gserviceaccount.com".to_string(),
            "sf-sa-03@proj-demo.iam.gserviceaccount.com".to_string(),
        ]
    );
    let pool = bdb.get_pool("pool_target").unwrap().unwrap();
    assert_eq!(pool.account_ids.len(), 1);
    assert!(bdb.get_account(&pool.account_ids[0]).unwrap().is_some());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_provision_phase_a_rollback_on_cancel_in_create_and_key_stages() {
    use axum::extract::Path;
    use axum::http::StatusCode;
    use axum::routing::{delete, get, post};
    use axum::{Json, Router};
    use serde_json::json;
    use std::sync::atomic::{AtomicU8, Ordering};

    // Mode 0: cancel during create_sa_chunk after first SA; Mode 1: cancel during key issuance on 2nd SA
    let mode = Arc::new(AtomicU8::new(0));
    let deleted_sas: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let runtime_holder: Arc<Mutex<Option<Arc<MockProvisionRuntime>>>> = Arc::new(Mutex::new(None));

    let mode_create = Arc::clone(&mode);
    let mode_key = Arc::clone(&mode);
    let rt_create = Arc::clone(&runtime_holder);
    let rt_key = Arc::clone(&runtime_holder);
    let deleted_c = Arc::clone(&deleted_sas);

    let router = Router::new()
        .route(
            "/v1/projects/:pid/services/:svc",
            get(|| async { (StatusCode::OK, Json(json!({"state": "ENABLED"}))) }),
        )
        .route(
            "/v1/projects/:pid/serviceAccounts",
            get(|| async { (StatusCode::OK, Json(json!({"accounts": []}))) }).post(
                move |Path(pid): Path<String>, Json(body): Json<serde_json::Value>| {
                    let m = mode_create.load(Ordering::SeqCst);
                    let rt = Arc::clone(&rt_create);
                    async move {
                        let aid = body
                            .get("accountId")
                            .and_then(|v| v.as_str())
                            .unwrap_or("sa");
                        let email = format!("{}@{}.iam.gserviceaccount.com", aid, pid);
                        if m == 0 && aid == "sf-sa-01" {
                            if let Some(r) = rt.lock().as_ref() {
                                if let Some(ctrl) = r.last_control.lock().as_ref() {
                                    ctrl.cancel();
                                }
                            }
                        }
                        (StatusCode::OK, Json(json!({"email": email})))
                    }
                },
            ),
        )
        .route(
            "/v1/projects/:pid/serviceAccounts/:email/keys",
            post(move |Path((pid, email)): Path<(String, String)>| {
                let m = mode_key.load(Ordering::SeqCst);
                let rt = Arc::clone(&rt_key);
                async move {
                    if m == 1 && email.starts_with("sf-sa-02@") {
                        if let Some(r) = rt.lock().as_ref() {
                            if let Some(ctrl) = r.last_control.lock().as_ref() {
                                ctrl.cancel();
                            }
                        }
                        return (
                            StatusCode::NOT_FOUND,
                            Json(json!({"error": {"code": 404, "message": "NOT_FOUND"}})),
                        );
                    }
                    let b64 =
                        make_sa_key_b64(&pid, &email, crate::gdrive::test_sa_private_key_pem());
                    (StatusCode::OK, Json(json!({"privateKeyData": b64})))
                }
            }),
        )
        .route(
            "/v1/projects/:pid/serviceAccounts/:email",
            delete(move |Path((_pid, email)): Path<(String, String)>| {
                let del = Arc::clone(&deleted_c);
                async move {
                    del.lock().push(email);
                    (StatusCode::NO_CONTENT, String::new())
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let (tmp_dir, _db, bdb, gdrive, svc, runtime) =
        new_mock_http_service("strmflow_prov_cancel", &base_url);
    *runtime_holder.lock() = Some(Arc::clone(&runtime));
    let gcp_acc = make_oauth_admin("gcp_cancel", "gcp@example.com");
    bdb.upsert_account(&gcp_acc).unwrap();
    gdrive.seed_test_access_token("gcp_cancel", "mock-token");
    bdb.upsert_pool(&AccountPool {
        id: "pool_cancel".into(),
        name: "CancelPool".into(),
        description: String::new(),
        account_ids: vec![],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();

    let mut req = blank_provision_req("generate_only");
    req.generate_sas = true;
    req.gcp_account_id = "gcp_cancel".into();
    req.project_id = "proj-cancel".into();
    req.sa_count = 3;
    req.sa_name_prefix = "sf-sa".into();
    req.pool_id = "pool_cancel".into();

    // Cancel after first SA created in create_sa_chunk: roll back sf-sa-01
    mode.store(0, Ordering::SeqCst);
    let rep_create_cancel = svc.run_sa_provision(&req).await.unwrap();
    assert!(rep_create_cancel.cancelled);
    assert_eq!(rep_create_cancel.created_sa_count, 0);
    assert_eq!(
        deleted_sas.lock().clone(),
        vec!["sf-sa-01@proj-cancel.iam.gserviceaccount.com".to_string()]
    );
    assert!(bdb
        .get_pool("pool_cancel")
        .unwrap()
        .unwrap()
        .account_ids
        .is_empty());

    // Cancel inside issue_sa_keys_for_chunk on sf-sa-02: roll back sf-sa-02 & sf-sa-03, attach sf-sa-01 to pool
    deleted_sas.lock().clear();
    mode.store(1, Ordering::SeqCst);
    let rep_key_cancel = svc.run_sa_provision(&req).await.unwrap();
    assert!(rep_key_cancel.cancelled);
    assert_eq!(rep_key_cancel.created_sa_count, 1);
    assert_eq!(
        rep_key_cancel.created_sa_emails,
        vec!["sf-sa-01@proj-cancel.iam.gserviceaccount.com".to_string()]
    );
    assert_eq!(
        deleted_sas.lock().clone(),
        vec![
            "sf-sa-02@proj-cancel.iam.gserviceaccount.com".to_string(),
            "sf-sa-03@proj-cancel.iam.gserviceaccount.com".to_string(),
        ]
    );
    let pool = bdb.get_pool("pool_cancel").unwrap().unwrap();
    assert_eq!(pool.account_ids.len(), 1);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_provision_phase_a_rollback_and_pool_attach_on_upsert_account_error() {
    use axum::extract::Path;
    use axum::http::StatusCode;
    use axum::routing::{delete, get, post};
    use axum::{Json, Router};
    use serde_json::json;

    let created_sas: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let deleted_sas: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let created_c = Arc::clone(&created_sas);
    let deleted_c = Arc::clone(&deleted_sas);

    let router = Router::new()
        .route(
            "/v1/projects/:pid/services/:svc",
            get(|| async { (StatusCode::OK, Json(json!({"state": "ENABLED"}))) }),
        )
        .route(
            "/v1/projects/:pid/serviceAccounts",
            get(|| async { (StatusCode::OK, Json(json!({"accounts": []}))) }).post(
                move |Path(pid): Path<String>, Json(body): Json<serde_json::Value>| {
                    let created = Arc::clone(&created_c);
                    async move {
                        let aid = body
                            .get("accountId")
                            .and_then(|v| v.as_str())
                            .unwrap_or("sa");
                        let email = format!("{}@{}.iam.gserviceaccount.com", aid, pid);
                        created.lock().push(email.clone());
                        (StatusCode::OK, Json(json!({"email": email})))
                    }
                },
            ),
        )
        .route(
            "/v1/projects/:pid/serviceAccounts/:email/keys",
            post(|Path((pid, email)): Path<(String, String)>| async move {
                let b64 = make_sa_key_b64(&pid, &email, crate::gdrive::test_sa_private_key_pem());
                (StatusCode::OK, Json(json!({"privateKeyData": b64})))
            }),
        )
        .route(
            "/v1/projects/:pid/serviceAccounts/:email",
            delete(move |Path((_pid, email)): Path<(String, String)>| {
                let del = Arc::clone(&deleted_c);
                async move {
                    del.lock().push(email);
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
        new_mock_http_service("strmflow_prov_db_err", &base_url);
    let gcp_acc = make_oauth_admin("gcp_db_err", "gcp@example.com");
    bdb.upsert_account(&gcp_acc).unwrap();
    gdrive.seed_test_access_token("gcp_db_err", "mock-token");
    bdb.upsert_pool(&AccountPool {
        id: "pool_db_err".into(),
        name: "DbErrPool".into(),
        description: String::new(),
        account_ids: vec![],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();

    // Inject a deterministic SQLite error on the 2nd SA insert while allowing pool upsert to succeed
    {
        let conn = rusqlite::Connection::open(tmp_dir.join("test.db")).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER fail_second_sa BEFORE INSERT ON gd_accounts
             WHEN NEW.json LIKE '%sf-sa-02@%'
             BEGIN
                 SELECT RAISE(ABORT, 'injected_upsert_failure');
             END;",
        )
        .unwrap();
    }

    let mut req = blank_provision_req("generate_only");
    req.generate_sas = true;
    req.gcp_account_id = "gcp_db_err".into();
    req.project_id = "proj-dberr".into();
    req.sa_count = 10;
    req.sa_name_prefix = "sf-sa".into();
    req.pool_id = "pool_db_err".into();

    let report = svc.run_sa_provision(&req).await.unwrap();
    assert_eq!(report.created_sa_count, 1);
    assert_eq!(
        report.created_sa_emails,
        vec!["sf-sa-01@proj-dberr.iam.gserviceaccount.com".to_string()]
    );
    assert!(report
        .errors
        .iter()
        .any(|e| e.contains("injected_upsert_failure")));
    assert!(report
        .steps
        .iter()
        .any(|s| s.stage == "sa_persist" && !s.ok));

    // Only the first chunk (8 SAs) should have been created; SAs 02..=08 must be rolled back
    assert_eq!(created_sas.lock().len(), 8);
    let deleted = deleted_sas.lock().clone();
    assert_eq!(deleted.len(), 7);
    assert!(!deleted
        .iter()
        .any(|e| e == "sf-sa-01@proj-dberr.iam.gserviceaccount.com"));
    for idx in 2..=8 {
        let expected = format!("sf-sa-{:02}@proj-dberr.iam.gserviceaccount.com", idx);
        assert!(
            deleted.contains(&expected),
            "expected rollback for {}, got {:?}",
            expected,
            deleted
        );
    }

    // Already-persisted sf-sa-01 must still be attached to the target pool
    let pool = bdb.get_pool("pool_db_err").unwrap().unwrap();
    assert_eq!(pool.account_ids.len(), 1);
    let persisted = bdb.get_account(&pool.account_ids[0]).unwrap().unwrap();
    assert_eq!(
        persisted.email,
        "sf-sa-01@proj-dberr.iam.gserviceaccount.com"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_provision_phase_a_db_write_failure_on_first_sa_skips_phase_b_for_existing_pool() {
    use axum::extract::Path;
    use axum::http::StatusCode;
    use axum::routing::{delete, get, post};
    use axum::{Json, Router};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let deleted_sas: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let drive_perm_hits = Arc::new(AtomicUsize::new(0));
    let deleted_c = Arc::clone(&deleted_sas);
    let drive_list_hits_c = Arc::clone(&drive_perm_hits);
    let drive_post_hits_c = Arc::clone(&drive_perm_hits);

    let router = Router::new()
        .route(
            "/v1/projects/:pid/services/:svc",
            get(|| async { (StatusCode::OK, Json(json!({"state": "ENABLED"}))) }),
        )
        .route(
            "/v1/projects/:pid/serviceAccounts",
            get(|| async { (StatusCode::OK, Json(json!({"accounts": []}))) }).post(
                |Path(pid): Path<String>, Json(body): Json<serde_json::Value>| async move {
                    let aid = body
                        .get("accountId")
                        .and_then(|v| v.as_str())
                        .unwrap_or("sa");
                    let email = format!("{}@{}.iam.gserviceaccount.com", aid, pid);
                    (StatusCode::OK, Json(json!({"email": email})))
                },
            ),
        )
        .route(
            "/v1/projects/:pid/serviceAccounts/:email/keys",
            post(|Path((pid, email)): Path<(String, String)>| async move {
                let b64 = make_sa_key_b64(&pid, &email, crate::gdrive::test_sa_private_key_pem());
                (StatusCode::OK, Json(json!({"privateKeyData": b64})))
            }),
        )
        .route(
            "/v1/projects/:pid/serviceAccounts/:email",
            delete(move |Path((_pid, email)): Path<(String, String)>| {
                let del = Arc::clone(&deleted_c);
                async move {
                    del.lock().push(email);
                    (StatusCode::NO_CONTENT, String::new())
                }
            }),
        )
        .route(
            "/drive/v3/files/:drive_id/permissions",
            get(move || {
                let hits = Arc::clone(&drive_list_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    (StatusCode::OK, Json(json!({"permissions": []})))
                }
            })
            .post(move || {
                let hits = Arc::clone(&drive_post_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    (StatusCode::OK, Json(json!({"id": "perm_new"})))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let (tmp_dir, _db, bdb, gdrive, svc, _runtime) =
        new_mock_http_service("strmflow_prov_db_err_sa1", &base_url);
    let gcp_acc = make_oauth_admin("gcp_db1", "gcp@example.com");
    let drive_admin = make_oauth_admin("drive_admin_db1", "admin@example.com");
    let existing_sa = make_test_account(
        "sa_existing",
        "sa-existing@proj-old.iam.gserviceaccount.com",
        true,
        "proj-old",
    );
    for a in [&gcp_acc, &drive_admin, &existing_sa] {
        bdb.upsert_account(a).unwrap();
    }
    gdrive.seed_test_access_token("gcp_db1", "mock-token");
    gdrive.seed_test_access_token("drive_admin_db1", "mock-token");
    bdb.upsert_pool(&AccountPool {
        id: "pool_existing".into(),
        name: "ExistingPool".into(),
        description: String::new(),
        account_ids: vec!["sa_existing".into()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();
    bdb.upsert_drive(&make_test_drive(
        "drv_direct",
        "DirectDrive",
        "drive_admin_db1",
        "",
        "pool_existing",
    ))
    .unwrap();

    // Fail upsert_account on the very first new SA
    {
        let conn = rusqlite::Connection::open(tmp_dir.join("test.db")).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER fail_first_sa BEFORE INSERT ON gd_accounts
             WHEN NEW.json LIKE '%sf-sa-01@%'
             BEGIN
                 SELECT RAISE(ABORT, 'injected_first_sa_upsert_failure');
             END;",
        )
        .unwrap();
    }

    let mut req = blank_provision_req("direct_sa");
    req.generate_sas = true;
    req.gcp_account_id = "gcp_db1".into();
    req.project_id = "proj-db1".into();
    req.sa_count = 3;
    req.sa_name_prefix = "sf-sa".into();
    req.pool_id = "pool_existing".into();
    req.drive_admin_account_id = "drive_admin_db1".into();
    req.drive_ids = vec!["drv_direct".into()];

    let report = svc.run_sa_provision(&req).await.unwrap();
    assert_eq!(report.created_sa_count, 0);
    assert!(report.target_sa_emails.is_empty());
    assert_eq!(report.drive_perms_created, 0);
    assert_eq!(report.drive_perms_updated, 0);
    assert_eq!(
        drive_perm_hits.load(Ordering::SeqCst),
        0,
        "Phase B must not touch Drive permissions for pre-existing pool SAs after Phase A DB write failure"
    );
    assert!(report
        .errors
        .iter()
        .any(|e| e.contains("injected_first_sa_upsert_failure")));
    assert_eq!(
        deleted_sas.lock().clone(),
        vec![
            "sf-sa-01@proj-db1.iam.gserviceaccount.com".to_string(),
            "sf-sa-02@proj-db1.iam.gserviceaccount.com".to_string(),
            "sf-sa-03@proj-db1.iam.gserviceaccount.com".to_string(),
        ]
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_provision_input_validation_and_direct_sa_partial_drive_failures() {
    use axum::{
        extract::Path as AxumPath, http::StatusCode, response::IntoResponse, routing::get, Json,
        Router,
    };

    let created_on_drives = Arc::new(Mutex::new(Vec::<String>::new()));
    let cod_srv = Arc::clone(&created_on_drives);

    let app = Router::new()
        .route(
            "/drive/v3/drives/:drive_id",
            get(|AxumPath(drive_id): AxumPath<String>| async move {
                let can_manage = drive_id != "drv_no_admin";
                Json(serde_json::json!({
                    "id": drive_id,
                    "capabilities": { "canManageMembers": can_manage },
                    "restrictions": { "domainUsersOnly": false }
                }))
            }),
        )
        .route(
            "/drive/v3/files/:drive_id/permissions",
            get(|AxumPath(drive_id): AxumPath<String>| async move {
                if drive_id == "drv_full" {
                    let perms: Vec<serde_json::Value> = (0..595)
                        .map(|i| {
                            serde_json::json!({
                                "id": format!("p-{}", i),
                                "type": "user",
                                "role": "reader",
                                "emailAddress": format!("u{}@example.com", i)
                            })
                        })
                        .collect();
                    return Json(serde_json::json!({ "permissions": perms }));
                }
                Json(serde_json::json!({ "permissions": [] }))
            })
            .post(move |AxumPath(drive_id): AxumPath<String>| {
                let cod = Arc::clone(&cod_srv);
                async move {
                    cod.lock().push(drive_id);
                    (
                        StatusCode::OK,
                        Json(serde_json::json!({ "id": "perm-new" })),
                    )
                        .into_response()
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base_url = format!("http://{}", addr);

    let (tmp_dir, _db, bdb, gdrive, svc, _runtime) =
        new_mock_http_service("strmflow_prov_direct_partial", &base_url);
    let rw_admin = make_oauth_admin("rw_adm", "admin@example.com");
    let mut ro_admin = make_oauth_admin("ro_adm", "ro@example.com");
    ro_admin.read_only_lock = true;
    let sa = make_test_account("sa_p", "sa-p@demo.iam.gserviceaccount.com", true, "demo");
    for a in [&rw_admin, &ro_admin, &sa] {
        bdb.upsert_account(a).unwrap();
    }
    for (id, name) in [
        ("drv_no_admin", "NoAdminDrive"),
        ("drv_full", "FullDrive"),
        ("drv_good", "GoodDrive"),
    ] {
        bdb.upsert_drive(&make_test_drive(id, name, "rw_adm", "", ""))
            .unwrap();
    }
    gdrive.seed_test_access_token("rw_adm", "mock-token");
    gdrive.seed_test_access_token("sa_p", "mock-token");

    // Phase A rejects a Service Account as gcp_account_id.
    let mut bad_gcp = blank_provision_req("generate_only");
    bad_gcp.generate_sas = true;
    bad_gcp.gcp_account_id = "sa_p".into();
    assert!(svc
        .run_sa_provision(&bad_gcp)
        .await
        .unwrap_err()
        .to_string()
        .contains("人类 OAuth"));

    // Phase B direct_sa rejects missing drives, missing SAs, and read-only admin.
    let mut no_drives = blank_provision_req("direct_sa");
    no_drives.account_ids = vec!["sa_p".into()];
    no_drives.drive_admin_account_id = "rw_adm".into();
    assert!(svc
        .run_sa_provision(&no_drives)
        .await
        .unwrap_err()
        .to_string()
        .contains("目标共享盘"));

    let mut no_sas = blank_provision_req("direct_sa");
    no_sas.drive_ids = vec!["drv_good".into()];
    no_sas.drive_admin_account_id = "rw_adm".into();
    assert!(svc
        .run_sa_provision(&no_sas)
        .await
        .unwrap_err()
        .to_string()
        .contains("Service Account"));

    let mut ro_direct = blank_provision_req("direct_sa");
    ro_direct.account_ids = vec!["sa_p".into()];
    ro_direct.drive_ids = vec!["drv_good".into()];
    ro_direct.drive_admin_account_id = "ro_adm".into();
    assert!(svc
        .run_sa_provision(&ro_direct)
        .await
        .unwrap_err()
        .to_string()
        .contains("只读保护"));

    // Phase B org_group rejects empty group_email and missing org admin.
    let bad_org_email = blank_provision_req("org_group");
    assert!(svc
        .run_sa_provision(&bad_org_email)
        .await
        .unwrap_err()
        .to_string()
        .contains("群组邮箱"));

    let mut bad_org_admin = blank_provision_req("org_group");
    bad_org_admin.group_email = "sa@example.com".into();
    bad_org_admin.org_group_account_id = "missing_org".into();
    assert!(svc
        .run_sa_provision(&bad_org_admin)
        .await
        .unwrap_err()
        .to_string()
        .contains("域名群组管理员"));

    // Direct SA partial failure: canManageMembers=false and 600-member headroom errors isolate cleanly while GoodDrive succeeds.
    let mut partial_req = blank_provision_req("direct_sa");
    partial_req.account_ids = vec!["sa_p".into()];
    partial_req.drive_admin_account_id = "rw_adm".into();
    partial_req.drive_ids = vec!["drv_no_admin".into(), "drv_full".into(), "drv_good".into()];
    let report = svc.run_sa_provision(&partial_req).await.unwrap();
    assert_eq!(report.drive_perms_created, 1);
    assert_eq!(
        created_on_drives.lock().clone(),
        vec!["drv_good".to_string()]
    );
    assert!(report
        .steps
        .iter()
        .any(|s| s.stage == "drive_check" && !s.ok && s.message.contains("NoAdminDrive")));
    assert!(report
        .steps
        .iter()
        .any(|s| s.stage == "headroom" && !s.ok && s.message.contains("FullDrive")));
    assert!(report
        .steps
        .iter()
        .any(|s| s.stage == "direct_sa" && s.ok && s.message.contains("GoodDrive")));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
