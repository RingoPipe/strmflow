use crate::db::{BlockingWriteDb, Database};
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::job_control::JobControl;
use crate::models::{
    AccountPool, DriveRecord, GoogleAccount, GoogleAuthType, PoolScheduleStrategy, SaCleanupReq,
    SaProvisionRevokeReq, SaProvisionRunReq,
};
use crate::sa_provision::helpers::{is_retryable_sa_key_error, normalize_drive_perm_role};
use crate::sa_provision::provision::resolve_provision_auth_mode;
use crate::sa_provision::{SaProvisionJobGuard, SaProvisionRuntime, SaProvisionService};
use chrono::Utc;
use parking_lot::Mutex;
use std::collections::HashSet;
use std::sync::Arc;
use uuid::Uuid;

#[allow(dead_code)]
struct ProgressUpdate {
    job_id: String,
    phase: String,
    processed: usize,
    total: Option<usize>,
}

#[derive(Default)]
struct MockProvisionRuntime {
    active_jobs: Arc<Mutex<HashSet<(String, String)>>>,
    progress_updates: Arc<Mutex<Vec<ProgressUpdate>>>,
    logs: Arc<Mutex<Vec<(String, String, String)>>>,
}

impl SaProvisionRuntime for MockProvisionRuntime {
    fn begin_job(
        &self,
        kind: &str,
        target_id: &str,
        _target_name: &str,
        _action_label: &str,
        _phase: &str,
    ) -> SaProvisionJobGuard {
        let id = Uuid::new_v4().to_string();
        let key = (kind.to_string(), target_id.to_string());
        self.active_jobs.lock().insert(key.clone());
        let active_jobs = Arc::clone(&self.active_jobs);
        let control = Arc::new(JobControl::new());
        let ctrl_for_drop = Arc::clone(&control);
        SaProvisionJobGuard::new(
            id,
            control,
            Some(Box::new(move || {
                ctrl_for_drop.cancel();
                active_jobs.lock().remove(&key);
            })),
        )
    }

    fn has_active_job(&self, kind: &str, target_id: &str) -> bool {
        self.active_jobs
            .lock()
            .contains(&(kind.to_string(), target_id.to_string()))
    }

    fn update_job_progress(
        &self,
        job_id: &str,
        phase: String,
        processed: usize,
        total: Option<usize>,
    ) {
        self.progress_updates.lock().push(ProgressUpdate {
            job_id: job_id.to_string(),
            phase,
            processed,
            total,
        });
    }

    fn emit_log(&self, level: &str, scope: &str, message: String) {
        self.logs
            .lock()
            .push((level.to_string(), scope.to_string(), message));
    }
}

