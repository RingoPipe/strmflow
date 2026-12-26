use axum::{
    extract::{Path as AxumPath, Query, State},
    http::{Method, StatusCode},
    response::IntoResponse,
    routing::{get, patch},
    Json, Router,
};
use chrono::Utc;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use strmflow::db::Database;
use strmflow::drive_role::{
    drive_role_cn_label, drive_role_rank, normalize_drive_role_target, normalize_sa_drive_role,
};
use strmflow::engine::SyncCoordinator;
use strmflow::gdrive::GoogleDriveHub;
use strmflow::integrations::IntegrationDispatcher;
use strmflow::job_control::JobControl;
use strmflow::models::{
    AccountPool, DrivePermissionBrief, DriveRecord, GoogleAccount, GoogleAuthType,
    PoolScheduleStrategy, SaCleanupReq, SaProvisionRevokeReq, SaProvisionRunReq,
};
use strmflow::path_confinement::join_rel_path;
use strmflow::path_utils::{is_strict_descendant_path, norm_slash_path, parent_slash_path};
use strmflow::sa_provision::SaProvisionService;
use tempfile::TempDir;

// ============================================================================
// Self-contained mock Drive Admin HTTP server & test harness
// ============================================================================

#[derive(Debug, Clone)]
struct RecordedHttpCall {
    method: String,
    path: String,
    body: Option<Value>,
}

#[derive(Debug, Clone)]
struct MockHttpResp {
    status: StatusCode,
    body: Value,
}

impl MockHttpResp {
    fn ok(body: Value) -> Self {
        Self {
            status: StatusCode::OK,
            body,
        }
    }

    fn err(status: StatusCode, body: Value) -> Self {
        Self { status, body }
    }
}

#[derive(Default)]
struct MockAdminState {
    calls: Vec<RecordedHttpCall>,
    /// `drive_id -> GET /drive/v3/drives/{drive_id}` response
    drive_meta: HashMap<String, MockHttpResp>,
    /// `(drive_id, page_token) -> GET /drive/v3/files/{drive_id}/permissions` response
    perm_pages: HashMap<(String, String), MockHttpResp>,
    /// `drive_id -> POST /drive/v3/files/{drive_id}/permissions` response
    create_perm: HashMap<String, MockHttpResp>,
    /// `(drive_id, perm_id) -> PATCH /drive/v3/files/{drive_id}/permissions/{perm_id}` response
    update_perm: HashMap<(String, String), MockHttpResp>,
    /// `(drive_id, perm_id) -> DELETE /drive/v3/files/{drive_id}/permissions/{perm_id}` response
    delete_perm: HashMap<(String, String), MockHttpResp>,
}

struct MockAdminServer {
    base_url: String,
    state: Arc<Mutex<MockAdminState>>,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for MockAdminServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl MockAdminServer {
    async fn start() -> Self {
        let state = Arc::new(Mutex::new(MockAdminState::default()));
        let app = Router::new()
            .route("/drive/v3/drives/:drive_id", get(handle_drive_meta))
            .route(
                "/drive/v3/files/:drive_id/permissions",
                get(handle_list_permissions).post(handle_create_permission),
            )
            .route(
                "/drive/v3/files/:drive_id/permissions/:perm_id",
                patch(handle_update_permission).delete(handle_delete_permission),
            )
            .with_state(state.clone());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock admin server");
        let addr = listener.local_addr().expect("mock admin local_addr");
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        Self {
            base_url: format!("http://{}", addr),
            state,
            handle,
        }
    }

    fn set_drive_meta(&self, drive_id: &str, resp: MockHttpResp) {
        self.state
            .lock()
            .drive_meta
            .insert(drive_id.to_string(), resp);
    }

    fn set_permissions_page(&self, drive_id: &str, page_token: &str, resp: MockHttpResp) {
        self.state
            .lock()
            .perm_pages
            .insert((drive_id.to_string(), page_token.to_string()), resp);
    }

    fn set_create_permission(&self, drive_id: &str, resp: MockHttpResp) {
        self.state
            .lock()
            .create_perm
            .insert(drive_id.to_string(), resp);
    }

    fn set_update_permission(&self, drive_id: &str, perm_id: &str, resp: MockHttpResp) {
        self.state
            .lock()
            .update_perm
            .insert((drive_id.to_string(), perm_id.to_string()), resp);
    }

    fn set_delete_permission(&self, drive_id: &str, perm_id: &str, resp: MockHttpResp) {
        self.state
            .lock()
            .delete_perm
            .insert((drive_id.to_string(), perm_id.to_string()), resp);
    }

    fn calls(&self) -> Vec<RecordedHttpCall> {
        self.state.lock().calls.clone()
    }

    fn clear_calls(&self) {
        self.state.lock().calls.clear();
    }
}

fn record_call(
    state: &Arc<Mutex<MockAdminState>>,
    method: Method,
    path: String,
    body: Option<Value>,
) {
    state.lock().calls.push(RecordedHttpCall {
        method: method.to_string(),
        path,
        body,
    });
}

async fn handle_drive_meta(
    State(state): State<Arc<Mutex<MockAdminState>>>,
    AxumPath(drive_id): AxumPath<String>,
) -> impl IntoResponse {
    record_call(
        &state,
        Method::GET,
        format!("/drive/v3/drives/{}", drive_id),
        None,
    );
    let resp = state
        .lock()
        .drive_meta
        .get(&drive_id)
        .cloned()
        .unwrap_or_else(|| {
            MockHttpResp::ok(json!({
                "id": drive_id,
                "name": format!("Drive-{}", drive_id),
                "capabilities": {
                    "canManageMembers": true,
                    "canListChildren": true,
                    "canAddChildren": false
                },
                "restrictions": {
                    "domainUsersOnly": false
                }
            }))
        });
    (resp.status, Json(resp.body))
}

async fn handle_list_permissions(
    State(state): State<Arc<Mutex<MockAdminState>>>,
    AxumPath(drive_id): AxumPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    record_call(
        &state,
        Method::GET,
        format!("/drive/v3/files/{}/permissions", drive_id),
        None,
    );
    let pt = query.get("pageToken").cloned().unwrap_or_default();
    let resp = state
        .lock()
        .perm_pages
        .get(&(drive_id, pt))
        .cloned()
        .unwrap_or_else(|| MockHttpResp::ok(json!({ "permissions": [] })));
    (resp.status, Json(resp.body))
}

async fn handle_create_permission(
    State(state): State<Arc<Mutex<MockAdminState>>>,
    AxumPath(drive_id): AxumPath<String>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    record_call(
        &state,
        Method::POST,
        format!("/drive/v3/files/{}/permissions", drive_id),
        Some(body),
    );
    let resp = state
        .lock()
        .create_perm
        .get(&drive_id)
        .cloned()
        .unwrap_or_else(|| MockHttpResp::ok(json!({ "id": "perm_created" })));
    (resp.status, Json(resp.body))
}

async fn handle_update_permission(
    State(state): State<Arc<Mutex<MockAdminState>>>,
    AxumPath((drive_id, perm_id)): AxumPath<(String, String)>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    record_call(
        &state,
        Method::PATCH,
        format!("/drive/v3/files/{}/permissions/{}", drive_id, perm_id),
        Some(body),
    );
    let resp = state
        .lock()
        .update_perm
        .get(&(drive_id, perm_id))
        .cloned()
        .unwrap_or_else(|| MockHttpResp::ok(json!({ "id": "perm_updated" })));
    (resp.status, Json(resp.body))
}

async fn handle_delete_permission(
    State(state): State<Arc<Mutex<MockAdminState>>>,
    AxumPath((drive_id, perm_id)): AxumPath<(String, String)>,
) -> impl IntoResponse {
    record_call(
        &state,
        Method::DELETE,
        format!("/drive/v3/files/{}/permissions/{}", drive_id, perm_id),
        None,
    );
    let resp = state
        .lock()
        .delete_perm
        .get(&(drive_id, perm_id))
        .cloned()
        .unwrap_or_else(|| MockHttpResp::ok(json!({})));
    (resp.status, Json(resp.body))
}

struct SaTestHarness {
    db: Database,
    gdrive: GoogleDriveHub,
    coord: SyncCoordinator,
    sa_provision: SaProvisionService,
    mock: MockAdminServer,
    // Keep TempDir declared last: Rust drops struct fields in declaration order,
    // so SQLite connections in `db` and `coord` must drop before temp dir cleanup.
    _temp_dir: TempDir,
}

impl SaTestHarness {
    async fn new() -> Self {
        let temp_dir = TempDir::new().expect("create TempDir");
        let db_path = temp_dir.path().join("sa_test.db");
        let mock = MockAdminServer::start().await;
        let db = Database::open(&db_path).expect("open sqlite db");
        let gdrive = GoogleDriveHub::new_with_base_urls("", 200.0, &mock.base_url, &mock.base_url)
            .expect("create GoogleDriveHub");
        let dispatcher = IntegrationDispatcher::new().expect("create IntegrationDispatcher");
        let coord = SyncCoordinator::new(db.clone(), gdrive.clone(), dispatcher)
            .with_disk_logging_disabled();
        let sa_provision = SaProvisionService::from_coordinator(&coord);
        Self {
            db,
            gdrive,
            coord,
            sa_provision,
            mock,
            _temp_dir: temp_dir,
        }
    }

