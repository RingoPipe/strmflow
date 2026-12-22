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
