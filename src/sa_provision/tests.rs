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
    last_control: Arc<Mutex<Option<Arc<JobControl>>>>,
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
        *self.last_control.lock() = Some(Arc::clone(&control));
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

fn new_mock_http_service(
    prefix: &str,
    base_url: &str,
) -> (
    std::path::PathBuf,
    Database,
    BlockingWriteDb,
    GoogleDriveHub,
    SaProvisionService,
    Arc<MockProvisionRuntime>,
) {
    let tmp_dir = std::env::temp_dir().join(format!("{}_{}", prefix, Uuid::new_v4().simple()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let gdrive = GoogleDriveHub::new_with_base_urls("", 100.0, base_url, base_url).unwrap();
    gdrive.set_retry_backoff_ms(1);
    gdrive.set_test_drive_api_base(format!("{}/drive/v3", base_url));
    gdrive.set_test_token_uri_override(format!("{}/token", base_url));
    gdrive.set_test_iam_api_base(base_url);
    gdrive.set_test_admin_api_base(base_url);
    gdrive.set_test_cloud_identity_api_base(base_url);
    gdrive.set_test_cloud_resource_manager_api_base(base_url);
    gdrive.set_test_service_usage_api_base(base_url);
    let runtime = Arc::new(MockProvisionRuntime::default());
    let svc = SaProvisionService::new(db.clone(), gdrive.clone(), runtime.clone());
    let bdb = db.blocking();
    (tmp_dir, db, bdb, gdrive, svc, runtime)
}

fn make_oauth_admin(id: &str, email: &str) -> GoogleAccount {
    let mut acc = make_test_account(id, email, false, "");
    acc.client_id = "cid".into();
    acc.client_secret = "csec".into();
    acc.refresh_token = "rtok".into();
    acc.read_only_lock = false;
    acc
}

fn make_sa_key_b64(project_id: &str, sa_email: &str, private_key_pem: &str) -> String {
    use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
    use base64::Engine as _;

    let payload = serde_json::json!({
        "type": "service_account",
        "project_id": project_id,
        "private_key_id": "test-key-id",
        "private_key": private_key_pem,
        "client_email": sa_email,
        "client_id": "1234567890",
        "token_uri": "https://oauth2.googleapis.com/token"
    });
    BASE64_STANDARD.encode(serde_json::to_vec(&payload).unwrap())
}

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
async fn test_run_sa_cleanup_totals_and_completion_log_emission() {
    let (tmp_dir, db, svc, runtime) = new_test_service("strmflow_sa_clean_totals_log");

    db.upsert_account(&make_test_account(
        "sa_clean_1",
        "sa_clean_1@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    db.upsert_account(&make_test_account(
        "sa_clean_2",
        "sa_clean_2@demo.iam.gserviceaccount.com",
        true,
        "demo",
    ))
    .unwrap();
    db.upsert_pool(&AccountPool {
        id: "pool_clean_log".into(),
        name: "CleanupLogPool".into(),
        description: String::new(),
        account_ids: vec!["sa_clean_1".into(), "sa_clean_2".into()],
        strategy: PoolScheduleStrategy::LeastInflight,
        max_concurrency: 0,
        cooldown_base_secs: 15,
        created_at: Utc::now(),
    })
    .unwrap();

    // Dry-run computes total_matched without mutating records or emitting completion logs.
    let mut dry_req = blank_cleanup_req();
    dry_req.dry_run = true;
    dry_req.pool_id = "pool_clean_log".into();
    dry_req.delete_local_sas = true;
    dry_req.delete_pool = true;

    let dry_report = svc.run_sa_cleanup(&dry_req).await.unwrap();
    assert!(dry_report.dry_run);
    assert_eq!(dry_report.local_sas_matched, 2);
    assert_eq!(dry_report.local_sas_deleted, 0);
    assert!(dry_report.pool_will_delete);
    assert!(!dry_report.pool_deleted);
    assert_eq!(dry_report.total_matched, 3);
    assert_eq!(dry_report.total_executed, 0);
    assert!(
        runtime.logs.lock().is_empty(),
        "dry-run cleanup must not emit completion logs"
    );
    assert!(!svc.has_active_job("sa_cleanup", "pool_clean_log"));

    // Live run deletes both SAs and the pool, updates totals, emits AutoSA SUCCESS log, and releases job guard.
    let mut live_req = dry_req;
    live_req.dry_run = false;

    let live_report = svc.run_sa_cleanup(&live_req).await.unwrap();
    assert!(!live_report.dry_run);
    assert!(live_report.errors.is_empty());
    assert_eq!(live_report.local_sas_matched, 2);
    assert_eq!(live_report.local_sas_deleted, 2);
    assert!(live_report.pool_will_delete);
    assert!(live_report.pool_deleted);
    assert_eq!(live_report.total_matched, 3);
    assert_eq!(live_report.total_executed, 3);
    assert!(!svc.has_active_job("sa_cleanup", "pool_clean_log"));
    assert!(db.get_account("sa_clean_1").unwrap().is_none());
    assert!(db.get_account("sa_clean_2").unwrap().is_none());
    assert!(db.get_pool("pool_clean_log").unwrap().is_none());

    let logs = runtime.logs.lock().clone();
    assert!(
        logs.iter().any(|(level, scope, msg)| {
            level == "SUCCESS"
                && scope == "AutoSA"
                && msg.contains("全链路清理结束")
                && msg.contains("本地 SA 删除 2/2 +删池")
                && msg.contains("错误 0 条")
        }),
        "expected AutoSA SUCCESS completion log with totals, got: {:?}",
        logs
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
