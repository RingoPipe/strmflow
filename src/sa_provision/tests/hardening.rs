use super::{
    blank_cleanup_req, blank_provision_req, make_oauth_admin, make_test_account, make_test_drive,
    new_mock_http_service, new_test_service, MockProvisionRuntime,
};
use crate::models::{AccountPool, PoolScheduleStrategy, SaProvisionRevokeReq};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::Utc;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[tokio::test]
async fn test_dry_run_cleanup_does_not_mutate_free_group_history_kv() {
    let (tmp_dir, db, svc, _runtime) = new_test_service("strmflow_sa_dry_kv");

    db.upsert_account(&make_test_account(
        "sa_1",
        "sa_1@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    db.upsert_pool(&AccountPool {
        id: "pool_1".into(),
        name: "Pool 1".into(),
        description: String::new(),
        account_ids: vec!["sa_1".into()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();

    let mut dry_req = blank_cleanup_req();
    dry_req.dry_run = true;
    dry_req.pool_id = "pool_1".into();
    dry_req.group_email = "preview-only@googlegroups.com".into();
    dry_req.delete_local_sas = true;

    let preview = svc.run_sa_cleanup(&dry_req).await.unwrap();
    assert!(preview.dry_run);
    assert!(preview.is_free_google_group);
    assert!(
        svc.list_free_group_history().await.unwrap().is_empty(),
        "dry-run cleanup must not mutate free_group_history KV"
    );

    let mut live_req = dry_req;
    live_req.dry_run = false;
    let live = svc.run_sa_cleanup(&live_req).await.unwrap();
    assert!(!live.dry_run);
    assert_eq!(live.local_sas_deleted, 1);
    let history = svc.list_free_group_history().await.unwrap();
    assert_eq!(history, vec!["preview-only@googlegroups.com".to_string()]);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_revoke_sa_drive_permissions_individual_sa_mode_dedup_and_type_safety() {
    let deleted_ids = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let deleted_ids_c = Arc::clone(&deleted_ids);

    let router = Router::new()
        .route(
            "/token",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "access_token": "mock-token",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    })),
                )
            }),
        )
        .route(
            "/drive/v3/files/drv_1/permissions",
            get(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "permissions": [
                            {
                                "id": "perm_sa",
                                "type": "user",
                                "role": "reader",
                                "emailAddress": "sa1@demo.iam.gserviceaccount.com"
                            },
                            {
                                "id": "perm_owner_gmail",
                                "type": "user",
                                "role": "organizer",
                                "emailAddress": "owner@gmail.com"
                            },
                            {
                                "id": "perm_human_org",
                                "type": "user",
                                "role": "organizer",
                                "emailAddress": "ops@example.com"
                            },
                            {
                                "id": "perm_group",
                                "type": "group",
                                "role": "reader",
                                "emailAddress": "sa-pool@example.com"
                            },
                            {
                                "id": "perm_domain",
                                "type": "domain",
                                "role": "reader",
                                "emailAddress": "sa-pool@example.com"
                            }
                        ]
                    })),
                )
            }),
        )
        .route(
            "/drive/v3/files/drv_1/permissions/:perm_id",
            delete(
                move |axum::extract::Path(perm_id): axum::extract::Path<String>| {
                    let deleted = Arc::clone(&deleted_ids_c);
                    async move {
                        deleted.lock().push(perm_id);
                        (StatusCode::NO_CONTENT, "")
                    }
                },
            ),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let base_url = format!("http://{}", addr);

    let (tmp_dir, _db, bdb, _gdrive, svc, _runtime) =
        new_mock_http_service("strmflow_sa_revoke_safety", &base_url);

    bdb.upsert_account(&make_oauth_admin("admin_1", "admin@example.com"))
        .unwrap();
    bdb.upsert_account(&make_test_account(
        "sa_1",
        "sa1@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    bdb.upsert_drive(&make_test_drive("drv_1", "Drive 1", "admin_1", "", ""))
        .unwrap();

    // Individual SA mode with duplicate whitespace-padded IDs must only revoke perm_sa
    // and must protect the shared org group permission.
    let report = svc
        .revoke_sa_drive_permissions(&SaProvisionRevokeReq {
            drive_admin_account_id: "admin_1".into(),
            drive_ids: vec![" drv_1 ".into(), "drv_1".into()],
            pool_id: String::new(),
            account_ids: vec![" sa_1 ".into(), "sa_1".into()],
            group_email: "sa-pool@example.com".into(),
            dry_run: false,
        })
        .await
        .unwrap();
    assert_eq!(report.matched, 1);
    assert_eq!(report.revoked, 1);
    assert_eq!(*deleted_ids.lock(), vec!["perm_sa".to_string()]);

    // Consumer @gmail.com email supplied as group_email must be rejected and never revoke owner.
    deleted_ids.lock().clear();
    let err = svc
        .revoke_sa_drive_permissions(&SaProvisionRevokeReq {
            drive_admin_account_id: "admin_1".into(),
            drive_ids: vec!["drv_1".into()],
            pool_id: String::new(),
            account_ids: vec![],
            group_email: "owner@gmail.com".into(),
            dry_run: false,
        })
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("不是有效的群组地址"),
        "unexpected error for consumer group email: {}",
        err
    );
    assert!(deleted_ids.lock().is_empty());

    // Workspace user email supplied as group_email must not revoke a type="user" organizer.
    let user_mismatch_report = svc
        .revoke_sa_drive_permissions(&SaProvisionRevokeReq {
            drive_admin_account_id: "admin_1".into(),
            drive_ids: vec!["drv_1".into()],
            pool_id: String::new(),
            account_ids: vec![],
            group_email: "ops@example.com".into(),
            dry_run: false,
        })
        .await
        .unwrap();
    assert_eq!(user_mismatch_report.matched, 0);
    assert_eq!(user_mismatch_report.revoked, 0);
    assert!(deleted_ids.lock().is_empty());

    // Legitimate group email revokes only perm_group and never perm_domain.
    let group_report = svc
        .revoke_sa_drive_permissions(&SaProvisionRevokeReq {
            drive_admin_account_id: "admin_1".into(),
            drive_ids: vec!["drv_1".into()],
            pool_id: String::new(),
            account_ids: vec![],
            group_email: "sa-pool@example.com".into(),
            dry_run: false,
        })
        .await
        .unwrap();
    assert_eq!(group_report.matched, 1);
    assert_eq!(group_report.revoked, 1);
    assert_eq!(*deleted_ids.lock(), vec!["perm_group".to_string()]);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_read_only_and_sa_admin_guards_for_org_and_gcp_stages() {
    let remote_hits = Arc::new(AtomicUsize::new(0));
    let remote_hits_c = Arc::clone(&remote_hits);

    let router = Router::new()
        .route(
            "/token",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "access_token": "mock-token",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    })),
                )
            }),
        )
        .route(
            "/v1/projects/demo/serviceAccounts",
            get(move || {
                let hits = Arc::clone(&remote_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    (
                        StatusCode::OK,
                        Json(json!({
                            "accounts": [
                                {
                                    "email": "sa_1@demo.iam.gserviceaccount.com",
                                    "name": "projects/demo/serviceAccounts/sa_1@demo.iam.gserviceaccount.com"
                                }
                            ]
                        })),
                    )
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let base_url = format!("http://{}", addr);

    let (tmp_dir, _db, bdb, _gdrive, svc, _runtime) =
        new_mock_http_service("strmflow_sa_admin_guards", &base_url);

    let mut ro_oauth = make_oauth_admin("admin_ro", "admin@example.com");
    ro_oauth.read_only_lock = true;
    bdb.upsert_account(&ro_oauth).unwrap();
    bdb.upsert_account(&make_test_account(
        "sa_1",
        "sa_1@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();

    // Live GCP cleanup rejects read-only OAuth admin before any remote IAM call.
    let mut gcp_live = blank_cleanup_req();
    gcp_live.dry_run = false;
    gcp_live.account_ids = vec!["sa_1".into()];
    gcp_live.delete_gcp_sas = true;
    gcp_live.gcp_account_id = "admin_ro".into();
    let err = svc.run_sa_cleanup(&gcp_live).await.unwrap_err();
    assert!(err.to_string().contains("只读保护"), "got: {}", err);
    assert_eq!(remote_hits.load(Ordering::SeqCst), 0);

    // Live GCP cleanup rejects SA account used as gcp_account_id.
    gcp_live.gcp_account_id = "sa_1".into();
    let err = svc.run_sa_cleanup(&gcp_live).await.unwrap_err();
    assert!(err.to_string().contains("OAuth"), "got: {}", err);
    assert_eq!(remote_hits.load(Ordering::SeqCst), 0);

    // Dry-run GCP cleanup allows read-only OAuth admin for read-only listing.
    let mut gcp_dry = blank_cleanup_req();
    gcp_dry.dry_run = true;
    gcp_dry.account_ids = vec!["sa_1".into()];
    gcp_dry.delete_gcp_sas = true;
    gcp_dry.gcp_account_id = "admin_ro".into();
    let dry_report = svc.run_sa_cleanup(&gcp_dry).await.unwrap();
    assert!(dry_report.dry_run);
    assert_eq!(dry_report.gcp_sas_matched, 1);
    assert_eq!(dry_report.gcp_sas_deleted, 0);
    assert_eq!(remote_hits.load(Ordering::SeqCst), 1);

    // Live org group cleanup rejects read-only OAuth admin and SA admin.
    let mut org_live = blank_cleanup_req();
    org_live.dry_run = false;
    org_live.account_ids = vec!["sa_1".into()];
    org_live.remove_from_org_group = true;
    org_live.group_email = "pool@example.com".into();
    org_live.org_group_account_id = "admin_ro".into();
    let err = svc.run_sa_cleanup(&org_live).await.unwrap_err();
    assert!(err.to_string().contains("只读保护"), "got: {}", err);

    org_live.org_group_account_id = "sa_1".into();
    let err = svc.run_sa_cleanup(&org_live).await.unwrap_err();
    assert!(err.to_string().contains("OAuth"), "got: {}", err);

    // Provisioning rejects read-only OAuth admin for GCP setup and org group.
    let mut prov_gcp = blank_provision_req("direct_sa");
    prov_gcp.generate_sas = true;
    prov_gcp.gcp_account_id = "admin_ro".into();
    prov_gcp.project_id = "demo".into();
    let err = svc.run_sa_provision(&prov_gcp).await.unwrap_err();
    assert!(err.to_string().contains("只读保护"), "got: {}", err);

    let mut prov_org = blank_provision_req("org_group");
    prov_org.account_ids = vec!["sa_1".into()];
    prov_org.org_group_account_id = "admin_ro".into();
    prov_org.group_email = "pool@example.com".into();
    let err = svc.run_sa_provision(&prov_org).await.unwrap_err();
    assert!(err.to_string().contains("只读保护"), "got: {}", err);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_upstream_error_secrets_are_redacted_in_report_and_logs() {
    let router = Router::new()
        .route(
            "/token",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "access_token": "mock-token",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    })),
                )
            }),
        )
        .route(
            "/drive/v3/files/drv_err/permissions",
            get(|| async {
                (
                    StatusCode::FORBIDDEN,
                    "upstream failed: Authorization: Bearer ya29.super-secret-bearer \
                     {\"access_token\":\"tok-secret-999\",\"private_key\":\"-----BEGIN PRIVATE KEY-----\\nMIIEvAIBADANBgkqhki\\n-----END PRIVATE KEY-----\"}",
                )
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let base_url = format!("http://{}", addr);

    let (tmp_dir, _db, bdb, _gdrive, svc, runtime) =
        new_mock_http_service("strmflow_sa_secret_redact", &base_url);

    bdb.upsert_account(&make_oauth_admin("admin_1", "admin@example.com"))
        .unwrap();
    bdb.upsert_account(&make_test_account(
        "sa_1",
        "sa1@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    bdb.upsert_drive(&make_test_drive("drv_err", "ErrDrive", "admin_1", "", ""))
        .unwrap();

    let mut req = blank_cleanup_req();
    req.dry_run = false;
    req.account_ids = vec!["sa_1".into()];
    req.revoke_drive_permissions = true;
    req.drive_admin_account_id = "admin_1".into();
    req.drive_ids = vec!["drv_err".into()];

    let report = svc.run_sa_cleanup(&req).await.unwrap();
    assert!(!report.errors.is_empty());

    let mut all_text = report.errors.join("\n");
    for step in &report.steps {
        all_text.push('\n');
        all_text.push_str(&step.message);
    }
    for (_, _, msg) in runtime.logs.lock().iter() {
        all_text.push('\n');
        all_text.push_str(msg);
    }

    assert!(
        !all_text.contains("ya29.super-secret-bearer"),
        "bearer token leaked: {}",
        all_text
    );
    assert!(
        !all_text.contains("tok-secret-999"),
        "access_token leaked: {}",
        all_text
    );
    assert!(
        !all_text.contains("MIIEvAIBADANBgkqhki"),
        "private key leaked: {}",
        all_text
    );
    assert!(
        all_text.contains("[REDACTED"),
        "expected redaction marker in sanitized output: {}",
        all_text
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_cleanup_mid_stage_cancellation_preserves_counts_and_skips_remaining_projects() {
    let delete_hits = Arc::new(AtomicUsize::new(0));
    let proj_b_list_hits = Arc::new(AtomicUsize::new(0));
    let runtime_slot: Arc<parking_lot::Mutex<Option<Arc<MockProvisionRuntime>>>> =
        Arc::new(parking_lot::Mutex::new(None));

    let delete_hits_c = Arc::clone(&delete_hits);
    let runtime_slot_drive = Arc::clone(&runtime_slot);
    let runtime_slot_gcp = Arc::clone(&runtime_slot);
    let proj_b_hits_c = Arc::clone(&proj_b_list_hits);

    let router = Router::new()
        .route(
            "/token",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "access_token": "mock-token",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    })),
                )
            }),
        )
        .route(
            "/drive/v3/files/drv_1/permissions",
            get(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "permissions": [
                            {
                                "id": "perm_1",
                                "type": "user",
                                "role": "reader",
                                "emailAddress": "sa1@proj-a.iam.gserviceaccount.com"
                            },
                            {
                                "id": "perm_2",
                                "type": "user",
                                "role": "reader",
                                "emailAddress": "sa2@proj-b.iam.gserviceaccount.com"
                            }
                        ]
                    })),
                )
            }),
        )
        .route(
            "/drive/v3/files/drv_1/permissions/:perm_id",
            delete(move || {
                let hits = Arc::clone(&delete_hits_c);
                let slot = Arc::clone(&runtime_slot_drive);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    if let Some(rt) = slot.lock().as_ref() {
                        if let Some(ctrl) = rt.last_control.lock().as_ref() {
                            ctrl.cancel();
                        }
                    }
                    (StatusCode::NO_CONTENT, "")
                }
            }),
        )
        .route(
            "/v1/projects/proj-a/serviceAccounts",
            get(move || {
                let slot = Arc::clone(&runtime_slot_gcp);
                async move {
                    if let Some(rt) = slot.lock().as_ref() {
                        if let Some(ctrl) = rt.last_control.lock().as_ref() {
                            ctrl.cancel();
                        }
                    }
                    (
                        StatusCode::OK,
                        Json(json!({
                            "accounts": [
                                {
                                    "email": "sa1@proj-a.iam.gserviceaccount.com",
                                    "name": "projects/proj-a/serviceAccounts/sa1@proj-a.iam.gserviceaccount.com"
                                }
                            ]
                        })),
                    )
                }
            }),
        )
        .route(
            "/v1/projects/proj-b/serviceAccounts",
            get(move || {
                let hits = Arc::clone(&proj_b_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    (StatusCode::OK, Json(json!({ "accounts": [] })))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let base_url = format!("http://{}", addr);

    let (tmp_dir, _db, bdb, _gdrive, svc, runtime) =
        new_mock_http_service("strmflow_sa_cleanup_cancel", &base_url);
    *runtime_slot.lock() = Some(Arc::clone(&runtime));

    bdb.upsert_account(&make_oauth_admin("admin_1", "admin@example.com"))
        .unwrap();
    bdb.upsert_account(&make_test_account(
        "sa_1",
        "sa1@proj-a.iam.gserviceaccount.com",
        true,
        "proj-a",
    ))
    .unwrap();
    bdb.upsert_account(&make_test_account(
        "sa_2",
        "sa2@proj-b.iam.gserviceaccount.com",
        true,
        "proj-b",
    ))
    .unwrap();
    bdb.upsert_drive(&make_test_drive("drv_1", "Drive 1", "admin_1", "", ""))
        .unwrap();

    // Cancel after revoking the first permission so the second is neither counted nor deleted.
    let mut drive_req = blank_cleanup_req();
    drive_req.dry_run = false;
    drive_req.account_ids = vec!["sa_1".into(), "sa_2".into()];
    drive_req.revoke_drive_permissions = true;
    drive_req.drive_admin_account_id = "admin_1".into();
    drive_req.drive_ids = vec!["drv_1".into()];

    let drive_report = svc.run_sa_cleanup(&drive_req).await.unwrap();
    assert!(drive_report.cancelled);
    assert_eq!(delete_hits.load(Ordering::SeqCst), 1);
    assert_eq!(drive_report.drive_matched, drive_report.drive_items.len());
    assert_eq!(drive_report.drive_revoked, 1);

    // Cancel during the first project discovery so the second project is never queried.
    let mut gcp_req = blank_cleanup_req();
    gcp_req.dry_run = false;
    gcp_req.account_ids = vec!["sa_1".into(), "sa_2".into()];
    gcp_req.delete_gcp_sas = true;
    gcp_req.gcp_account_id = "admin_1".into();

    let gcp_report = svc.run_sa_cleanup(&gcp_req).await.unwrap();
    assert!(gcp_report.cancelled);
    assert_eq!(
        proj_b_list_hits.load(Ordering::SeqCst),
        0,
        "second GCP project must not be queried after cancellation"
    );
    assert_eq!(gcp_report.gcp_sas_deleted, 0);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_provision_phase_b_cancel_skips_phase_c_and_direct_sa_partial_error_marks_failed() {
    let drv2_grant_hits = Arc::new(AtomicUsize::new(0));
    let cancel_on_drv1 = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let fail_drv2 = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let runtime_slot: Arc<parking_lot::Mutex<Option<Arc<MockProvisionRuntime>>>> =
        Arc::new(parking_lot::Mutex::new(None));

    let cancel_on_drv1_c = Arc::clone(&cancel_on_drv1);
    let runtime_slot_c = Arc::clone(&runtime_slot);
    let drv2_hits_c = Arc::clone(&drv2_grant_hits);
    let fail_drv2_c = Arc::clone(&fail_drv2);

    let router = Router::new()
        .route(
            "/token",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "access_token": "mock-token",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    })),
                )
            }),
        )
        .route(
            "/drive/v3/drives/:drive_id",
            get(
                |axum::extract::Path(drive_id): axum::extract::Path<String>| async move {
                    (
                        StatusCode::OK,
                        Json(json!({
                            "id": drive_id,
                            "name": "Drive",
                            "capabilities": { "canManageMembers": true }
                        })),
                    )
                },
            ),
        )
        .route(
            "/drive/v3/files/drv_1/permissions",
            get(|| async { (StatusCode::OK, Json(json!({ "permissions": [] }))) }).post(
                move || {
                    let should_cancel = Arc::clone(&cancel_on_drv1_c);
                    let slot = Arc::clone(&runtime_slot_c);
                    async move {
                        if should_cancel.load(Ordering::SeqCst) {
                            if let Some(rt) = slot.lock().as_ref() {
                                if let Some(ctrl) = rt.last_control.lock().as_ref() {
                                    ctrl.cancel();
                                }
                            }
                        }
                        (
                            StatusCode::OK,
                            Json(json!({
                                "id": "perm_new_1",
                                "type": "user",
                                "role": "reader"
                            })),
                        )
                    }
                },
            ),
        )
        .route(
            "/drive/v3/files/drv_2/permissions",
            get(|| async { (StatusCode::OK, Json(json!({ "permissions": [] }))) }).post(
                move || {
                    let hits = Arc::clone(&drv2_hits_c);
                    let should_fail = Arc::clone(&fail_drv2_c);
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        if should_fail.load(Ordering::SeqCst) {
                            return (StatusCode::FORBIDDEN, Json(json!({ "error": "boom" })));
                        }
                        (
                            StatusCode::OK,
                            Json(json!({
                                "id": "perm_new_2",
                                "type": "user",
                                "role": "reader"
                            })),
                        )
                    }
                },
            ),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let base_url = format!("http://{}", addr);

    let (tmp_dir, _db, bdb, _gdrive, svc, runtime) =
        new_mock_http_service("strmflow_sa_prov_phase_b_cancel", &base_url);
    *runtime_slot.lock() = Some(Arc::clone(&runtime));

    bdb.upsert_account(&make_oauth_admin("admin_1", "admin@example.com"))
        .unwrap();
    bdb.upsert_account(&make_test_account(
        "sa_1",
        "sa1@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    bdb.upsert_drive(&make_test_drive("drv_1", "Drive 1", "admin_1", "", ""))
        .unwrap();
    bdb.upsert_drive(&make_test_drive("drv_2", "Drive 2", "admin_1", "", ""))
        .unwrap();

    let mut req = blank_provision_req("direct_sa");
    req.account_ids = vec!["sa_1".into()];
    req.drive_admin_account_id = "admin_1".into();
    req.drive_ids = vec!["drv_1".into(), "drv_2".into()];
    req.drive_role = "reader".into();

    // Case A: cancel during drv_1 grant -> drv_2 is skipped and Phase C (role_probe) is skipped.
    let cancelled_report = svc.run_sa_provision(&req).await.unwrap();
    assert!(cancelled_report.cancelled);
    assert_eq!(drv2_grant_hits.load(Ordering::SeqCst), 0);
    assert!(
        !cancelled_report
            .steps
            .iter()
            .any(|s| s.stage == "role_probe"),
        "Phase C role_probe must be skipped when Phase B is cancelled"
    );

    // Case B: partial failure on drv_2 marks direct_sa step as ok=false.
    cancel_on_drv1.store(false, Ordering::SeqCst);
    fail_drv2.store(true, Ordering::SeqCst);
    let partial_report = svc.run_sa_provision(&req).await.unwrap();
    assert!(!partial_report.cancelled);
    assert!(!partial_report.errors.is_empty());
    let drv1_step = partial_report
        .steps
        .iter()
        .find(|s| s.stage == "direct_sa" && s.message.contains("Drive 1"))
        .expect("direct_sa step for Drive 1 should be present");
    assert!(drv1_step.ok, "Drive 1 direct_sa step should be ok=true");
    let drv2_step = partial_report
        .steps
        .iter()
        .find(|s| s.stage == "direct_sa" && s.message.contains("Drive 2"))
        .expect("direct_sa step for Drive 2 should be present");
    assert!(
        !drv2_step.ok,
        "Drive 2 direct_sa step must be marked ok=false when per-drive errors occur"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_propagated_upstream_errors_are_sanitized_across_provision_and_group_listings() {
    let secret_error_body = || async {
        (
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": {
                    "code": 403,
                    "message": "Authorization: Bearer ya29.propagated-bearer nested={\"access_token\":\"ya29.escaped-tok\",\"privateKeyData\":\"YmFzZTY0c2VjcmV0\"}"
                }
            })),
        )
    };

    let router = Router::new()
        .route(
            "/token",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "access_token": "mock-token",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    })),
                )
            }),
        )
        .fallback(secret_error_body);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let base_url = format!("http://{}", addr);

    let (tmp_dir, _db, bdb, _gdrive, svc, _runtime) =
        new_mock_http_service("strmflow_sa_prop_redact", &base_url);

    bdb.upsert_account(&make_oauth_admin("admin_1", "admin@example.com"))
        .unwrap();
    bdb.upsert_account(&make_test_account(
        "sa_1",
        "sa1@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();

    let assert_sanitized = |label: &str, err: anyhow::Error| {
        let msg = err.to_string();
        for leaked in [
            "ya29.propagated-bearer",
            "ya29.escaped-tok",
            "YmFzZTY0c2VjcmV0",
        ] {
            assert!(
                !msg.contains(leaked),
                "{} leaked secret '{}': {}",
                label,
                leaked,
                msg
            );
        }
        assert!(
            msg.contains("[REDACTED]"),
            "{} expected [REDACTED] marker: {}",
            label,
            msg
        );
    };

    // create_gcp_project failure path
    let mut gcp_req = blank_provision_req("direct_sa");
    gcp_req.generate_sas = true;
    gcp_req.create_new_project = true;
    gcp_req.project_id = "demo-proj-123".into();
    gcp_req.gcp_account_id = "admin_1".into();
    gcp_req.sa_count = 1;
    let err = svc.run_sa_provision(&gcp_req).await.unwrap_err();
    assert_sanitized("create_gcp_project", err);

    // org_ensure_group failure path
    let mut org_req = blank_provision_req("org_group");
    org_req.account_ids = vec!["sa_1".into()];
    org_req.org_group_account_id = "admin_1".into();
    org_req.group_email = "sa-pool@example.com".into();
    org_req.create_group_if_missing = false;
    let err = svc.run_sa_provision(&org_req).await.unwrap_err();
    assert_sanitized("org_ensure_group", err);

    // list_gcp_projects_with_stats failure path
    let err = svc
        .list_gcp_projects_with_stats("admin_1", None)
        .await
        .unwrap_err();
    assert_sanitized("list_gcp_projects_with_stats", err);

    // list_org_groups_for_account failure path
    let err = svc
        .list_org_groups_for_account("admin_1")
        .await
        .unwrap_err();
    assert_sanitized("list_org_groups_for_account", err);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_cleanup_cancel_during_stage2_skips_stage4_when_stage3_disabled() {
    let runtime_slot: Arc<parking_lot::Mutex<Option<Arc<MockProvisionRuntime>>>> =
        Arc::new(parking_lot::Mutex::new(None));
    let runtime_slot_c = Arc::clone(&runtime_slot);

    let router = Router::new()
        .route(
            "/token",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "access_token": "mock-token",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    })),
                )
            }),
        )
        .route(
            "/admin/directory/v1/groups/:group_email",
            delete(move || {
                let slot = Arc::clone(&runtime_slot_c);
                async move {
                    if let Some(rt) = slot.lock().as_ref() {
                        if let Some(ctrl) = rt.last_control.lock().as_ref() {
                            ctrl.cancel();
                        }
                    }
                    (StatusCode::NO_CONTENT, "")
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let base_url = format!("http://{}", addr);

    let (tmp_dir, _db, bdb, _gdrive, svc, runtime) =
        new_mock_http_service("strmflow_sa_stage2_cancel_s4", &base_url);
    *runtime_slot.lock() = Some(Arc::clone(&runtime));

    bdb.upsert_account(&make_oauth_admin("admin_1", "admin@example.com"))
        .unwrap();
    bdb.upsert_account(&make_test_account(
        "sa_1",
        "sa1@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    bdb.upsert_pool(&AccountPool {
        id: "pool_1".into(),
        name: "Pool 1".into(),
        description: String::new(),
        account_ids: vec!["sa_1".into()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();

    let mut req = blank_cleanup_req();
    req.dry_run = false;
    req.pool_id = "pool_1".into();
    req.group_email = "sa-pool@example.com".into();
    req.org_group_account_id = "admin_1".into();
    req.delete_org_group = true;
    req.delete_gcp_sas = false;
    req.delete_local_sas = true;
    req.delete_pool = true;

    let report = svc.run_sa_cleanup(&req).await.unwrap();
    assert!(report.cancelled);
    assert!(report.org_group_deleted);
    assert_eq!(report.local_sas_deleted, 0);
    assert!(!report.pool_deleted);
    assert!(
        bdb.get_account("sa_1").unwrap().is_some(),
        "local SA record must not be deleted when cancelled during Stage 2"
    );
    assert!(
        bdb.get_pool("pool_1").unwrap().is_some(),
        "local pool must not be deleted when cancelled during Stage 2"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_grant_or_update_drive_entity_respects_cancel_and_redacts_secrets() {
    let post_hits = Arc::new(AtomicUsize::new(0));
    let post_hits_c = Arc::clone(&post_hits);

    let router = Router::new()
        .route(
            "/token",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "access_token": "mock-token",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    })),
                )
            }),
        )
        .route(
            "/drive/v3/files/drv_1/permissions",
            get(|| async { (StatusCode::OK, Json(json!({ "permissions": [] }))) }).post(
                move || {
                    let hits = Arc::clone(&post_hits_c);
                    async move {
                        hits.fetch_add(1, Ordering::SeqCst);
                        (
                            StatusCode::FORBIDDEN,
                            Json(json!({
                                "error": {
                                    "message": "Authorization: Bearer ya29.grant-secret-token"
                                }
                            })),
                        )
                    }
                },
            ),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let base_url = format!("http://{}", addr);

    let (tmp_dir, _db, _bdb, _gdrive, svc, _runtime) =
        new_mock_http_service("strmflow_sa_grant_cancel_redact", &base_url);
    let admin = make_oauth_admin("admin_1", "admin@example.com");

    let ctrl = crate::job_control::JobControl::new();
    ctrl.cancel();
    let mut cancel_report = crate::models::SaProvisionRunReport::default();
    svc.grant_or_update_drive_entity(
        &admin,
        crate::sa_provision::permissions::DriveEntityGrant {
            drive_id: "drv_1",
            drive_name: "Drive 1",
            perm_type: "user",
            email: "sa1@demo.iam.gserviceaccount.com",
            target_role: "reader",
        },
        Some(&ctrl),
        &mut cancel_report,
    )
    .await
    .unwrap();
    assert!(cancel_report.cancelled);
    assert_eq!(post_hits.load(Ordering::SeqCst), 0);

    let mut err_report = crate::models::SaProvisionRunReport::default();
    let err = svc
        .grant_or_update_drive_entity(
            &admin,
            crate::sa_provision::permissions::DriveEntityGrant {
                drive_id: "drv_1",
                drive_name: "Drive 1",
                perm_type: "user",
                email: "sa1@demo.iam.gserviceaccount.com",
                target_role: "reader",
            },
            None,
            &mut err_report,
        )
        .await
        .unwrap_err();
    let msg = err.to_string();
    assert!(
        !msg.contains("ya29.grant-secret-token"),
        "grant error leaked token: {}",
        msg
    );
    assert!(
        msg.contains("[REDACTED]"),
        "expected [REDACTED] in grant error: {}",
        msg
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_cleanup_org_group_404_members_is_idempotent_and_allows_local_cleanup() {
    let router = Router::new()
        .route(
            "/token",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "access_token": "mock-token",
                        "expires_in": 3600,
                        "token_type": "Bearer"
                    })),
                )
            }),
        )
        .route(
            "/admin/directory/v1/groups/:group_email/members",
            get(|| async {
                (
                    StatusCode::NOT_FOUND,
                    Json(json!({
                        "error": {
                            "code": 404,
                            "message": "Resource Not Found: groupKey"
                        }
                    })),
                )
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let base_url = format!("http://{}", addr);

    let (tmp_dir, _db, bdb, _gdrive, svc, _runtime) =
        new_mock_http_service("strmflow_sa_org_404_idem", &base_url);

    bdb.upsert_account(&make_oauth_admin("admin_1", "admin@example.com"))
        .unwrap();
    bdb.upsert_account(&make_test_account(
        "sa_1",
        "sa1@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    bdb.upsert_pool(&AccountPool {
        id: "pool_1".into(),
        name: "Pool 1".into(),
        description: String::new(),
        account_ids: vec!["sa_1".into()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();

    let mut req = blank_cleanup_req();
    req.dry_run = false;
    req.pool_id = "pool_1".into();
    req.group_email = "already-deleted@example.com".into();
    req.org_group_account_id = "admin_1".into();
    req.remove_from_org_group = true;
    req.delete_local_sas = true;
    req.delete_pool = true;

    let report = svc.run_sa_cleanup(&req).await.unwrap();
    assert!(
        report.errors.is_empty(),
        "unexpected errors: {:?}",
        report.errors
    );
    assert_eq!(report.local_sas_deleted, 1);
    assert!(report.pool_deleted);
    assert!(bdb.get_account("sa_1").unwrap().is_none());
    assert!(bdb.get_pool("pool_1").unwrap().is_none());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_hardened_input_validation_across_provision_cleanup_and_groups() {
    let (tmp_dir, db, svc, _runtime) = new_test_service("strmflow_sa_input_validation");
    db.upsert_account(&make_oauth_admin("admin_1", "admin@example.com"))
        .unwrap();
    db.upsert_account(&make_test_account(
        "sa_1",
        "sa1@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    db.upsert_drive(&make_test_drive("drv_1", "Drive 1", "admin_1", "", ""))
        .unwrap();

    let sa_list_err = svc.list_org_groups_for_account("sa_1").await.unwrap_err();
    assert!(sa_list_err.to_string().contains("OAuth"));

    let mut bad_proj = blank_provision_req("direct_sa");
    bad_proj.generate_sas = true;
    bad_proj.gcp_account_id = "admin_1".into();
    bad_proj.project_id = "../evil-proj".into();
    bad_proj.sa_count = 1;
    let err = svc.run_sa_provision(&bad_proj).await.unwrap_err();
    assert!(err.to_string().contains("GCP 项目 ID"));

    let mut bad_new_proj = blank_provision_req("direct_sa");
    bad_new_proj.generate_sas = true;
    bad_new_proj.create_new_project = true;
    bad_new_proj.gcp_account_id = "admin_1".into();
    bad_new_proj.project_id = "Bad_ID".into();
    bad_new_proj.sa_count = 1;
    let err = svc.run_sa_provision(&bad_new_proj).await.unwrap_err();
    assert!(err.to_string().contains("新建 GCP 项目 ID"));

    let mut bad_prefix = blank_provision_req("direct_sa");
    bad_prefix.generate_sas = true;
    bad_prefix.gcp_account_id = "admin_1".into();
    bad_prefix.project_id = "demo-proj".into();
    bad_prefix.sa_name_prefix = "x".repeat(65);
    bad_prefix.sa_count = 1;
    let err = svc.run_sa_provision(&bad_prefix).await.unwrap_err();
    assert!(err.to_string().contains("SA 名称前缀"));

    let mut bad_org_group = blank_provision_req("org_group");
    bad_org_group.account_ids = vec!["sa_1".into()];
    bad_org_group.org_group_account_id = "admin_1".into();
    bad_org_group.group_email = "free-pool@googlegroups.com".into();
    let err = svc.run_sa_provision(&bad_org_group).await.unwrap_err();
    assert!(err.to_string().contains("googlegroups.com"));

    let mut bad_free_group = blank_provision_req("free_group");
    bad_free_group.account_ids = vec!["sa_1".into()];
    bad_free_group.drive_admin_account_id = "admin_1".into();
    bad_free_group.drive_ids = vec!["drv_1".into()];
    bad_free_group.group_email = "not-a-group@gmail.com".into();
    let err = svc.run_sa_provision(&bad_free_group).await.unwrap_err();
    assert!(err.to_string().contains("Gmail"));

    let mut bad_cleanup_group = blank_cleanup_req();
    bad_cleanup_group.dry_run = false;
    bad_cleanup_group.account_ids = vec!["sa_1".into()];
    bad_cleanup_group.org_group_account_id = "admin_1".into();
    bad_cleanup_group.group_email = "not-a-group@gmail.com".into();
    bad_cleanup_group.remove_from_org_group = true;
    let err = svc.run_sa_cleanup(&bad_cleanup_group).await.unwrap_err();
    assert!(err.to_string().contains("Gmail"));

    let revoke_err = svc
        .revoke_sa_drive_permissions(&SaProvisionRevokeReq {
            drive_admin_account_id: "admin_1".into(),
            drive_ids: vec!["   ".into()],
            account_ids: vec!["sa_1".into()],
            pool_id: String::new(),
            group_email: String::new(),
            dry_run: false,
        })
        .await
        .unwrap_err();
    assert!(revoke_err.to_string().contains("目标共享盘"));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_free_group_history_read_caps_and_deduplicates_stored_entries() {
    let (tmp_dir, db, svc, _runtime) = new_test_service("strmflow_sa_fg_hist_cap");

    let mut raw: Vec<String> = (0..45)
        .map(|i| format!("group-{}@googlegroups.com", i))
        .collect();
    raw.insert(0, "GROUP-0@GOOGLEGROUPS.COM".into());
    raw.insert(1, "not-a-free-group@example.com".into());
    db.set_kv("free_group_history", &serde_json::to_string(&raw).unwrap())
        .unwrap();

    let list = svc.list_free_group_history().await.unwrap();
    assert_eq!(list.len(), 30);
    assert_eq!(list[0], "group-0@googlegroups.com");
    assert!(!list.iter().any(|e| e.contains("example.com")));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
