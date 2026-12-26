mod cleanup;
mod cleanup_gating;
mod hardening;
mod helpers;
mod permissions;
mod provision;

use crate::db::{BlockingWriteDb, Database};
use crate::gdrive::GoogleDriveHub;
use crate::job_control::JobControl;
use crate::models::{DriveRecord, GoogleAccount, GoogleAuthType, SaCleanupReq, SaProvisionRunReq};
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

fn make_oauth_admin(id: &str, email: &str) -> GoogleAccount {
    let mut acc = make_test_account(id, email, false, "");
    acc.client_id = "cid".into();
    acc.client_secret = "csec".into();
    acc.refresh_token = "rtok".into();
    acc.read_only_lock = false;
    acc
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
        provider_type: Default::default(),
        provider_config_json: "{}".to_string(),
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
