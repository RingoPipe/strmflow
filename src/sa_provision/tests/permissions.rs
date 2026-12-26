use super::{
    blank_cleanup_req, blank_provision_req, make_test_account, make_test_drive, new_test_service,
    MockProvisionRuntime,
};
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::job_control::JobControl;
use crate::models::SaProvisionRevokeReq;
use crate::sa_provision::SaProvisionService;
use std::sync::Arc;
use uuid::Uuid;

#[tokio::test]
async fn test_refresh_sa_drive_role_cache_exits_early_when_cancelled_or_paused() {
    let (tmp_dir, db, svc, _runtime) = new_test_service("strmflow_role_cache_cancel");

    let drives = vec![
        make_test_drive("drv1", "Drive 1", "oauth_1", "", "pool_1"),
        make_test_drive("drv2", "Drive 2", "oauth_1", "", "pool_1"),
    ];
    let accounts = vec![
        make_test_account("sa_1", "sa_1@demo.iam.gserviceaccount.com", true, "demo"),
        make_test_account("sa_2", "sa_2@demo.iam.gserviceaccount.com", true, "demo"),
    ];

    // Pre-cancelled control returns immediately without probing or writing role rows
    let cancelled_ctrl = JobControl::new();
    cancelled_ctrl.cancel();
    tokio::time::timeout(
        std::time::Duration::from_millis(200),
        svc.refresh_sa_drive_role_cache(&drives, &accounts, Some(&cancelled_ctrl)),
    )
    .await
    .expect("pre-cancelled refresh_sa_drive_role_cache should exit immediately")
    .unwrap();
    assert!(db.list_account_drive_roles().unwrap().is_empty());

    // Paused control parks before spawning probes and exits promptly once cancelled
    let paused_ctrl = Arc::new(JobControl::new());
    paused_ctrl.pause();
    let svc_c = svc.clone();
    let drives_c = drives.clone();
    let accounts_c = accounts.clone();
    let ctrl_c = Arc::clone(&paused_ctrl);
    let task = tokio::spawn(async move {
        svc_c
            .refresh_sa_drive_role_cache(&drives_c, &accounts_c, Some(ctrl_c.as_ref()))
            .await
    });

    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    assert!(
        !task.is_finished(),
        "paused refresh_sa_drive_role_cache should park before spawning probes"
    );
    assert!(db.list_account_drive_roles().unwrap().is_empty());

    paused_ctrl.cancel();
    tokio::time::timeout(std::time::Duration::from_millis(200), task)
        .await
        .expect("cancelling paused refresh_sa_drive_role_cache should exit promptly")
        .unwrap()
        .unwrap();
    assert!(db.list_account_drive_roles().unwrap().is_empty());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_read_only_admin_blocks_live_revoke_and_cleanup_but_allows_dry_run() {
    use axum::http::StatusCode;
    use axum::routing::{delete, get, post};
    use axum::{Json, Router};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let delete_hits = Arc::new(AtomicUsize::new(0));
    let delete_hits_c = Arc::clone(&delete_hits);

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
            "/drive/v3/files/drv_ro/permissions",
            get(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "permissions": [
                            {
                                "id": "perm_sa_1",
                                "type": "user",
                                "role": "reader",
                                "emailAddress": "sa_target@demo.iam.gserviceaccount.com",
                                "displayName": "SA Target"
                            }
                        ]
                    })),
                )
            }),
        )
        .route(
            "/drive/v3/files/drv_ro/permissions/perm_sa_1",
            delete(move || {
                let hits = Arc::clone(&delete_hits_c);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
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

    let tmp_dir =
        std::env::temp_dir().join(format!("strmflow_sa_ro_lock_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new_with_base_urls("", 100.0, &base_url, &base_url).unwrap();
    let runtime = Arc::new(MockProvisionRuntime::default());
    let svc = SaProvisionService::new(db.clone(), gdrive, runtime);
    let bdb = db.blocking();

    let mut locked_admin = make_test_account("admin_ro", "admin@example.com", false, "");
    locked_admin.read_only_lock = true;
    locked_admin.client_id = "cid".into();
    locked_admin.client_secret = "csec".into();
    locked_admin.refresh_token = "rtok".into();
    let sa_target = make_test_account(
        "sa_target",
        "sa_target@demo.iam.gserviceaccount.com",
        true,
        "demo",
    );
    bdb.upsert_account(&locked_admin).unwrap();
    bdb.upsert_account(&sa_target).unwrap();
    bdb.upsert_drive(&make_test_drive(
        "drv_ro",
        "ReadOnlyDrive",
        "admin_ro",
        "",
        "",
    ))
    .unwrap();

    // Live run_sa_cleanup rejects a read-only locked drive admin before any Drive DELETE call
    let mut live_cleanup_req = blank_cleanup_req();
    live_cleanup_req.dry_run = false;
    live_cleanup_req.account_ids = vec!["sa_target".into()];
    live_cleanup_req.revoke_drive_permissions = true;
    live_cleanup_req.drive_admin_account_id = "admin_ro".into();
    live_cleanup_req.drive_ids = vec!["drv_ro".into()];
    let cleanup_err = svc.run_sa_cleanup(&live_cleanup_req).await.unwrap_err();
    assert!(
        cleanup_err.to_string().contains("只读保护"),
        "expected read-only lock error for live cleanup, got: {}",
        cleanup_err
    );
    assert_eq!(delete_hits.load(Ordering::SeqCst), 0);

    // Dry-run run_sa_cleanup still previews matching Drive permissions with a locked admin
    let mut dry_cleanup_req = live_cleanup_req.clone();
    dry_cleanup_req.dry_run = true;
    let dry_cleanup_report = svc.run_sa_cleanup(&dry_cleanup_req).await.unwrap();
    assert!(dry_cleanup_report.dry_run);
    assert_eq!(dry_cleanup_report.drive_matched, 1);
    assert_eq!(dry_cleanup_report.drive_revoked, 0);
    assert_eq!(delete_hits.load(Ordering::SeqCst), 0);

    // Live revoke_sa_drive_permissions rejects a read-only locked drive admin before any Drive DELETE call
    let live_revoke_req = SaProvisionRevokeReq {
        drive_admin_account_id: "admin_ro".into(),
        drive_ids: vec!["drv_ro".into()],
        pool_id: String::new(),
        account_ids: vec!["sa_target".into()],
        group_email: String::new(),
        dry_run: false,
    };
    let revoke_err = svc
        .revoke_sa_drive_permissions(&live_revoke_req)
        .await
        .unwrap_err();
    assert!(
        revoke_err.to_string().contains("只读保护"),
        "expected read-only lock error for live revoke, got: {}",
        revoke_err
    );
    assert_eq!(delete_hits.load(Ordering::SeqCst), 0);

    // Dry-run revoke_sa_drive_permissions still previews matching Drive permissions with a locked admin
    let mut dry_revoke_req = live_revoke_req;
    dry_revoke_req.dry_run = true;
    let dry_revoke_report = svc
        .revoke_sa_drive_permissions(&dry_revoke_req)
        .await
        .unwrap();
    assert!(dry_revoke_report.dry_run);
    assert_eq!(dry_revoke_report.matched, 1);
    assert_eq!(dry_revoke_report.revoked, 0);
    assert_eq!(delete_hits.load(Ordering::SeqCst), 0);

    // Provisioning flows reject a read-only locked drive admin before mutating Drive permissions
    let mut direct_req = blank_provision_req("direct_sa");
    direct_req.account_ids = vec!["sa_target".into()];
    direct_req.drive_admin_account_id = "admin_ro".into();
    direct_req.drive_ids = vec!["drv_ro".into()];
    let direct_err = svc.run_sa_provision(&direct_req).await.unwrap_err();
    assert!(
        direct_err.to_string().contains("只读保护"),
        "expected read-only lock error for direct_sa provision, got: {}",
        direct_err
    );

    let mut free_group_req = blank_provision_req("free_group");
    free_group_req.account_ids = vec!["sa_target".into()];
    free_group_req.group_email = "sa-pool@googlegroups.com".into();
    free_group_req.drive_admin_account_id = "admin_ro".into();
    free_group_req.drive_ids = vec!["drv_ro".into()];
    let free_group_err = svc.run_sa_provision(&free_group_req).await.unwrap_err();
    assert!(
        free_group_err.to_string().contains("只读保护"),
        "expected read-only lock error for free_group provision, got: {}",
        free_group_err
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_check_drives_for_sa_provision_counts_filters_and_errors() {
    use axum::http::StatusCode;
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use serde_json::json;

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
            "/drive/v3/drives/drv_ok",
            get(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "id": "drv_ok",
                        "name": "OK Drive",
                        "capabilities": { "canManageMembers": true },
                        "restrictions": { "domainUsersOnly": true }
                    })),
                )
            }),
        )
        .route(
            "/drive/v3/files/drv_ok/permissions",
            get(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "permissions": [
                            { "id": "p1", "type": "group", "role": "reader", "emailAddress": "grp@example.com", "displayName": "Grp" },
                            { "id": "p2", "type": "user", "role": "reader", "emailAddress": "SA-1@demo.iam.gserviceaccount.com", "displayName": "SA1" },
                            { "id": "p3", "type": "user", "role": "organizer", "emailAddress": "owner@example.com", "displayName": "Owner" }
                        ]
                    })),
                )
            }),
        )
        .route(
            "/drive/v3/drives/drv_meta_err",
            get(|| async {
                (
                    StatusCode::FORBIDDEN,
                    Json(json!({ "error": { "message": "denied" } })),
                )
            }),
        )
        .route(
            "/drive/v3/drives/drv_perm_err",
            get(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "id": "drv_perm_err",
                        "name": "Perm Err Drive",
                        "capabilities": { "canManageMembers": true },
                        "restrictions": { "domainUsersOnly": false }
                    })),
                )
            }),
        )
        .route(
            "/drive/v3/files/drv_perm_err/permissions",
            get(|| async {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": { "message": "boom" } })),
                )
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let (tmp_dir, _db, bdb, _gdrive, svc, _runtime) =
        super::new_mock_http_service("strmflow_drive_check", &base_url);

    let admin = super::make_oauth_admin("admin_1", "admin@example.com");
    bdb.upsert_account(&admin).unwrap();

    let mut my_drive = make_test_drive("root", "My Drive", "admin_1", "", "");
    my_drive.is_team_drive = false;
    bdb.upsert_drive(&my_drive).unwrap();
    bdb.upsert_drive(&make_test_drive("drv_ok", "OK Drive", "admin_1", "", ""))
        .unwrap();
    bdb.upsert_drive(&make_test_drive(
        "drv_meta_err",
        "Meta Err",
        "admin_1",
        "",
        "",
    ))
    .unwrap();
    bdb.upsert_drive(&make_test_drive(
        "drv_perm_err",
        "Perm Err",
        "admin_1",
        "",
        "",
    ))
    .unwrap();

    assert!(svc
        .check_drives_for_sa_provision("missing_admin", &[], &[])
        .await
        .is_err());

    // Empty drive_ids inspects all team drives excluding "root".
    let all_items = svc
        .check_drives_for_sa_provision(
            "admin_1",
            &[],
            &["  sa-1@demo.iam.gserviceaccount.com ".into(), String::new()],
        )
        .await
        .unwrap();
    assert_eq!(all_items.len(), 3);
    assert!(all_items.iter().all(|i| i.drive_id != "root"));

    let ok_item = all_items.iter().find(|i| i.drive_id == "drv_ok").unwrap();
    assert!(ok_item.can_manage_members);
    assert!(ok_item.domain_users_only);
    assert_eq!(ok_item.total_members, 3);
    assert_eq!(ok_item.group_members, 1);
    assert_eq!(ok_item.direct_sa_members, 1);
    assert_eq!(ok_item.remaining_slots, 597);
    assert_eq!(ok_item.already_present_count, 1);
    assert!(ok_item.error.is_empty());

    let meta_err = all_items
        .iter()
        .find(|i| i.drive_id == "drv_meta_err")
        .unwrap();
    assert!(meta_err.error.contains("检测管理权限失败"));

    let perm_err = all_items
        .iter()
        .find(|i| i.drive_id == "drv_perm_err")
        .unwrap();
    assert!(perm_err.can_manage_members);
    assert!(perm_err.error.contains("拉取成员列表失败"));

    // Explicit drive_ids trims and filters to requested drives only.
    let single = svc
        .check_drives_for_sa_provision("admin_1", &["  drv_ok ".into()], &[])
        .await
        .unwrap();
    assert_eq!(single.len(), 1);
    assert_eq!(single[0].drive_id, "drv_ok");

    srv.abort();
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_grant_or_update_drive_entity_create_skip_and_update() {
    use crate::models::SaProvisionRunReport;
    use crate::sa_provision::permissions::DriveEntityGrant;
    use axum::http::StatusCode;
    use axum::routing::{get, patch, post};
    use axum::{Json, Router};
    use serde_json::json;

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
            "/drive/v3/files/drv_g/permissions",
            get(|| async {
                (
                    StatusCode::OK,
                    Json(json!({
                        "permissions": [
                            { "id": "p_same", "type": "group", "role": "reader", "emailAddress": "same@example.com", "displayName": "Same" },
                            { "id": "p_diff", "type": "group", "role": "reader", "emailAddress": "diff@example.com", "displayName": "Diff" }
                        ]
                    })),
                )
            })
            .post(|| async {
                (
                    StatusCode::OK,
                    Json(json!({ "id": "p_new", "type": "group", "role": "writer" })),
                )
            }),
        )
        .route(
            "/drive/v3/files/drv_g/permissions/p_diff",
            patch(|| async {
                (
                    StatusCode::OK,
                    Json(json!({ "id": "p_diff", "type": "group", "role": "fileOrganizer" })),
                )
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let (tmp_dir, _db, _bdb, _gdrive, svc, _runtime) =
        super::new_mock_http_service("strmflow_drive_grant", &base_url);
    let admin = super::make_oauth_admin("admin_g", "admin@example.com");
    let mut report = SaProvisionRunReport::default();

    svc.grant_or_update_drive_entity(
        &admin,
        DriveEntityGrant {
            drive_id: "drv_g",
            drive_name: "Grant Drive",
            perm_type: "group",
            email: "new@example.com",
            target_role: "writer",
        },
        None,
        &mut report,
    )
    .await
    .unwrap();
    assert_eq!(report.drive_perms_created, 1);

    svc.grant_or_update_drive_entity(
        &admin,
        DriveEntityGrant {
            drive_id: "drv_g",
            drive_name: "Grant Drive",
            perm_type: "group",
            email: "SAME@EXAMPLE.COM",
            target_role: "READER",
        },
        None,
        &mut report,
    )
    .await
    .unwrap();
    assert_eq!(report.drive_perms_skipped, 1);

    svc.grant_or_update_drive_entity(
        &admin,
        DriveEntityGrant {
            drive_id: "drv_g",
            drive_name: "Grant Drive",
            perm_type: "group",
            email: "diff@example.com",
            target_role: "fileOrganizer",
        },
        None,
        &mut report,
    )
    .await
    .unwrap();
    assert_eq!(report.drive_perms_updated, 1);
    assert_eq!(report.steps.len(), 3);

    srv.abort();
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_revoke_and_group_helpers_input_validation_and_free_group_history() {
    let (tmp_dir, db, svc, _runtime) = new_test_service("strmflow_validation_and_history");
    let admin = super::make_oauth_admin("admin_v", "admin@example.com");
    let sa = make_test_account("sa_v", "sa_v@demo.iam.gserviceaccount.com", true, "demo");
    db.upsert_account(&admin).unwrap();
    db.upsert_account(&sa).unwrap();

    // Missing admin account
    let err_missing_admin = svc
        .revoke_sa_drive_permissions(&SaProvisionRevokeReq {
            drive_admin_account_id: "missing".into(),
            drive_ids: vec!["drv-1".into()],
            pool_id: String::new(),
            account_ids: vec!["sa_v".into()],
            group_email: String::new(),
            dry_run: true,
        })
        .await
        .unwrap_err();
    assert!(err_missing_admin.to_string().contains("管理员账号"));

    // Empty drive_ids
    let err_empty_drives = svc
        .revoke_sa_drive_permissions(&SaProvisionRevokeReq {
            drive_admin_account_id: "admin_v".into(),
            drive_ids: vec![],
            pool_id: String::new(),
            account_ids: vec!["sa_v".into()],
            group_email: String::new(),
            dry_run: true,
        })
        .await
        .unwrap_err();
    assert!(err_empty_drives.to_string().contains("目标共享盘"));

    // No target SA or group emails (OAuth account is filtered out for safety)
    let err_no_targets = svc
        .revoke_sa_drive_permissions(&SaProvisionRevokeReq {
            drive_admin_account_id: "admin_v".into(),
            drive_ids: vec!["drv-1".into()],
            pool_id: String::new(),
            account_ids: vec!["admin_v".into()],
            group_email: String::new(),
            dry_run: true,
        })
        .await
        .unwrap_err();
    assert!(err_no_targets.to_string().contains("待收回"));

    // GCP projects & org groups validation errors
    assert!(svc
        .list_gcp_projects_with_stats("missing", None)
        .await
        .is_err());
    let sa_gcp_err = svc
        .list_gcp_projects_with_stats("sa_v", None)
        .await
        .unwrap_err();
    assert!(sa_gcp_err.to_string().contains("人类 OAuth"));
    assert!(svc.list_org_groups_for_account("missing").await.is_err());

    // Free group history ignores non-googlegroups emails, deduplicates, and caps at 30 entries.
    svc.record_free_group_history("not-free@example.com")
        .await
        .unwrap();
    assert!(svc.list_free_group_history().await.unwrap().is_empty());

    for idx in 0..35 {
        svc.record_free_group_history(&format!("  Group-{}@GoogleGroups.COM ", idx))
            .await
            .unwrap();
    }
    svc.record_free_group_history("group-10@googlegroups.com")
        .await
        .unwrap();
    let history = svc.list_free_group_history().await.unwrap();
    assert_eq!(history.len(), 30);
    assert_eq!(history[0], "group-10@googlegroups.com");
    assert_eq!(history[1], "group-34@googlegroups.com");

    // Corrupt KV value degrades gracefully to an empty list.
    db.set_kv("free_group_history", "{not-json").unwrap();
    assert!(svc.list_free_group_history().await.unwrap().is_empty());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_revoke_sa_drive_permissions_partial_failure_and_idempotency() {
    use super::new_mock_http_service;
    use axum::{
        extract::Path as AxumPath,
        http::StatusCode,
        response::IntoResponse,
        routing::{delete, get},
        Json, Router,
    };
    use parking_lot::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    let delete_hits = Arc::new(Mutex::new(Vec::<String>::new()));
    let revoked_perm = Arc::new(AtomicBool::new(false));
    let dh_srv = Arc::clone(&delete_hits);
    let rp_srv = Arc::clone(&revoked_perm);

    let app = Router::new()
        .route(
            "/drive/v3/files/:drive_id/permissions",
            get(move |AxumPath(drive_id): AxumPath<String>| {
                let rp = Arc::clone(&rp_srv);
                async move {
                    if drive_id == "drv_err" {
                        return (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            Json(serde_json::json!({"error": {"message": "list_boom"}})),
                        )
                            .into_response();
                    }
                    let perms = if rp.load(Ordering::SeqCst) {
                        serde_json::json!([
                            {
                                "id": "perm-owner",
                                "type": "user",
                                "role": "organizer",
                                "emailAddress": "owner@gmail.com"
                            }
                        ])
                    } else {
                        serde_json::json!([
                            {
                                "id": "perm-owner",
                                "type": "user",
                                "role": "organizer",
                                "emailAddress": "owner@gmail.com"
                            },
                            {
                                "id": "perm-sa1",
                                "type": "user",
                                "role": "reader",
                                "emailAddress": "sa-p1@demo.iam.gserviceaccount.com"
                            },
                            {
                                "id": "perm-sa2",
                                "type": "user",
                                "role": "reader",
                                "emailAddress": "sa-p2@demo.iam.gserviceaccount.com"
                            }
                        ])
                    };
                    (
                        StatusCode::OK,
                        Json(serde_json::json!({ "permissions": perms })),
                    )
                        .into_response()
                }
            }),
        )
        .route(
            "/drive/v3/files/:drive_id/permissions/:perm_id",
            delete(
                move |AxumPath((drive_id, perm_id)): AxumPath<(String, String)>| {
                    let dh = Arc::clone(&dh_srv);
                    async move {
                        dh.lock().push(format!("{}:{}", drive_id, perm_id));
                        if perm_id == "perm-sa2" {
                            return (
                                StatusCode::FORBIDDEN,
                                Json(
                                    serde_json::json!({"error": {"message": "perm_delete_denied"}}),
                                ),
                            )
                                .into_response();
                        }
                        StatusCode::NO_CONTENT.into_response()
                    }
                },
            ),
        )
        .route(
            "/drive/v3/drives/:drive_id",
            get(|| async {
                (
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({"error": {"message": "no_access"}})),
                )
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base_url = format!("http://{}", addr);

    let (tmp_dir, _db, bdb, gdrive, svc, runtime) =
        new_mock_http_service("strmflow_revoke_partial_idem", &base_url);
    let admin = super::make_oauth_admin("admin_rp", "admin@example.com");
    let sa1 = make_test_account("sa_p1", "sa-p1@demo.iam.gserviceaccount.com", true, "demo");
    let sa2 = make_test_account("sa_p2", "sa-p2@demo.iam.gserviceaccount.com", true, "demo");
    for a in [&admin, &sa1, &sa2] {
        bdb.upsert_account(a).unwrap();
    }
    bdb.upsert_drive(&make_test_drive(
        "drv_err",
        "BrokenDrive",
        "admin_rp",
        "",
        "",
    ))
    .unwrap();
    bdb.upsert_drive(&make_test_drive(
        "drv_ok",
        "PartialDrive",
        "admin_rp",
        "",
        "",
    ))
    .unwrap();
    gdrive.seed_test_access_token("admin_rp", "mock-token");
    gdrive.seed_test_access_token("sa_p1", "mock-token");
    gdrive.seed_test_access_token("sa_p2", "mock-token");

    let req = SaProvisionRevokeReq {
        drive_admin_account_id: "admin_rp".into(),
        drive_ids: vec!["drv_err".into(), "drv_ok".into()],
        pool_id: String::new(),
        account_ids: vec!["sa_p1".into(), "sa_p2".into()],
        group_email: String::new(),
        dry_run: false,
    };
    let report = svc.revoke_sa_drive_permissions(&req).await.unwrap();
    assert_eq!(report.matched, 2);
    assert_eq!(report.revoked, 1);
    assert_eq!(report.errors.len(), 2);
    assert!(report.errors.iter().any(|e| e.contains("BrokenDrive")));
    assert!(report
        .errors
        .iter()
        .any(|e| e.contains("sa-p2@demo.iam.gserviceaccount.com")));
    assert_eq!(report.items.len(), 2);
    assert!(report
        .items
        .iter()
        .any(|i| i.permission_id == "perm-sa1" && i.revoked));
    assert!(report
        .items
        .iter()
        .any(|i| i.permission_id == "perm-sa2" && !i.revoked && !i.error.is_empty()));
    assert!(
        !delete_hits.lock().iter().any(|h| h.contains("perm-owner")),
        "personal Gmail organizer must never be revoked"
    );
    assert!(runtime
        .logs
        .lock()
        .iter()
        .any(|(lvl, scope, _)| lvl == "WARN" && scope == "AutoSA"));

    // Simulate permissions already revoked and verify idempotent re-run succeeds cleanly.
    revoked_perm.store(true, Ordering::SeqCst);
    delete_hits.lock().clear();
    runtime.logs.lock().clear();
    let idem_req = SaProvisionRevokeReq {
        drive_ids: vec!["drv_ok".into()],
        ..req
    };
    let idem_report = svc.revoke_sa_drive_permissions(&idem_req).await.unwrap();
    assert_eq!(idem_report.matched, 0);
    assert_eq!(idem_report.revoked, 0);
    assert!(idem_report.errors.is_empty());
    assert!(idem_report.items.is_empty());
    assert!(delete_hits.lock().is_empty());
    assert!(runtime
        .logs
        .lock()
        .iter()
        .any(|(lvl, scope, _)| lvl == "SUCCESS" && scope == "AutoSA"));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