fn new_test_service(
    prefix: &str,
) -> (
    std::path::PathBuf,
    BlockingWriteDb,
    SaProvisionService,
    Arc<MockProvisionRuntime>,
) {
    let tmp_dir = std::env::temp_dir().join(format!("{}_{}", prefix, Uuid::new_v4().simple()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let runtime = Arc::new(MockProvisionRuntime::default());
    let svc = SaProvisionService::new(db.clone(), gdrive, runtime.clone());
    (tmp_dir, db.blocking(), svc, runtime)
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
    let (tmp_dir, _db, svc, runtime) = new_test_service("strmflow_sa_prov_guard");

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
    let err = svc.run_sa_provision(&bad_req).await.unwrap_err();
    assert!(
        err.to_string().contains("不支持的授权模式: magic_mode"),
        "unexpected error: {}",
        err
    );
    assert!(!svc.has_active_job("sa_provision", "global"));

    // 3. Active job duplication must be rejected while another sa_provision job holds the slot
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

    // 4. Once released, generate_only with generate_sas=false completes cleanly with 0 targets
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
async fn test_run_sa_cleanup_validation_and_dry_run_isolation() {
    let (tmp_dir, db, svc, _runtime) = new_test_service("strmflow_sa_clean_guard");

    // 1. No cleanup flags selected -> rejected with clear validation error
    let empty_req = blank_cleanup_req();
    let err = svc.run_sa_cleanup(&empty_req).await.unwrap_err();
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

    let report = svc.run_sa_cleanup(&dry_req).await.unwrap();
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
    let (tmp_dir, db, svc, _runtime) = new_test_service("strmflow_pool_opts");

    // Missing pool returns an error
    assert!(svc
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
    let (deleted_sas, unbound) = svc
        .delete_pool_with_options("pool_keep", false)
        .await
        .unwrap();
    assert_eq!(deleted_sas, 0);
    assert!(unbound.is_empty());
    assert!(db.get_pool("pool_keep").unwrap().is_none());
    assert!(db.get_account("sa_only").unwrap().is_some());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[tokio::test]
async fn test_delete_pool_and_local_cleanup_safety_isolation() {
    let (tmp_dir, db, svc, _runtime) = new_test_service("strmflow_cleanup_test");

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
    let preview = svc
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
    let (deleted_sas, unbound) = svc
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
    let (tmp_dir, db, svc, _runtime) = new_test_service("strmflow_watch_acc");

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
    let (deleted_sas, _unbound) = svc.delete_pool_with_options("pool_w", true).await.unwrap();
    assert_eq!(deleted_sas, 1);
    assert!(db.get_account("sa_watch_bound").unwrap().is_some());
    assert!(db.get_account("sa_unused").unwrap().is_none());

    // Deleting an account directly clears dangling watch_account_id on drives
    db.delete_account("sa_watch_bound").unwrap();
    let after_del = db.get_drive("drv_w").unwrap().unwrap();
    assert_eq!(after_del.watch_account_id, "");
    assert_eq!(after_del.effective_watch_account_id(), "oauth_primary");

    // Free @googlegroups.com history dedup, domain filtering & local listing
    svc.record_free_group_history("not-free@example.com")
        .await
        .unwrap();
    svc.record_free_group_history("My-Pool@GoogleGroups.com")
        .await
        .unwrap();
    svc.record_free_group_history("second-pool@googlegroups.com")
        .await
        .unwrap();
    svc.record_free_group_history("my-pool@googlegroups.com")
        .await
        .unwrap();
    let hist = svc.list_free_group_history().await.unwrap();
    assert_eq!(
        hist,
        vec![
            "my-pool@googlegroups.com".to_string(),
            "second-pool@googlegroups.com".to_string()
        ]
    );
    let listed = svc.list_free_groups_for_account(None).await.unwrap();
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
    let (tmp_dir, db, svc, _runtime) = new_test_service("strmflow_ind_sa_clean");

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
    let rep = svc.run_sa_cleanup(&req).await.unwrap();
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
async fn test_batched_exclusive_pool_sas_and_local_cleanup_tx_semantics() {
    let (tmp_dir, db, svc, _runtime) = new_test_service("strmflow_batch_sa_cleanup");

    let oauth_mgr = make_test_account("oauth_mgr", "mgr@gmail.com", false, "");
    let sa_a = make_test_account("sa_a", "sa_a@proj.iam.gserviceaccount.com", true, "proj");
    let sa_b = make_test_account("sa_b", "sa_b@proj.iam.gserviceaccount.com", true, "proj");
    let sa_c = make_test_account("sa_c", "sa_c@proj.iam.gserviceaccount.com", true, "proj");
    let sa_shared = make_test_account(
        "sa_shared",
        "sa_shared@proj.iam.gserviceaccount.com",
        true,
        "proj",
    );
    let sa_primary = make_test_account(
        "sa_primary",
        "sa_primary@proj.iam.gserviceaccount.com",
        true,
        "proj",
    );
    for a in [&oauth_mgr, &sa_a, &sa_b, &sa_c, &sa_shared, &sa_primary] {
        db.upsert_account(a).unwrap();
    }

    let now = Utc::now();
    let roles: Vec<crate::models::AccountDriveRole> = ["sa_a", "sa_b", "sa_c", "sa_shared"]
        .into_iter()
        .map(|aid| crate::models::AccountDriveRole {
            account_id: aid.into(),
            drive_id: "drv_batch".into(),
            role: "organizer".into(),
            can_read: true,
            can_upload: true,
            can_trash_move: true,
            error: String::new(),
            checked_at: now,
        })
        .collect();
    db.upsert_account_drive_roles_batch(&roles).unwrap();

    db.upsert_pool(&AccountPool {
        id: "pool_one".into(),
        name: "PoolOne".into(),
        description: String::new(),
        account_ids: vec![
            "oauth_mgr".into(),
            "sa_a".into(),
            "sa_b".into(),
            "sa_shared".into(),
            "sa_primary".into(),
        ],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: now,
    })
    .unwrap();
    db.upsert_pool(&AccountPool {
        id: "pool_two".into(),
        name: "PoolTwo".into(),
        description: String::new(),
        account_ids: vec!["sa_c".into(), "sa_shared".into()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: now,
    })
    .unwrap();
    db.upsert_drive(&make_test_drive(
        "drv_batch",
        "BatchDrive",
        "sa_primary",
        "",
        "pool_one",
    ))
    .unwrap();

    // Live run_sa_cleanup on pool_one batch-deletes sa_a and sa_b, keeping oauth_mgr, sa_shared, sa_primary.
    let report = svc
        .run_sa_cleanup(&SaCleanupReq {
            dry_run: false,
            pool_id: "pool_one".into(),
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
            delete_local_sas: true,
            delete_pool: false,
        })
        .await
        .unwrap();
    assert_eq!(report.local_sas_matched, 2);
    assert_eq!(report.local_sas_deleted, 2);
    assert!(report.errors.is_empty());
    assert!(db.get_account("sa_a").unwrap().is_none());
    assert!(db.get_account("sa_b").unwrap().is_none());
    assert!(db.get_account("oauth_mgr").unwrap().is_some());
    assert!(db.get_account("sa_shared").unwrap().is_some());
    assert!(db.get_account("sa_primary").unwrap().is_some());
    let pool_one_after = db.get_pool("pool_one").unwrap().unwrap();
    assert_eq!(
        pool_one_after.account_ids,
        vec![
            "oauth_mgr".to_string(),
            "sa_shared".to_string(),
            "sa_primary".to_string()
        ]
    );
    let remaining_roles = db.list_account_drive_roles_for_drive("drv_batch").unwrap();
    assert!(!remaining_roles.contains_key("sa_a"));
    assert!(!remaining_roles.contains_key("sa_b"));
    assert!(remaining_roles.contains_key("sa_c"));
    assert!(remaining_roles.contains_key("sa_shared"));

    // delete_pool_with_options on pool_two batch-deletes only sa_c (sa_shared is still in pool_one).
    let (deleted_sas, _) = svc
        .delete_pool_with_options("pool_two", true)
        .await
        .unwrap();
    assert_eq!(deleted_sas, 1);
    assert!(db.get_pool("pool_two").unwrap().is_none());
    assert!(db.get_account("sa_c").unwrap().is_none());
    assert!(db.get_account("sa_shared").unwrap().is_some());
    let roles_after = db.list_account_drive_roles_for_drive("drv_batch").unwrap();
    assert!(!roles_after.contains_key("sa_c"));
    assert!(roles_after.contains_key("sa_shared"));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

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