    async fn seed_account(
        &self,
        id: &str,
        email: &str,
        is_sa: bool,
        project_id: &str,
    ) -> GoogleAccount {
        let acc = GoogleAccount {
            id: id.to_string(),
            name: format!("Acc-{}", id),
            email: email.to_string(),
            auth_type: if is_sa {
                GoogleAuthType::ServiceAccount
            } else {
                GoogleAuthType::OAuth
            },
            client_id: "cid".to_string(),
            client_secret: "csec".to_string(),
            refresh_token: if is_sa {
                String::new()
            } else {
                "rtok".to_string()
            },
            sa_private_key: String::new(),
            sa_project_id: project_id.to_string(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(200.0),
            enabled: true,
            read_only_lock: is_sa,
            created_at: Utc::now(),
        };
        self.db.upsert_account(&acc).await.expect("upsert account");
        self.gdrive
            .auth()
            .seed_access_token(id, &format!("mock_tok_{}", id));
        acc
    }

    async fn seed_drive(
        &self,
        drive_id: &str,
        drive_name: &str,
        account_id: &str,
        watch_account_id: &str,
        pool_id: &str,
        is_team_drive: bool,
    ) -> DriveRecord {
        let drv = DriveRecord {
            drive_id: drive_id.to_string(),
            account_id: account_id.to_string(),
            watch_account_id: watch_account_id.to_string(),
            pool_id: pool_id.to_string(),
            pull_concurrency_mode: "manual".to_string(),
            pull_concurrency: 1,
            pull_stream_cap: 1,
            pull_calibrated_at: None,
            drive_name: drive_name.to_string(),
            remark: String::new(),
            is_team_drive,
            start_page_token: "100".to_string(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        };
        self.db.upsert_drive(&drv).await.expect("upsert drive");
        drv
    }

    async fn seed_pool(&self, id: &str, name: &str, account_ids: Vec<&str>) -> AccountPool {
        let pool = AccountPool {
            id: id.to_string(),
            name: name.to_string(),
            description: String::new(),
            account_ids: account_ids.into_iter().map(String::from).collect(),
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 0,
            cooldown_base_secs: 15,
            created_at: Utc::now(),
        };
        self.db.upsert_pool(&pool).await.expect("upsert pool");
        pool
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
        auth_mode: auth_mode.to_string(),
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
// 1. JobControl & SyncCoordinator Job Lifecycle Tests
// ============================================================================

#[tokio::test]
async fn test_job_control_pause_resume_and_cancel_wakes_all_waiters() {
    let ctrl = Arc::new(JobControl::default());
    assert!(!ctrl.is_cancelled());
    assert!(!ctrl.is_paused());
    assert!(!ctrl.wait_if_paused_or_cancelled().await);

    // Pause parks multiple concurrent waiters until resume().
    ctrl.pause();
    assert!(ctrl.is_paused());
    assert!(!ctrl.is_cancelled());

    let mut resume_waiters = Vec::new();
    for _ in 0..4 {
        let c = ctrl.clone();
        resume_waiters.push(tokio::spawn(async move {
            c.wait_if_paused_or_cancelled().await
        }));
    }
    tokio::time::sleep(Duration::from_millis(30)).await;
    for h in &resume_waiters {
        assert!(!h.is_finished(), "waiters must remain parked while paused");
    }

    ctrl.resume();
    assert!(!ctrl.is_paused());
    for h in resume_waiters {
        let cancelled = tokio::time::timeout(Duration::from_secs(2), h)
            .await
            .expect("resume must wake waiter promptly")
            .expect("waiter task should not panic");
        assert!(!cancelled, "resume should report non-cancelled");
    }

    // Cancel while paused clears paused flag and wakes both wait_if_paused_or_cancelled and cancelled().
    ctrl.pause();
    assert!(ctrl.is_paused());

    let c1 = ctrl.clone();
    let pause_waiter = tokio::spawn(async move { c1.wait_if_paused_or_cancelled().await });
    let c2 = ctrl.clone();
    let cancel_waiter = tokio::spawn(async move { c2.cancelled().await });
    tokio::time::sleep(Duration::from_millis(30)).await;

    ctrl.cancel();
    assert!(ctrl.is_cancelled());
    assert!(!ctrl.is_paused(), "cancel must clear paused state");

    let was_cancelled = tokio::time::timeout(Duration::from_secs(2), pause_waiter)
        .await
        .expect("cancel must wake paused waiter")
        .expect("pause waiter should not panic");
    assert!(was_cancelled);

    tokio::time::timeout(Duration::from_secs(2), cancel_waiter)
        .await
        .expect("cancel must resolve cancelled() future")
        .expect("cancel waiter should not panic");

    // Subsequent calls resolve immediately.
    assert!(ctrl.wait_if_paused_or_cancelled().await);
    tokio::time::timeout(Duration::from_secs(1), ctrl.cancelled())
        .await
        .expect("already-cancelled future resolves immediately");
    assert!(ctrl.elapsed_seconds() < 60);
}

#[tokio::test]
async fn test_job_control_hierarchical_child_propagation_and_weak_pruning() {
    let root = Arc::new(JobControl::new());
    let branch_a = Arc::new(JobControl::new());
    let leaf_a = Arc::new(JobControl::new());
    let branch_b = Arc::new(JobControl::new());

    root.link_child(&branch_a);
    branch_a.link_child(&leaf_a);
    root.link_child(&branch_b);

    // Drop a temporary child before linking another to exercise weak-ref pruning.
    {
        let ephemeral = Arc::new(JobControl::new());
        root.link_child(&ephemeral);
    }

    // Cancelling branch_a propagates to leaf_a without cancelling root or branch_b.
    branch_a.cancel();
    assert!(branch_a.is_cancelled());
    assert!(leaf_a.is_cancelled());
    assert!(!root.is_cancelled());
    assert!(!branch_b.is_cancelled());

    // Cancelling root propagates to branch_b (even if branch_b is currently paused).
    branch_b.pause();
    let b_clone = branch_b.clone();
    let waiter = tokio::spawn(async move { b_clone.wait_if_paused_or_cancelled().await });
    tokio::time::sleep(Duration::from_millis(20)).await;

    root.cancel();
    assert!(root.is_cancelled());
    assert!(branch_b.is_cancelled());
    assert!(!branch_b.is_paused());
    assert!(tokio::time::timeout(Duration::from_secs(2), waiter)
        .await
        .expect("child cancellation must wake paused child waiter")
        .unwrap());

    // Late-linked child after parent cancellation is cancelled immediately (no TOCTOU window).
    let late_child = Arc::new(JobControl::new());
    root.link_child(&late_child);
    assert!(late_child.is_cancelled());
}

#[tokio::test]
async fn test_job_control_concurrent_pause_resume_cancel_stress() {
    let ctrl = Arc::new(JobControl::new());
    let mut workers = Vec::new();
    for _ in 0..8 {
        let c = ctrl.clone();
        workers.push(tokio::spawn(async move {
            let mut iterations = 0usize;
            while !c.wait_if_paused_or_cancelled().await {
                iterations += 1;
                tokio::task::yield_now().await;
            }
            iterations
        }));
    }

    for _ in 0..25 {
        ctrl.pause();
        tokio::task::yield_now().await;
        ctrl.resume();
        tokio::task::yield_now().await;
    }
    ctrl.cancel();

    for h in workers {
        tokio::time::timeout(Duration::from_secs(3), h)
            .await
            .expect("worker must terminate cleanly without deadlock")
            .expect("worker should not panic");
    }
}

#[tokio::test]
async fn test_coordinator_job_registration_capabilities_transitions_and_raii_cleanup() {
    let h = SaTestHarness::new().await;
    assert!(!h.coord.has_active_work());
    assert!(h.coord.list_active_jobs().is_empty());

    // Register jobs of different kinds to verify capability matrix.
    let prov_guard = h.coord.begin_job(
        "sa_provision",
        "global",
        "SA Provisioner",
        "Provision",
        "init",
    );
    let task_guard = h
        .coord
        .begin_job("task_sync", "task_1", "Movies", "Sync", "scanning");
    let clean_guard = h
        .coord
        .begin_job("sa_cleanup", "pool_1", "Pool1", "Cleanup", "stage 1");

    assert!(h.coord.has_active_work());
    assert!(h.coord.has_active_job("sa_provision", "global"));
    assert!(h.coord.has_active_job("task_sync", "task_1"));
    assert!(!h.coord.has_active_job("task_sync", "task_missing"));

    let jobs = h.coord.list_active_jobs();
    assert_eq!(jobs.len(), 3);

    let prov_job = jobs.iter().find(|j| j.id == prov_guard.id()).unwrap();
    assert!(prov_job.can_pause && prov_job.can_cancel);
    assert_eq!(prov_job.state, "running");

    let task_job = jobs.iter().find(|j| j.id == task_guard.id()).unwrap();
    assert!(!task_job.can_pause && task_job.can_cancel);

    let clean_job = jobs.iter().find(|j| j.id == clean_guard.id()).unwrap();
    assert!(clean_job.can_pause && clean_job.can_cancel);

    let non_cancellable_guard =
        h.coord
            .begin_job("custom_readonly", "item_1", "Item1", "Inspect", "running");
    let non_cancellable_job = h
        .coord
        .list_active_jobs()
        .into_iter()
        .find(|j| j.id == non_cancellable_guard.id())
        .unwrap();
    assert!(!non_cancellable_job.can_pause && !non_cancellable_job.can_cancel);

    // Invalid operations must fail cleanly with descriptive errors.
    assert!(h.coord.pause_job("nonexistent-job").is_err());
    assert!(h.coord.resume_job("nonexistent-job").is_err());
    assert!(h.coord.cancel_job("nonexistent-job").is_err());
    assert!(h.coord.pause_job(task_guard.id()).is_err());
    assert!(h.coord.cancel_job(non_cancellable_guard.id()).is_err());
    drop(non_cancellable_guard);

    // Progress updates reflect in list_active_jobs.
    h.coord
        .update_job_progress(prov_guard.id(), "creating SAs", 3, Some(10));
    let updated = h
        .coord
        .list_active_jobs()
        .into_iter()
        .find(|j| j.id == prov_guard.id())
        .unwrap();
    assert_eq!(updated.phase, "creating SAs");
    assert_eq!(updated.processed, 3);
    assert_eq!(updated.total, Some(10));

    // Pause -> Resume -> Cancel transitions on pausable job.
    h.coord.pause_job(prov_guard.id()).unwrap();
    assert!(prov_guard.control().is_paused());
    assert_eq!(
        h.coord
            .list_active_jobs()
            .into_iter()
            .find(|j| j.id == prov_guard.id())
            .unwrap()
            .state,
        "paused"
    );

    h.coord.resume_job(prov_guard.id()).unwrap();
    assert!(!prov_guard.control().is_paused());
    assert_eq!(
        h.coord
            .list_active_jobs()
            .into_iter()
            .find(|j| j.id == prov_guard.id())
            .unwrap()
            .state,
        "running"
    );

    h.coord.cancel_job(prov_guard.id()).unwrap();
    assert!(prov_guard.control().is_cancelled());
    // While cancelling, pause/resume are rejected and phase is preserved against progress overwrites.
    assert!(h.coord.pause_job(prov_guard.id()).is_err());
    assert!(h.coord.resume_job(prov_guard.id()).is_err());
    h.coord
        .update_job_progress(prov_guard.id(), "should not overwrite", 4, Some(10));
    let cancelling = h
        .coord
        .list_active_jobs()
        .into_iter()
        .find(|j| j.id == prov_guard.id())
        .unwrap();
    assert_eq!(cancelling.state, "cancelling");
    assert_eq!(cancelling.phase, "正在安全停止...");
    assert_eq!(cancelling.processed, 4);

    // Dropping guards cancels controls and removes jobs from active registry.
    let task_ctrl = h.coord.get_job_control(task_guard.id()).unwrap();
    assert!(!task_ctrl.is_cancelled());
    drop(task_guard);
    assert!(task_ctrl.is_cancelled());
    assert!(!h.coord.has_active_job("task_sync", "task_1"));

    drop(prov_guard);
    drop(clean_guard);
    assert!(h.coord.list_active_jobs().is_empty());
    assert!(!h.coord.has_active_work());
}

#[tokio::test]
async fn test_coordinator_shutdown_drain_cancels_all_concurrent_jobs() {
    let h = SaTestHarness::new().await;
    let mut handles = Vec::new();

    for (kind, target) in [
        ("tree_pull", "drv_1"),
        ("sa_provision", "global"),
        ("task_sync", "task_1"),
    ] {
        let guard = h.coord.begin_job(kind, target, target, kind, "running");
        let ctrl = guard.control();
        handles.push(tokio::spawn(async move {
            let _guard = guard;
            ctrl.cancelled().await;
        }));
    }

    assert_eq!(h.coord.list_active_jobs().len(), 3);
    let drained = h.coord.shutdown_drain(Duration::from_secs(3)).await;
    assert!(drained, "shutdown_drain must complete once workers exit");
    assert!(h.coord.list_active_jobs().is_empty());
    assert!(!h.coord.has_active_work());

    for handle in handles {
        handle.await.expect("worker task should complete cleanly");
    }
}

// ============================================================================
// 2. Drive Role & Path Utilities Tests
// ============================================================================

#[test]
fn test_drive_role_parsing_sa_defaults_ranks_and_cn_labels() {
    // Canonical roles & aliases (case-insensitive, trimmed)
    let target_cases = [
        ("reader", Some("reader")),
        ("  VIEWER\t", Some("reader")),
        ("commenter", Some("commenter")),
        ("  COMMENTER ", Some("commenter")),
        ("writer", Some("writer")),
        ("Contributor", Some("writer")),
        ("fileOrganizer", Some("fileOrganizer")),
        ("FILEORGANIZER", Some("fileOrganizer")),
        ("content_manager", Some("fileOrganizer")),
        ("organizer", Some("organizer")),
        ("MANAGER", Some("organizer")),
        ("remove", Some("remove")),
        ("  ReMoVe ", Some("remove")),
        ("owner", None),
        ("admin", None),
        ("no_access", None),
        ("", None),
        ("   ", None),
    ];
    for (raw, expected) in target_cases {
        assert_eq!(
            normalize_drive_role_target(raw),
            expected,
            "normalize_drive_role_target({:?})",
            raw
        );
    }

    // SA provisioning defaults: organizer/manager/remove/unknown safely fall back to reader.
    let sa_cases = [
        ("fileOrganizer", "fileOrganizer"),
        ("  Content_Manager ", "fileOrganizer"),
        ("writer", "writer"),
        ("CONTRIBUTOR", "writer"),
        ("commenter", "commenter"),
        ("reader", "reader"),
        ("viewer", "reader"),
        ("organizer", "reader"),
        ("manager", "reader"),
        ("remove", "reader"),
        ("", "reader"),
        ("superadmin", "reader"),
    ];
    for (raw, expected) in sa_cases {
        assert_eq!(
            normalize_sa_drive_role(raw),
            expected,
            "normalize_sa_drive_role({:?})",
            raw
        );
    }

    // Strict monotonic privilege rank & alias equivalence.
    assert_eq!(drive_role_rank("organizer"), 5);
    assert_eq!(drive_role_rank("manager"), 5);
    assert_eq!(drive_role_rank("fileOrganizer"), 4);
    assert_eq!(drive_role_rank("content_manager"), 4);
    assert_eq!(drive_role_rank("writer"), 3);
    assert_eq!(drive_role_rank("contributor"), 3);
    assert_eq!(drive_role_rank("commenter"), 2);
    assert_eq!(drive_role_rank("reader"), 1);
    assert_eq!(drive_role_rank("viewer"), 1);
    assert_eq!(drive_role_rank("remove"), 0);
    assert_eq!(drive_role_rank("no_access"), 0);
    assert_eq!(drive_role_rank("unknown"), 0);

    // Chinese UI labels for all canonical, alias, and edge values.
    assert_eq!(drive_role_cn_label("organizer"), "管理员 (manager)");
    assert_eq!(drive_role_cn_label("  MANAGER "), "管理员 (manager)");
    assert_eq!(
        drive_role_cn_label("content_manager"),
        "内容管理员 (content_manager)"
    );
    assert_eq!(drive_role_cn_label("writer"), "贡献者 (contributor)");
    assert_eq!(drive_role_cn_label("commenter"), "评论者 (commenter)");
    assert_eq!(drive_role_cn_label("reader"), "查看者 (viewer)");
    assert_eq!(drive_role_cn_label("no_access"), "无访问权限");
    assert_eq!(drive_role_cn_label("remove"), "无访问权限");
    assert_eq!(drive_role_cn_label(""), "未知");
}

#[test]
fn test_path_utils_slash_normalization_parent_and_descendant_edges() {
    // Separator & trailing-slash normalization (POSIX + Windows + mixed).
    assert_eq!(norm_slash_path(""), "");
    assert_eq!(norm_slash_path("   \t "), "");
    assert_eq!(norm_slash_path("/"), "/");
    assert_eq!(norm_slash_path("////"), "/");
    assert_eq!(norm_slash_path(r"\"), "/");
    assert_eq!(norm_slash_path(r"\\\"), "/");
    assert_eq!(norm_slash_path(r"\Media\Anime\S01\"), "/Media/Anime/S01");
    assert_eq!(
        norm_slash_path(r"  \Media/Anime\S01/  "),
        "/Media/Anime/S01"
    );
    assert_eq!(
        norm_slash_path(r"\\nas\Media\Movies\"),
        "//nas/Media/Movies"
    );
    assert_eq!(norm_slash_path(r"Movies\2026\"), "Movies/2026");

    // Parent path computation across root, nested, Windows, and relative inputs.
    assert_eq!(parent_slash_path(""), "/");
    assert_eq!(parent_slash_path("/"), "/");
    assert_eq!(parent_slash_path(r"\"), "/");
    assert_eq!(parent_slash_path("/Media"), "/");
    assert_eq!(parent_slash_path("/Media/"), "/");
    assert_eq!(parent_slash_path("/Media/Anime/S01"), "/Media/Anime");
    assert_eq!(parent_slash_path(r"\Media\Anime\S01\"), "/Media/Anime");
    assert_eq!(parent_slash_path("leaf.mkv"), "");
    assert_eq!(parent_slash_path("a/b/c.mkv"), "a/b");

    // Strict descendant checks including sibling-prefix trap & mixed separators.
    assert!(is_strict_descendant_path("/Media/Anime/Ep1.mkv", "/Media"));
    assert!(is_strict_descendant_path(
        r"\Media\Anime\Ep1.mkv",
        "/Media/"
    ));
    assert!(is_strict_descendant_path("/Media", "/"));
    assert!(is_strict_descendant_path(r"\Media\Sub", r"\"));
    assert!(!is_strict_descendant_path("/", "/"));
    assert!(!is_strict_descendant_path("/Media", "/Media"));
    assert!(!is_strict_descendant_path("/Media/", r"\Media"));
    assert!(!is_strict_descendant_path("/Media2/Ep1.mkv", "/Media"));
    assert!(!is_strict_descendant_path("Media/Ep1.mkv", "/"));
    assert!(!is_strict_descendant_path("", "/Media"));
    assert!(!is_strict_descendant_path("/Media/Ep1.mkv", ""));
}

#[test]
fn test_path_utils_join_rel_path_separators_traversal_and_symlink_escape() {
    let tmp = TempDir::new().expect("create TempDir");
    let base = tmp.path().join("root");
    std::fs::create_dir_all(&base).unwrap();

    // Valid POSIX, Windows backslash, and redundant-separator relative paths.
    let p1 = join_rel_path(&base, "Movies/2026/Title.mkv").unwrap();
    assert_eq!(p1, base.join("Movies").join("2026").join("Title.mkv"));

    let p2 = join_rel_path(&base, r"Anime\Season 1\Ep01.strm").unwrap();
    assert_eq!(p2, base.join("Anime").join("Season 1").join("Ep01.strm"));

    let p3 = join_rel_path(&base, "Shows//S01///E01.nfo").unwrap();
    assert_eq!(p3, base.join("Shows").join("S01").join("E01.nfo"));

    // Invalid / traversal / absolute / NUL paths must be rejected.
    for bad in [
        "",
        "/",
        r"\",
        "/etc/passwd",
        r"\Windows\System32",
        "..",
        "../outside",
        "a/../../outside",
        r"a\..\outside",
        ".",
        "./local",
        "a/./b",
        "bad\0name.mkv",
    ] {
        assert!(
            join_rel_path(&base, bad).is_err(),
            "expected join_rel_path to reject {:?}",
            bad
        );
    }

    // Unix symlink escape guard: symlink inside base pointing outside base must be rejected.
    #[cfg(unix)]
    {
        let outside = tmp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let escape_link = base.join("escape_link");
        std::os::unix::fs::symlink(&outside, &escape_link).unwrap();

        let err = join_rel_path(&base, "escape_link/secret.txt").unwrap_err();
        assert!(
            err.to_string().contains("越界超出根目录") || err.to_string().contains("符号链接"),
            "unexpected symlink escape error: {}",
            err
        );
    }
}

// ============================================================================
// 3. SA Provisioning Public Helpers, Groups, Permissions & Cleanup Tests
// ============================================================================

#[test]
fn test_sa_provision_gdrive_static_helpers_and_guards() {
    // Prefix sanitization & SA ID planning with collision avoidance.
    assert_eq!(strmflow::gdrive::sanitize_sa_prefix("  My_SA!!  "), "my-sa");
    assert_eq!(
        strmflow::gdrive::sanitize_sa_prefix("123-starts-digit"),
        "sf-123-starts-digit"
    );
    assert_eq!(strmflow::gdrive::sanitize_sa_prefix("a"), "strmflow-sa");
    assert!(strmflow::gdrive::sanitize_sa_prefix("a".repeat(40).as_str()).len() <= 22);

    let existing: HashSet<String> = [
        "media-sa-01@proj.iam.gserviceaccount.com".to_string(),
        "MEDIA-SA-03@proj.iam.gserviceaccount.com".to_string(),
    ]
    .into_iter()
    .collect();
    let planned = strmflow::gdrive::plan_next_sa_ids("Media SA", 3, &existing);
    assert_eq!(planned, vec!["media-sa-02", "media-sa-04", "media-sa-05"]);

    // 600-member Shared Drive headroom guard.
    assert_eq!(
        strmflow::gdrive::check_drive_member_headroom(590, 5, 595).unwrap(),
        0
    );
    assert!(strmflow::gdrive::check_drive_member_headroom(590, 6, 595).is_err());

    // Permission revocation matcher (case-insensitive, never matches unlisted/empty emails).
    let perms = [
        DrivePermissionBrief {
            id: "p1".into(),
            perm_type: "user".into(),
            role: "organizer".into(),
            email_address: "owner@gmail.com".into(),
            display_name: "Owner".into(),
        },
        DrivePermissionBrief {
            id: "p2".into(),
            perm_type: "user".into(),
            role: "reader".into(),
            email_address: "SA-01@proj.iam.gserviceaccount.com".into(),
            display_name: "SA 1".into(),
        },
        DrivePermissionBrief {
            id: "p3".into(),
            perm_type: "group".into(),
            role: "reader".into(),
            email_address: "pool-grp@googlegroups.com".into(),
            display_name: "Group".into(),
        },
        DrivePermissionBrief {
            id: "p4".into(),
            perm_type: "anyone".into(),
            role: "reader".into(),
            email_address: String::new(),
            display_name: String::new(),
        },
    ];
    let targets: HashSet<String> = [
        "  sa-01@proj.iam.gserviceaccount.com ".to_string(),
        "POOL-GRP@GOOGLEGROUPS.COM".to_string(),
        String::new(),
    ]
    .into_iter()
    .collect();
    let matched = strmflow::gdrive::match_permissions_for_revoke(&perms, &targets);
    let matched_ids: Vec<&str> = matched.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(matched_ids, vec!["p2", "p3"]);

    // Project display name sanitization.
    assert_eq!(
        strmflow::gdrive::sanitize_gcp_project_display_name("My  Pool!! @2026", "fallback-proj"),
        "My Pool!! 2026"
    );
    assert_eq!(
        strmflow::gdrive::sanitize_gcp_project_display_name("ab", "fallback-proj"),
        "fallback-proj"
    );

    // User-managed SA email validation & project extraction.
    assert!(strmflow::gdrive::is_user_managed_sa_email(
        "sf-sa-01@my-proj.iam.gserviceaccount.com"
    ));
    assert!(!strmflow::gdrive::is_user_managed_sa_email(
        "service-12345@gcp-sa-drive.iam.gserviceaccount.com"
    ));
    assert!(!strmflow::gdrive::is_user_managed_sa_email(
        "default@sub.proj.iam.gserviceaccount.com"
    ));
    assert!(!strmflow::gdrive::is_user_managed_sa_email(
        "owner@gmail.com"
    ));
    assert_eq!(
        strmflow::gdrive::extract_gcp_project_from_sa_email(
            "SF-SA-01@My-Proj.iam.gserviceaccount.com"
        ),
        Some("my-proj".to_string())
    );
    assert_eq!(
        strmflow::gdrive::extract_gcp_project_from_sa_email("owner@gmail.com"),
        None
    );

    // Free Google Group helpers.
    assert!(strmflow::gdrive::is_free_google_group_email(
        "My-Pool@GoogleGroups.com"
    ));
    assert!(!strmflow::gdrive::is_free_google_group_email(
        "pool@custom-domain.com"
    ));
    assert_eq!(
        strmflow::gdrive::free_google_group_manage_url("My-Pool@GoogleGroups.com"),
        "https://groups.google.com/g/my-pool/members"
    );
    assert_eq!(
        strmflow::gdrive::free_google_group_manage_url("invalid"),
        "https://groups.google.com/my-groups"
    );
}

#[tokio::test]
async fn test_sa_provision_free_group_history_cap_and_paginated_drive_reverse_lookup() {
    let h = SaTestHarness::new().await;
    h.seed_account("admin", "admin@gmail.com", false, "").await;
    h.seed_drive("drv_a", "DriveA", "admin", "", "", true).await;
    h.seed_drive("drv_b", "DriveB", "admin", "", "", true).await;
    // Non-team drive should be skipped by list_free_groups_for_account.
    h.seed_drive("drv_personal", "MyDrive", "admin", "", "", false)
        .await;

    // History ignores non-free emails and enforces 30-entry cap (most recent first).
    h.sa_provision
        .record_free_group_history("ignore@custom.com")
        .await
        .unwrap();
    for i in 0..35 {
        h.sa_provision
            .record_free_group_history(&format!("hist-{:02}@googlegroups.com", i))
            .await
            .unwrap();
    }
    let hist = h.sa_provision.list_free_group_history().await.unwrap();
    assert_eq!(hist.len(), 30);
    assert_eq!(hist[0], "hist-34@googlegroups.com");
    assert_eq!(hist[29], "hist-05@googlegroups.com");

    // Configure paginated permissions on DriveA and single page on DriveB.
    h.mock.set_permissions_page(
        "drv_a",
        "",
        MockHttpResp::ok(json!({
            "nextPageToken": "p2",
            "permissions": [
                { "id": "1", "type": "group", "role": "reader", "emailAddress": "shared-both@googlegroups.com" },
                { "id": "2", "type": "user", "role": "reader", "emailAddress": "not-a-group@googlegroups.com" }
            ]
        })),
    );
    h.mock.set_permissions_page(
        "drv_a",
        "p2",
        MockHttpResp::ok(json!({
            "permissions": [
                { "id": "3", "type": "group", "role": "reader", "emailAddress": "only-a@googlegroups.com" },
                { "id": "4", "type": "group", "role": "reader", "emailAddress": "org@company.com" }
            ]
        })),
    );
    h.mock.set_permissions_page(
        "drv_b",
        "",
        MockHttpResp::ok(json!({
            "permissions": [
                { "id": "5", "type": "group", "role": "writer", "emailAddress": "SHARED-BOTH@GoogleGroups.com" }
            ]
        })),
    );
    h.mock.set_permissions_page(
        "drv_personal",
        "",
        MockHttpResp::ok(json!({
            "permissions": [
                { "id": "6", "type": "group", "role": "reader", "emailAddress": "personal-skip@googlegroups.com" }
            ]
        })),
    );

    let listed = h
        .sa_provision
        .list_free_groups_for_account(Some("admin"))
        .await
        .unwrap();

    // Group present on 2 drives sorts first, followed by 1-drive group, then local history.
    assert_eq!(listed[0]["email"], "shared-both@googlegroups.com");
    assert_eq!(listed[0]["source"], "drive_permissions");
    assert_eq!(listed[0]["drive_names"].as_array().unwrap().len(), 2);

    assert_eq!(listed[1]["email"], "only-a@googlegroups.com");
    assert_eq!(listed[1]["source"], "drive_permissions");
    assert_eq!(listed[1]["drive_names"], json!(["DriveA"]));

    assert!(listed
        .iter()
        .all(|item| item["email"] != "personal-skip@googlegroups.com"));
    assert!(listed
        .iter()
        .all(|item| item["email"] != "not-a-group@googlegroups.com"));
    assert!(listed.iter().any(
        |item| item["email"] == "hist-34@googlegroups.com" && item["source"] == "local_history"
    ));
}

#[tokio::test]
async fn test_sa_provision_check_drives_admin_meta_member_counts_and_errors() {
    let h = SaTestHarness::new().await;
    h.seed_account("admin", "admin@gmail.com", false, "").await;
    h.seed_drive("drv_ok", "HealthyDrive", "admin", "", "", true)
        .await;
    h.seed_drive("drv_err", "ForbiddenDrive", "admin", "", "", true)
        .await;
    h.seed_drive("root", "MyDrive", "admin", "", "", false)
        .await;

    h.mock.set_drive_meta(
        "drv_ok",
        MockHttpResp::ok(json!({
            "id": "drv_ok",
            "capabilities": { "canManageMembers": true },
            "restrictions": { "domainUsersOnly": true }
        })),
    );
    h.mock.set_permissions_page(
        "drv_ok",
        "",
        MockHttpResp::ok(json!({
            "permissions": [
                { "id": "p1", "type": "user", "role": "organizer", "emailAddress": "admin@gmail.com" },
                { "id": "p2", "type": "group", "role": "reader", "emailAddress": "grp@googlegroups.com" },
                { "id": "p3", "type": "user", "role": "reader", "emailAddress": "sa-01@proj.iam.gserviceaccount.com" },
                { "id": "p4", "type": "user", "role": "reader", "emailAddress": "sa-02@proj.iam.gserviceaccount.com" }
            ]
        })),
    );
    h.mock.set_drive_meta(
        "drv_err",
        MockHttpResp::err(
            StatusCode::FORBIDDEN,
            json!({ "error": { "code": 403, "message": "Insufficient permissions" } }),
        ),
    );

    // Missing admin account returns Err.
    assert!(h
        .sa_provision
        .check_drives_for_sa_provision("missing", &[], &[])
        .await
        .is_err());

    // Empty drive_ids inspects all team drives (excluding "root").
    let items = h
        .sa_provision
        .check_drives_for_sa_provision(
            "admin",
            &[],
            &[
                "SA-01@proj.iam.gserviceaccount.com".to_string(),
                "sa-99@proj.iam.gserviceaccount.com".to_string(),
            ],
        )
        .await
        .unwrap();

    assert_eq!(items.len(), 2);
    let ok_item = items.iter().find(|i| i.drive_id == "drv_ok").unwrap();
    assert!(ok_item.can_manage_members);
    assert!(ok_item.domain_users_only);
    assert_eq!(ok_item.total_members, 4);
    assert_eq!(ok_item.group_members, 1);
    assert_eq!(ok_item.direct_sa_members, 2);
    assert_eq!(ok_item.remaining_slots, 596);
    assert_eq!(ok_item.already_present_count, 1);
    assert!(ok_item.error.is_empty());

    let err_item = items.iter().find(|i| i.drive_id == "drv_err").unwrap();
    assert!(!err_item.can_manage_members);
    assert!(
        err_item.error.contains("检测管理权限失败"),
        "unexpected error field: {}",
        err_item.error
    );
}

#[tokio::test]
async fn test_sa_provision_revoke_permissions_validation_dry_run_and_live_http() {
    let h = SaTestHarness::new().await;
    h.seed_account("admin", "admin@gmail.com", false, "").await;
    h.seed_account(
        "sa_1",
        "sa-1@demo-proj.iam.gserviceaccount.com",
        true,
        "demo-proj",
    )
    .await;
    h.seed_account(
        "sa_2",
        "sa-2@demo-proj.iam.gserviceaccount.com",
        true,
        "demo-proj",
    )
    .await;
    h.seed_pool("pool_rev", "RevokePool", vec!["admin", "sa_1", "sa_2"])
        .await;
    h.seed_drive("drv_rev", "RevokeDrive", "admin", "", "pool_rev", true)
        .await;

    // Validation errors: missing admin, empty drive_ids, only OAuth target (never targets personal Gmail).
    assert!(h
        .sa_provision
        .revoke_sa_drive_permissions(&SaProvisionRevokeReq {
            drive_admin_account_id: "missing".into(),
            drive_ids: vec!["drv_rev".into()],
            pool_id: "pool_rev".into(),
            account_ids: vec![],
            group_email: String::new(),
            dry_run: true,
        })
        .await
        .is_err());

    assert!(h
        .sa_provision
        .revoke_sa_drive_permissions(&SaProvisionRevokeReq {
            drive_admin_account_id: "admin".into(),
            drive_ids: vec![],
            pool_id: "pool_rev".into(),
            account_ids: vec![],
            group_email: String::new(),
            dry_run: true,
        })
        .await
        .is_err());

    assert!(h
        .sa_provision
        .revoke_sa_drive_permissions(&SaProvisionRevokeReq {
            drive_admin_account_id: "admin".into(),
            drive_ids: vec!["drv_rev".into()],
            pool_id: String::new(),
            account_ids: vec!["admin".into()],
            group_email: String::new(),
            dry_run: true,
        })
        .await
        .is_err());

    // Configure drive permissions: personal owner + sa_1 + sa_2 + group.
    h.mock.set_permissions_page(
        "drv_rev",
        "",
        MockHttpResp::ok(json!({
            "permissions": [
                { "id": "p_owner", "type": "user", "role": "organizer", "emailAddress": "admin@gmail.com" },
                { "id": "p_sa1", "type": "user", "role": "reader", "emailAddress": "sa-1@demo-proj.iam.gserviceaccount.com" },
                { "id": "p_sa2", "type": "user", "role": "reader", "emailAddress": "sa-2@demo-proj.iam.gserviceaccount.com" },
                { "id": "p_grp", "type": "group", "role": "reader", "emailAddress": "grp@googlegroups.com" }
            ]
        })),
    );
    // Simulate partial failure on p_sa2 DELETE (HTTP 403 non-retryable).
    h.mock.set_delete_permission(
        "drv_rev",
        "p_sa2",
        MockHttpResp::err(
            StatusCode::FORBIDDEN,
            json!({ "error": { "code": 403, "message": "Cannot delete" } }),
        ),
    );

    // Dry-run matches sa_1, sa_2, and group (NEVER owner), sending 0 DELETEs.
    let dry_rep = h
        .sa_provision
        .revoke_sa_drive_permissions(&SaProvisionRevokeReq {
            drive_admin_account_id: "admin".into(),
            drive_ids: vec!["drv_rev".into()],
            pool_id: "pool_rev".into(),
            account_ids: vec![],
            group_email: "grp@googlegroups.com".into(),
            dry_run: true,
        })
        .await
        .unwrap();
    assert!(dry_rep.dry_run);
    assert_eq!(dry_rep.matched, 3);
    assert_eq!(dry_rep.revoked, 0);
    assert!(dry_rep.items.iter().all(|i| i.email != "admin@gmail.com"));
    assert!(h.mock.calls().iter().all(|c| c.method != "DELETE"));

    // Live revoke executes DELETE for sa_1 & sa_2 (only pool SAs), records partial error on sa_2.
    h.mock.clear_calls();
    let live_rep = h
        .sa_provision
        .revoke_sa_drive_permissions(&SaProvisionRevokeReq {
            drive_admin_account_id: "admin".into(),
            drive_ids: vec!["drv_rev".into()],
            pool_id: "pool_rev".into(),
            account_ids: vec![],
            group_email: String::new(),
            dry_run: false,
        })
        .await
        .unwrap();
    assert!(!live_rep.dry_run);
    assert_eq!(live_rep.matched, 2);
    assert_eq!(live_rep.revoked, 1);
    assert_eq!(live_rep.errors.len(), 1);

    let delete_paths: Vec<String> = h
        .mock
        .calls()
        .into_iter()
        .filter(|c| c.method == "DELETE")
        .map(|c| c.path)
        .collect();
    assert_eq!(
        delete_paths,
        vec![
            "/drive/v3/files/drv_rev/permissions/p_sa1",
            "/drive/v3/files/drv_rev/permissions/p_sa2",
        ]
    );
}

#[tokio::test]
async fn test_sa_provision_direct_sa_and_free_group_flows_with_mock_http() {
    let h = SaTestHarness::new().await;
    h.seed_account("admin", "admin@gmail.com", false, "").await;
    h.seed_account(
        "sa_existing",
        "sa-existing@proj.iam.gserviceaccount.com",
        true,
        "proj",
    )
    .await;
    h.seed_account(
        "sa_upgrade",
        "sa-upgrade@proj.iam.gserviceaccount.com",
        true,
        "proj",
    )
    .await;
    h.seed_account(
        "sa_new",
        "sa-new@proj.iam.gserviceaccount.com",
        true,
        "proj",
    )
    .await;
    h.seed_drive("drv_no_mgr", "NoMgrDrive", "admin", "", "", true)
        .await;
    h.seed_drive("drv_full", "FullDrive", "admin", "", "", true)
        .await;
    h.seed_drive("drv_ok", "OkDrive", "admin", "", "", true)
        .await;

    // 1. Validation: direct_sa requires drives, target SAs, and admin account.
    let mut bad_direct = blank_provision_req("direct_sa");
    assert!(h.sa_provision.run_sa_provision(&bad_direct).await.is_err());
    bad_direct.drive_ids = vec!["drv_ok".into()];
    assert!(h.sa_provision.run_sa_provision(&bad_direct).await.is_err());
    bad_direct.account_ids = vec!["sa_new".into()];
    assert!(h.sa_provision.run_sa_provision(&bad_direct).await.is_err());

    // 2. free_group mode without drive_admin_account_id completes locally & records history.
    let mut fg_req = blank_provision_req("free_group");
    fg_req.account_ids = vec!["sa_new".into()];
    fg_req.group_email = "My-Free-SA@GoogleGroups.com".into();
    let fg_rep = h.sa_provision.run_sa_provision(&fg_req).await.unwrap();
    assert_eq!(fg_rep.auth_mode, "free_group");
    assert_eq!(
        fg_rep.target_sa_emails,
        vec!["sa-new@proj.iam.gserviceaccount.com".to_string()]
    );
    assert!(fg_rep.steps.iter().any(|s| s.stage == "free_group_copy"));
    assert!(fg_rep.steps.iter().any(|s| s.stage == "drive_grant_manual"));
    assert_eq!(
        h.sa_provision.list_free_group_history().await.unwrap(),
        vec!["my-free-sa@googlegroups.com".to_string()]
    );

    // 3. direct_sa across 3 drives:
    //    - drv_no_mgr: canManageMembers=false -> skipped with drive_check error
    //    - drv_full: 595 existing members + 1 new > 595 cap -> skipped with headroom error
    //    - drv_ok: sa_existing (same role -> skip), sa_upgrade (reader -> fileOrganizer update), sa_new (create)
    h.mock.set_drive_meta(
        "drv_no_mgr",
        MockHttpResp::ok(json!({
            "id": "drv_no_mgr",
            "capabilities": { "canManageMembers": false }
        })),
    );
    h.mock.set_drive_meta(
        "drv_full",
        MockHttpResp::ok(json!({
            "id": "drv_full",
            "capabilities": { "canManageMembers": true }
        })),
    );
    let full_perms: Vec<Value> = (0..595)
        .map(|i| {
            json!({
                "id": format!("pf_{}", i),
                "type": "user",
                "role": "reader",
                "emailAddress": format!("u{}@example.com", i)
            })
        })
        .collect();
    h.mock.set_permissions_page(
        "drv_full",
        "",
        MockHttpResp::ok(json!({ "permissions": full_perms })),
    );

    h.mock.set_drive_meta(
        "drv_ok",
        MockHttpResp::ok(json!({
            "id": "drv_ok",
            "capabilities": {
                "canManageMembers": true,
                "canListChildren": true,
                "canAddChildren": true,
                "canTrashChildren": true
            }
        })),
    );
    h.mock.set_permissions_page(
        "drv_ok",
        "",
        MockHttpResp::ok(json!({
            "permissions": [
                { "id": "p_ex", "type": "user", "role": "fileOrganizer", "emailAddress": "sa-existing@proj.iam.gserviceaccount.com" },
                { "id": "p_up", "type": "user", "role": "reader", "emailAddress": "sa-upgrade@proj.iam.gserviceaccount.com" }
            ]
        })),
    );
    h.mock
        .set_create_permission("drv_ok", MockHttpResp::ok(json!({ "id": "p_new" })));
    h.mock
        .set_update_permission("drv_ok", "p_up", MockHttpResp::ok(json!({ "id": "p_up" })));

    let mut direct_req = blank_provision_req("direct_sa");
    direct_req.drive_admin_account_id = "admin".into();
    direct_req.drive_ids = vec!["drv_no_mgr".into(), "drv_full".into(), "drv_ok".into()];
    direct_req.account_ids = vec!["sa_existing".into(), "sa_upgrade".into(), "sa_new".into()];
    direct_req.drive_role = "content_manager".into(); // normalizes to "fileOrganizer"

    let rep = h.sa_provision.run_sa_provision(&direct_req).await.unwrap();
    assert!(!rep.cancelled);
    assert_eq!(rep.drive_perms_skipped, 1);
    assert_eq!(rep.drive_perms_updated, 1);
    assert_eq!(rep.drive_perms_created, 1);
    assert!(rep.steps.iter().any(|s| s.stage == "drive_check" && !s.ok));
    assert!(rep.steps.iter().any(|s| s.stage == "headroom" && !s.ok));
    assert!(rep.steps.iter().any(|s| s.stage == "role_probe" && s.ok));

    let calls = h.mock.calls();
    let post_call = calls
        .iter()
        .find(|c| c.method == "POST" && c.path == "/drive/v3/files/drv_ok/permissions")
        .expect("expected POST create permission");
    assert_eq!(
        post_call.body.as_ref().unwrap()["emailAddress"],
        "sa-new@proj.iam.gserviceaccount.com"
    );
    assert_eq!(post_call.body.as_ref().unwrap()["role"], "fileOrganizer");

    let patch_call = calls
        .iter()
        .find(|c| c.method == "PATCH" && c.path == "/drive/v3/files/drv_ok/permissions/p_up")
        .expect("expected PATCH update permission");
    assert_eq!(patch_call.body.as_ref().unwrap()["role"], "fileOrganizer");
}

#[tokio::test]
async fn test_sa_cleanup_stage_validation_individual_mode_and_live_pool_cleanup() {
    let h = SaTestHarness::new().await;
    h.seed_account("admin", "admin@gmail.com", false, "").await;
    h.seed_account(
        "sa_excl",
        "sa-excl@demo.iam.gserviceaccount.com",
        true,
        "demo",
    )
    .await;
    h.seed_account(
        "sa_shared",
        "sa-shared@demo.iam.gserviceaccount.com",
        true,
        "demo",
    )
    .await;
    h.seed_account(
        "sa_indiv",
        "sa-indiv@demo.iam.gserviceaccount.com",
        true,
        "demo",
    )
    .await;
    h.seed_pool("pool_a", "PoolA", vec!["admin", "sa_excl", "sa_shared"])
        .await;
    h.seed_pool("pool_b", "PoolB", vec!["sa_shared", "sa_indiv"])
        .await;
    h.seed_drive("drv_c", "CleanupDrive", "admin", "", "pool_a", true)
        .await;

    // Stage-specific validation checks.
    let mut bad_s1 = blank_cleanup_req();
    bad_s1.revoke_drive_permissions = true;
    assert!(h.sa_provision.run_sa_cleanup(&bad_s1).await.is_err());

    let mut bad_s2 = blank_cleanup_req();
    bad_s2.remove_from_org_group = true;
    assert!(h.sa_provision.run_sa_cleanup(&bad_s2).await.is_err());

    let mut bad_s3 = blank_cleanup_req();
    bad_s3.delete_gcp_sas = true;
    assert!(h.sa_provision.run_sa_cleanup(&bad_s3).await.is_err());

    // Configure Drive permissions for Stage 1 cleanup tests.
    h.mock.set_permissions_page(
        "drv_c",
        "",
        MockHttpResp::ok(json!({
            "permissions": [
                { "id": "p_owner", "type": "user", "role": "organizer", "emailAddress": "admin@gmail.com" },
                { "id": "p_indiv", "type": "user", "role": "reader", "emailAddress": "sa-indiv@demo.iam.gserviceaccount.com" },
                { "id": "p_excl", "type": "user", "role": "reader", "emailAddress": "sa-excl@demo.iam.gserviceaccount.com" },
                { "id": "p_grp", "type": "group", "role": "reader", "emailAddress": "shared-free@googlegroups.com" }
            ]
        })),
    );

    // Individual SA mode (no pool_id): Stage 1 must NOT revoke the shared group email,
    // Stage 2 emits free-group notice, and Stage 4 deletes sa_indiv while ignoring delete_pool.
    let mut indiv_req = blank_cleanup_req();
    indiv_req.dry_run = false;
    indiv_req.account_ids = vec!["sa_indiv".into()];
    indiv_req.revoke_drive_permissions = true;
    indiv_req.drive_admin_account_id = "admin".into();
    indiv_req.drive_ids = vec!["drv_c".into()];
    indiv_req.group_email = "shared-free@googlegroups.com".into();
    indiv_req.remove_from_org_group = true;
    indiv_req.delete_org_group = true;
    indiv_req.delete_local_sas = true;
    indiv_req.delete_pool = true;

    let indiv_rep = h.sa_provision.run_sa_cleanup(&indiv_req).await.unwrap();
    assert!(indiv_rep.is_free_google_group);
    assert_eq!(indiv_rep.drive_matched, 1);
    assert_eq!(indiv_rep.drive_revoked, 1);
    assert_eq!(indiv_rep.drive_items[0].permission_id, "p_indiv");
    assert_eq!(indiv_rep.local_sas_deleted, 1);
    assert!(!indiv_rep.pool_deleted);
    assert!(h.db.get_account("sa_indiv").await.unwrap().is_none());
    assert_eq!(
        h.db.get_pool("pool_b").await.unwrap().unwrap().account_ids,
        vec!["sa_shared".to_string()]
    );

    // Live pool cleanup (Stage 1 + Stage 4): revokes sa_excl + group, deletes ONLY sa_excl + pool_a,
    // preserves admin and sa_shared, and unbinds drv_c.
    h.mock.clear_calls();
    let mut pool_req = blank_cleanup_req();
    pool_req.dry_run = false;
    pool_req.pool_id = "pool_a".into();
    pool_req.revoke_drive_permissions = true;
    pool_req.drive_admin_account_id = "admin".into();
    pool_req.drive_ids = vec!["drv_c".into()];
    pool_req.group_email = "shared-free@googlegroups.com".into();
    pool_req.delete_local_sas = true;
    pool_req.delete_pool = true;

    let pool_rep = h.sa_provision.run_sa_cleanup(&pool_req).await.unwrap();
    assert_eq!(pool_rep.drive_matched, 2);
    assert_eq!(pool_rep.drive_revoked, 2);
    assert_eq!(pool_rep.local_sas_matched, 1);
    assert_eq!(pool_rep.local_sas_deleted, 1);
    assert!(pool_rep.pool_deleted);
    assert_eq!(pool_rep.unbound_drives, vec!["CleanupDrive".to_string()]);
    assert!(h.db.get_pool("pool_a").await.unwrap().is_none());
    assert!(h.db.get_account("sa_excl").await.unwrap().is_none());
    assert!(h.db.get_account("sa_shared").await.unwrap().is_some());
    assert!(h.db.get_account("admin").await.unwrap().is_some());
    assert_eq!(h.db.get_drive("drv_c").await.unwrap().unwrap().pool_id, "");
}

#[tokio::test]
async fn test_sa_provision_gcp_projects_and_org_groups_account_validation() {
    let h = SaTestHarness::new().await;
    h.seed_account(
        "sa_not_oauth",
        "sa@demo.iam.gserviceaccount.com",
        true,
        "demo",
    )
    .await;

    // Missing account rejected.
    assert!(h
        .sa_provision
        .list_gcp_projects_with_stats("missing", None)
        .await
        .is_err());

    // Service Account rejected as GCP project provisioning account.
    let err = h
        .sa_provision
        .list_gcp_projects_with_stats("sa_not_oauth", None)
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("人类 OAuth 账号"),
        "unexpected error: {}",
        err
    );

    // Missing org group admin account rejected.
    assert!(h
        .sa_provision
        .list_org_groups_for_account("missing")
        .await
        .is_err());
}
