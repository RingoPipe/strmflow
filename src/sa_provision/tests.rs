use crate::db::{BlockingWriteDb, Database};
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::{
    AccountPool, DriveRecord, GoogleAccount, GoogleAuthType, PoolScheduleStrategy, SaCleanupReq,
    SaProvisionRunReq,
};
use crate::sa_provision::helpers::{is_retryable_sa_key_error, normalize_drive_perm_role};
use crate::sa_provision::provision::resolve_provision_auth_mode;
use chrono::Utc;
use uuid::Uuid;

fn new_test_coordinator(prefix: &str) -> (std::path::PathBuf, BlockingWriteDb, SyncCoordinator) {
    let tmp_dir = std::env::temp_dir().join(format!("{}_{}", prefix, Uuid::new_v4().simple()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);
    (tmp_dir, db.blocking(), coord)
}

fn make_test_account(id: &str, email: &str, is_sa: bool, project_id: &str) -> GoogleAccount {
    GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: email.into(),
        auth_type: if is_sa {
            GoogleAuthType::ServiceAccount
        } else {
            GoogleAuthType::OAuth
        },
        client_id: String::new(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: String::new(),
        sa_project_id: project_id.into(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: is_sa,
        created_at: Utc::now(),
    }
}

fn make_test_drive(
    drive_id: &str,
    drive_name: &str,
    account_id: &str,
    watch_account_id: &str,
    pool_id: &str,
) -> DriveRecord {
    DriveRecord {
        drive_id: drive_id.into(),
        account_id: account_id.into(),
        watch_account_id: watch_account_id.into(),
        pool_id: pool_id.into(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: drive_name.into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: "100".into(),
        watch_channel_id: String::new(),
        watch_resource_id: String::new(),
        watch_expiration: None,
        total_nodes: 0,
        last_full_sync_at: None,
        last_inc_sync_at: None,
    }
}

fn blank_provision_req(auth_mode: &str) -> SaProvisionRunReq {
    SaProvisionRunReq {
        generate_sas: false,
        gcp_account_id: String::new(),
        project_id: String::new(),
        create_new_project: false,
        new_project_name: String::new(),
        sa_count: 1,
        sa_name_prefix: String::new(),
        read_only_lock: true,
        qps_limit: None,
        pool_id: String::new(),
        new_pool_name: String::new(),
        account_ids: vec![],
        auth_mode: auth_mode.into(),
        org_group_account_id: String::new(),
        group_email: String::new(),
        group_name: String::new(),
        create_group_if_missing: true,
        drive_admin_account_id: String::new(),
        drive_ids: vec![],
        drive_role: String::new(),
        grant_group_to_drives: true,
    }
}

fn blank_cleanup_req() -> SaCleanupReq {
    SaCleanupReq {
        dry_run: true,
        pool_id: String::new(),
        account_ids: vec![],
        revoke_drive_permissions: false,
        drive_admin_account_id: String::new(),
        drive_ids: vec![],
        group_email: String::new(),
        remove_from_org_group: false,
        delete_org_group: false,
        org_group_account_id: String::new(),
        delete_gcp_sas: false,
        gcp_account_id: String::new(),
        delete_local_sas: false,
        delete_pool: false,
    }
}

// ============================================================================
// Protective Unit Tests for Extracted SA Provisioning & Cleanup Helpers
// ============================================================================

#[test]
fn test_normalize_drive_perm_role_mappings_and_fallback() {
    assert_eq!(normalize_drive_perm_role("fileOrganizer"), "fileOrganizer");
    assert_eq!(
        normalize_drive_perm_role("  FILEORGANIZER "),
        "fileOrganizer"
    );
    assert_eq!(
        normalize_drive_perm_role("content_manager"),
        "fileOrganizer"
    );
    assert_eq!(normalize_drive_perm_role("writer"), "writer");
    assert_eq!(normalize_drive_perm_role("Contributor"), "writer");
    assert_eq!(normalize_drive_perm_role("commenter"), "commenter");
    assert_eq!(normalize_drive_perm_role("reader"), "reader");
    assert_eq!(normalize_drive_perm_role(""), "reader");
    assert_eq!(normalize_drive_perm_role("organizer"), "reader");
    assert_eq!(normalize_drive_perm_role("unknown_role"), "reader");
}

#[test]
fn test_is_retryable_sa_key_error_classification() {
    // Retryable: Google IAM eventual-consistency 404 & transient errors
    assert!(is_retryable_sa_key_error(
        "Google Cloud API hard error HTTP 404: {\"error\":{\"code\":404,\"message\":\"Service account sf-sa-02@demo-project.iam.gserviceaccount.com does not exist.\",\"status\":\"NOT_FOUND\"}}"
    ));
    assert!(is_retryable_sa_key_error(
        "Google Cloud API hard error HTTP 404: Unknown service account"
    ));
    assert!(is_retryable_sa_key_error(
        "Google Cloud API hard error HTTP 429: RESOURCE_EXHAUSTED"
    ));
    assert!(is_retryable_sa_key_error(
        "Google Cloud API hard error HTTP 503: Service Unavailable"
    ));
    assert!(is_retryable_sa_key_error(
        "error sending request: operation timed out"
    ));
    assert!(is_retryable_sa_key_error(
        "HTTP 409: ABORTED concurrent modification"
    ));
    assert!(is_retryable_sa_key_error(
        "HTTP 502 Bad Gateway connection reset by peer"
    ));

    // Non-retryable: hard 403/400/org-policy/API-disabled errors (even if SA name contains 404)
    assert!(!is_retryable_sa_key_error(
        "Google Cloud API hard error HTTP 403: PERMISSION_DENIED on sf-sa-404@demo.iam.gserviceaccount.com"
    ));
    assert!(!is_retryable_sa_key_error(
        "OAuth 客户端所属 GCP 项目尚未启用该 Google Cloud API，请先打开控制台启用后等待 1 分钟重试：https://console.developers.google.com/apis/api/iam.googleapis.com/overview?project=123"
    ));
    assert!(!is_retryable_sa_key_error(
        "Google Cloud API hard error HTTP 400: INVALID_ARGUMENT: Service account key creation is disabled by constraints/iam.disableServiceAccountKeyCreation"
    ));
    assert!(!is_retryable_sa_key_error(
        "Google Cloud API hard error HTTP 400: Maximum number of keys reached for sf-sa-404"
    ));
    assert!(!is_retryable_sa_key_error(
        "SERVICE_DISABLED: iam.googleapis.com is not enabled"
    ));
    assert!(!is_retryable_sa_key_error(
        "账号已开启只读保护，禁止创建私钥"
    ));
}

#[tokio::test]
async fn test_run_sa_provision_rejects_unsupported_auth_mode_and_active_job_duplication() {
    let (tmp_dir, _db, coord) = new_test_coordinator("strmflow_sa_prov_guard");

    // 1. Default auth_mode resolution when blank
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

    // 2. Unsupported auth_mode must be rejected before starting a job
    let bad_req = blank_provision_req("magic_mode");
    let err = coord.run_sa_provision(&bad_req).await.unwrap_err();
    assert!(
        err.to_string().contains("不支持的授权模式: magic_mode"),
        "unexpected error: {}",
        err
    );
    assert!(!coord.has_active_job("sa_provision", "global"));

    // 3. Active job duplication must be rejected while another sa_provision job holds the slot
    let active_guard = coord.begin_job(
        "sa_provision",
        "global",
        "全自动 SA 签发器",
        "测试占位",
        "running",
    );
    let dup_req = blank_provision_req("generate_only");
    let dup_err = coord.run_sa_provision(&dup_req).await.unwrap_err();
    assert!(
        dup_err.to_string().contains("正在运行"),
        "unexpected duplicate-job error: {}",
        dup_err
    );
    drop(active_guard);

    // 4. Once released, generate_only with generate_sas=false completes cleanly with 0 targets
    let report = coord.run_sa_provision(&dup_req).await.unwrap();
    assert_eq!(report.auth_mode, "generate_only");
    assert_eq!(report.created_sa_count, 0);
    assert!(!report.cancelled);
    assert!(!coord.has_active_job("sa_provision", "global"));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_run_sa_cleanup_validation_and_dry_run_isolation() {
    let (tmp_dir, db, coord) = new_test_coordinator("strmflow_sa_clean_guard");

    // 1. No cleanup flags selected -> rejected with clear validation error
    let empty_req = blank_cleanup_req();
    let err = coord.run_sa_cleanup(&empty_req).await.unwrap_err();
    assert!(
        err.to_string().contains("请至少勾选一项要清理的目标"),
        "unexpected error: {}",
        err
    );

    // 2. Dry-run local cleanup does not mutate DB or create active jobs
    db.upsert_account(&make_test_account(
        "sa_dry",
        "sa_dry@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    db.upsert_pool(&AccountPool {
        id: "pool_dry".into(),
        name: "DryPool".into(),
        description: String::new(),
        account_ids: vec!["sa_dry".into()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();

    let mut dry_req = blank_cleanup_req();
    dry_req.dry_run = true;
    dry_req.pool_id = "pool_dry".into();
    dry_req.delete_local_sas = true;
    dry_req.delete_pool = true;

    let report = coord.run_sa_cleanup(&dry_req).await.unwrap();
    assert!(report.dry_run);
    assert_eq!(report.local_sas_matched, 1);
    assert_eq!(report.local_sas_deleted, 0);
    assert!(report.pool_will_delete);
    assert!(!report.pool_deleted);
    assert_eq!(report.total_matched, 2);
    assert_eq!(report.total_executed, 0);
    assert!(db.get_account("sa_dry").unwrap().is_some());
    assert!(db.get_pool("pool_dry").unwrap().is_some());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_delete_pool_with_options_keep_sas_and_missing_pool() {
    let (tmp_dir, db, coord) = new_test_coordinator("strmflow_pool_opts");

    // Missing pool returns an error
    assert!(coord
        .delete_pool_with_options("no_such_pool", true)
        .await
        .is_err());

    db.upsert_account(&make_test_account(
        "sa_only",
        "sa_only@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    db.upsert_pool(&AccountPool {
        id: "pool_keep".into(),
        name: "KeepPool".into(),
        description: String::new(),
        account_ids: vec!["sa_only".into()],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();

    // delete_sa_members=false deletes pool but preserves exclusive SA
    let (deleted_sas, unbound) = coord
        .delete_pool_with_options("pool_keep", false)
        .await
        .unwrap();
    assert_eq!(deleted_sas, 0);
    assert!(unbound.is_empty());
    assert!(db.get_pool("pool_keep").unwrap().is_none());
    assert!(db.get_account("sa_only").unwrap().is_some());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

// ============================================================================
// Migrated SA Provisioning & Cleanup Unit Tests (originally in src/engine.rs)
// ============================================================================

#[tokio::test]
async fn test_delete_pool_and_local_cleanup_safety_isolation() {
    let (tmp_dir, db, coord) = new_test_coordinator("strmflow_cleanup_test");

    let oauth_mgr = make_test_account("oauth_mgr", "owner@gmail.com", false, "");
    let sa_exclusive = make_test_account(
        "sa_excl",
        "sa_excl@proj-demo.iam.gserviceaccount.com",
        true,
        "proj-demo",
    );
    let sa_shared = make_test_account(
        "sa_shared",
        "sa_shared@proj-demo.iam.gserviceaccount.com",
        true,
        "proj-demo",
    );
    let sa_primary = make_test_account(
        "sa_primary",
        "sa_primary@proj-demo.iam.gserviceaccount.com",
        true,
        "proj-demo",
    );
    for a in [&oauth_mgr, &sa_exclusive, &sa_shared, &sa_primary] {
        db.upsert_account(a).unwrap();
    }

    let pool_target = AccountPool {
        id: "pool_target".into(),
        name: "TargetPool".into(),
        description: String::new(),
        account_ids: vec![
            "oauth_mgr".into(),
            "sa_excl".into(),
            "sa_shared".into(),
            "sa_primary".into(),
        ],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    };
    let pool_other = AccountPool {
        id: "pool_other".into(),
        name: "OtherPool".into(),
        description: String::new(),
        account_ids: vec!["sa_shared".into()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    };
    db.upsert_pool(&pool_target).unwrap();
    db.upsert_pool(&pool_other).unwrap();

    let drv = make_test_drive("drv_1", "DemoDrive", "sa_primary", "", "pool_target");
    db.upsert_drive(&drv).unwrap();

    // Dry-run cleanup flags ONLY sa_excl for deletion (protects oauth_mgr, sa_shared, sa_primary)
    let preview = coord
        .run_sa_cleanup(&SaCleanupReq {
            dry_run: true,
            pool_id: "pool_target".into(),
            account_ids: vec![],
            revoke_drive_permissions: false,
            drive_admin_account_id: String::new(),
            drive_ids: vec![],
            group_email: "my-free@googlegroups.com".into(),
            remove_from_org_group: true,
            delete_org_group: false,
            org_group_account_id: String::new(),
            delete_gcp_sas: false,
            gcp_account_id: String::new(),
            delete_local_sas: true,
            delete_pool: true,
        })
        .await
        .unwrap();
    assert!(preview.dry_run);
    assert!(preview.is_free_google_group);
    assert_eq!(preview.local_sas_matched, 1);
    assert!(preview.pool_will_delete);
    assert_eq!(preview.unbound_drives, vec!["DemoDrive".to_string()]);
    assert!(db.get_pool("pool_target").unwrap().is_some());
    assert!(db.get_account("sa_excl").unwrap().is_some());

    // Live delete_pool_with_options deletes ONLY sa_excl and unbinds DemoDrive
    let (deleted_sas, unbound) = coord
        .delete_pool_with_options("pool_target", true)
        .await
        .unwrap();
    assert_eq!(deleted_sas, 1);
    assert_eq!(unbound, vec!["DemoDrive".to_string()]);
    assert!(db.get_pool("pool_target").unwrap().is_none());
    assert!(db.get_account("sa_excl").unwrap().is_none());
    assert!(db.get_account("oauth_mgr").unwrap().is_some());
    assert!(db.get_account("sa_shared").unwrap().is_some());
    assert!(db.get_account("sa_primary").unwrap().is_some());
    assert_eq!(db.get_drive("drv_1").unwrap().unwrap().pool_id, "");

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_watch_account_id_persistence_fallback_and_sa_cleanup_protection() {
    let (tmp_dir, db, coord) = new_test_coordinator("strmflow_watch_acc");

    db.upsert_account(&make_test_account(
        "oauth_primary",
        "oauth_primary@demo-proj.iam.gserviceaccount.com",
        false,
        "demo-proj",
    ))
    .unwrap();
    db.upsert_account(&make_test_account(
        "sa_watch_bound",
        "sa_watch_bound@demo-proj.iam.gserviceaccount.com",
        true,
        "demo-proj",
    ))
    .unwrap();
    db.upsert_account(&make_test_account(
        "sa_unused",
        "sa_unused@demo-proj.iam.gserviceaccount.com",
        true,
        "demo-proj",
    ))
    .unwrap();
    db.upsert_pool(&AccountPool {
        id: "pool_w".into(),
        name: "SA Pool".into(),
        description: String::new(),
        account_ids: vec!["sa_watch_bound".into(), "sa_unused".into()],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 0,
        cooldown_base_secs: 60,
        created_at: Utc::now(),
    })
    .unwrap();

    let mut drive = make_test_drive("drv_w", "DemoDrive", "oauth_primary", "", "pool_w");
    drive.total_nodes = 10;
    // Empty watch_account_id falls back to account_id
    assert_eq!(drive.effective_watch_account_id(), "oauth_primary");

    // Explicit watch_account_id persists to SQLite and overrides effective_watch_account_id
    drive.watch_account_id = "sa_watch_bound".into();
    db.upsert_drive(&drive).unwrap();
    let loaded = db.get_drive("drv_w").unwrap().unwrap();
    assert_eq!(loaded.watch_account_id, "sa_watch_bound");
    assert_eq!(loaded.effective_watch_account_id(), "sa_watch_bound");

    // Pool deletion with delete_sa_members=true must PROTECT sa_watch_bound while deleting sa_unused
    let (deleted_sas, _unbound) = coord
        .delete_pool_with_options("pool_w", true)
        .await
        .unwrap();
    assert_eq!(deleted_sas, 1);
    assert!(db.get_account("sa_watch_bound").unwrap().is_some());
    assert!(db.get_account("sa_unused").unwrap().is_none());

    // Deleting an account directly clears dangling watch_account_id on drives
    db.delete_account("sa_watch_bound").unwrap();
    let after_del = db.get_drive("drv_w").unwrap().unwrap();
    assert_eq!(after_del.watch_account_id, "");
    assert_eq!(after_del.effective_watch_account_id(), "oauth_primary");

    // Free @googlegroups.com history dedup, domain filtering & local listing
    coord
        .record_free_group_history("not-free@example.com")
        .await
        .unwrap();
    coord
        .record_free_group_history("My-Pool@GoogleGroups.com")
        .await
        .unwrap();
    coord
        .record_free_group_history("second-pool@googlegroups.com")
        .await
        .unwrap();
    coord
        .record_free_group_history("my-pool@googlegroups.com")
        .await
        .unwrap();
    let hist = coord.list_free_group_history().await.unwrap();
    assert_eq!(
        hist,
        vec![
            "my-pool@googlegroups.com".to_string(),
            "second-pool@googlegroups.com".to_string()
        ]
    );
    let listed = coord.list_free_groups_for_account(None).await.unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0]["email"], "my-pool@googlegroups.com");
    assert_eq!(
        listed[0]["manage_url"],
        "https://groups.google.com/g/my-pool/members"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_individual_sa_cleanup_unlinks_from_pool_and_protects_watch_bound() {
    let (tmp_dir, db, coord) = new_test_coordinator("strmflow_ind_sa_clean");

    db.upsert_account(&make_test_account(
        "sa_del",
        "sa_del@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    db.upsert_account(&make_test_account(
        "sa_keep",
        "sa_keep@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    db.upsert_account(&make_test_account(
        "sa_watch",
        "sa_watch@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    db.upsert_pool(&AccountPool {
        id: "pool_main".into(),
        name: "Main SA Pool".into(),
        description: String::new(),
        account_ids: vec!["sa_del".into(), "sa_keep".into(), "sa_watch".into()],
        strategy: PoolScheduleStrategy::RoundRobin,
        max_concurrency: 0,
        cooldown_base_secs: 60,
        created_at: Utc::now(),
    })
    .unwrap();
    db.upsert_drive(&make_test_drive(
        "drv1",
        "Demo",
        "oauth_1",
        "sa_watch",
        "pool_main",
    ))
    .unwrap();

    let req = SaCleanupReq {
        dry_run: false,
        pool_id: String::new(),
        account_ids: vec!["sa_del".into(), "sa_watch".into()],
        revoke_drive_permissions: false,
        drive_admin_account_id: String::new(),
        drive_ids: vec![],
        group_email: String::new(),
        remove_from_org_group: false,
        delete_org_group: true, // must be ignored in individual mode
        org_group_account_id: String::new(),
        delete_gcp_sas: false,
        gcp_account_id: String::new(),
        delete_local_sas: true,
        delete_pool: true, // must be ignored in individual mode
    };
    let rep = coord.run_sa_cleanup(&req).await.unwrap();
    assert_eq!(rep.local_sas_deleted, 1);
    assert!(!rep.pool_deleted);
    assert!(db.get_account("sa_del").unwrap().is_none());
    assert!(db.get_account("sa_keep").unwrap().is_some());
    assert!(db.get_account("sa_watch").unwrap().is_some());

    // Pool must still exist with sa_del automatically removed (no dangling ref)
    let pool_after = db.get_pool("pool_main").unwrap().unwrap();
    assert_eq!(
        pool_after.account_ids,
        vec!["sa_keep".to_string(), "sa_watch".to_string()]
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
