#![allow(dead_code)]

use axum::{
    extract::{Path as AxumPath, Query, State},
    http::{Method, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use chrono::Utc;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use strmflow::db::Database;
use strmflow::engine::SyncCoordinator;
use strmflow::gdrive::GoogleDriveHub;
use strmflow::integrations::IntegrationDispatcher;
use strmflow::models::{
    CloudLinkType, DriveRecord, GoogleAccount, GoogleAuthType, MetaConflictPolicy,
    MetaDownloadSource, MetaLocalOnlyPolicy, StrmMode, SyncTask,
};
use tempfile::TempDir;
use tokio::sync::Notify;

#[derive(Debug, Clone)]
pub struct MockResponse {
    pub status: StatusCode,
    pub body: Value,
}

impl MockResponse {
    pub fn ok(body: Value) -> Self {
        Self {
            status: StatusCode::OK,
            body,
        }
    }

    pub fn err(status: StatusCode, body: Value) -> Self {
        Self { status, body }
    }
}

#[derive(Debug, Clone)]
pub struct RecordedRequest {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub body: Option<Value>,
}

#[derive(Clone)]
pub struct RequestGate {
    pub trigger_on_call: usize,
    pub arrived: Arc<Notify>,
    pub proceed: Arc<Notify>,
}

type StopHook =
    Arc<dyn Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> + Send + Sync>;

#[derive(Default)]
struct MockStateInner {
    requests: Vec<RecordedRequest>,
    changes_queue: VecDeque<MockResponse>,
    files_queue: VecDeque<MockResponse>,
    file_by_id: HashMap<String, MockResponse>,
    start_page_token_queue: VecDeque<MockResponse>,
    watch_queue: VecDeque<MockResponse>,
    stop_queue: VecDeque<MockResponse>,
    default_start_page_token: String,
    files_call_count: usize,
    changes_call_count: usize,
    file_by_id_call_count: usize,
    watch_call_count: usize,
    files_gate: Option<RequestGate>,
    changes_gates: Vec<RequestGate>,
    watch_gates: Vec<RequestGate>,
    file_by_id_gate: Option<RequestGate>,
    sign_probe_status: Option<StatusCode>,
    on_stop_hook: Option<StopHook>,
}

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Clone)]
pub struct MockDriveServer {
    pub base_url: String,
    state: Arc<Mutex<MockStateInner>>,
    _server_handle: Arc<AbortOnDrop>,
}

impl MockDriveServer {
    pub async fn start() -> Self {
        let state = Arc::new(Mutex::new(MockStateInner {
            default_start_page_token: "tok_default".to_string(),
            ..Default::default()
        }));

        let app = Router::new()
            .route("/drive/v3/changes", get(handle_changes))
            .route("/drive/v3/changes/startPageToken", get(handle_start_token))
            .route("/drive/v3/changes/watch", post(handle_watch))
            .route("/drive/v3/channels/stop", post(handle_stop))
            .route("/drive/v3/files", get(handle_files))
            .route("/drive/v3/files/:id", get(handle_file_by_id))
            .route("/emby/Library/Media/Updated", post(handle_emby_updated))
            .route("/vfs/refresh", post(handle_rclone_refresh))
            .route("/probe/sign", get(handle_sign_probe))
            .route("/webhook/outbound", post(handle_outbound_webhook))
            .with_state(state.clone());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock server on 127.0.0.1:0");
        let addr = listener.local_addr().expect("mock server local_addr");
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        Self {
            base_url: format!("http://{}", addr),
            state,
            _server_handle: Arc::new(AbortOnDrop(handle)),
        }
    }

    pub fn set_default_start_page_token(&self, tok: &str) {
        self.state.lock().default_start_page_token = tok.to_string();
    }

    pub fn push_changes(&self, resp: MockResponse) {
        self.state.lock().changes_queue.push_back(resp);
    }

    pub fn push_files(&self, resp: MockResponse) {
        self.state.lock().files_queue.push_back(resp);
    }

    pub fn set_file_by_id(&self, file_id: &str, resp: MockResponse) {
        self.state
            .lock()
            .file_by_id
            .insert(file_id.to_string(), resp);
    }

    pub fn push_start_page_token(&self, resp: MockResponse) {
        self.state.lock().start_page_token_queue.push_back(resp);
    }

    pub fn push_watch(&self, resp: MockResponse) {
        self.state.lock().watch_queue.push_back(resp);
    }

    pub fn push_stop(&self, resp: MockResponse) {
        self.state.lock().stop_queue.push_back(resp);
    }

    pub fn set_files_gate(&self, trigger_on_call: usize) -> (Arc<Notify>, Arc<Notify>) {
        let arrived = Arc::new(Notify::new());
        let proceed = Arc::new(Notify::new());
        self.state.lock().files_gate = Some(RequestGate {
            trigger_on_call,
            arrived: arrived.clone(),
            proceed: proceed.clone(),
        });
        (arrived, proceed)
    }

    pub fn set_changes_gate(&self, trigger_on_call: usize) -> (Arc<Notify>, Arc<Notify>) {
        let arrived = Arc::new(Notify::new());
        let proceed = Arc::new(Notify::new());
        self.state.lock().changes_gates = vec![RequestGate {
            trigger_on_call,
            arrived: arrived.clone(),
            proceed: proceed.clone(),
        }];
        (arrived, proceed)
    }

    pub fn add_changes_gate(&self, trigger_on_call: usize) -> (Arc<Notify>, Arc<Notify>) {
        let arrived = Arc::new(Notify::new());
        let proceed = Arc::new(Notify::new());
        self.state.lock().changes_gates.push(RequestGate {
            trigger_on_call,
            arrived: arrived.clone(),
            proceed: proceed.clone(),
        });
        (arrived, proceed)
    }

    pub fn add_watch_gate(&self, trigger_on_call: usize) -> (Arc<Notify>, Arc<Notify>) {
        let arrived = Arc::new(Notify::new());
        let proceed = Arc::new(Notify::new());
        self.state.lock().watch_gates.push(RequestGate {
            trigger_on_call,
            arrived: arrived.clone(),
            proceed: proceed.clone(),
        });
        (arrived, proceed)
    }

    pub fn set_file_by_id_gate(&self, trigger_on_call: usize) -> (Arc<Notify>, Arc<Notify>) {
        let arrived = Arc::new(Notify::new());
        let proceed = Arc::new(Notify::new());
        let mut s = self.state.lock();
        s.file_by_id_call_count = 0;
        s.file_by_id_gate = Some(RequestGate {
            trigger_on_call,
            arrived: arrived.clone(),
            proceed: proceed.clone(),
        });
        (arrived, proceed)
    }

    pub fn set_sign_probe_status(&self, status: StatusCode) {
        self.state.lock().sign_probe_status = Some(status);
    }

    pub fn sign_probe_url(&self) -> String {
        format!("{}/probe/sign", self.base_url)
    }

    pub fn outbound_webhook_url(&self) -> String {
        format!("{}/webhook/outbound", self.base_url)
    }

    pub fn set_on_stop_hook<F, Fut>(&self, f: F)
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        self.state.lock().on_stop_hook = Some(Arc::new(move || Box::pin(f())));
    }

    pub fn recorded_requests(&self) -> Vec<RecordedRequest> {
        self.state.lock().requests.clone()
    }

    pub fn count_requests(&self, path: &str) -> usize {
        self.state
            .lock()
            .requests
            .iter()
            .filter(|r| r.path == path)
            .count()
    }

    pub fn clear_requests(&self) {
        self.state.lock().requests.clear();
    }
}

fn record_req(
    state: &Arc<Mutex<MockStateInner>>,
    method: Method,
    path: &str,
    query: HashMap<String, String>,
    body: Option<Value>,
) {
    state.lock().requests.push(RecordedRequest {
        method: method.to_string(),
        path: path.to_string(),
        query,
        body,
    });
}

async fn handle_changes(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    Query(query): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let gate = {
        let mut s = state.lock();
        s.changes_call_count += 1;
        let call_num = s.changes_call_count;
        s.requests.push(RecordedRequest {
            method: "GET".to_string(),
            path: "/drive/v3/changes".to_string(),
            query,
            body: None,
        });
        s.changes_gates
            .iter()
            .find(|g| g.trigger_on_call == call_num)
            .cloned()
    };

    if let Some(g) = gate {
        g.arrived.notify_one();
        g.proceed.notified().await;
    }

    let resp = {
        let mut s = state.lock();
        s.changes_queue.pop_front().unwrap_or_else(|| {
            MockResponse::ok(json!({
                "changes": [],
                "newStartPageToken": s.default_start_page_token
            }))
        })
    };
    (resp.status, Json(resp.body))
}

async fn handle_start_token(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    Query(query): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    record_req(
        &state,
        Method::GET,
        "/drive/v3/changes/startPageToken",
        query,
        None,
    );
    let resp = {
        let mut s = state.lock();
        s.start_page_token_queue.pop_front().unwrap_or_else(|| {
            MockResponse::ok(json!({
                "startPageToken": s.default_start_page_token
            }))
        })
    };
    (resp.status, Json(resp.body))
}

async fn handle_files(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    Query(query): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let gate = {
        let mut s = state.lock();
        s.files_call_count += 1;
        let call_num = s.files_call_count;
        s.requests.push(RecordedRequest {
            method: "GET".to_string(),
            path: "/drive/v3/files".to_string(),
            query,
            body: None,
        });
        s.files_gate
            .as_ref()
            .filter(|g| g.trigger_on_call == call_num)
            .cloned()
    };

    if let Some(g) = gate {
        g.arrived.notify_one();
        g.proceed.notified().await;
    }

    let resp = {
        let mut s = state.lock();
        s.files_queue
            .pop_front()
            .unwrap_or_else(|| MockResponse::ok(json!({ "files": [] })))
    };
    (resp.status, Json(resp.body))
}

async fn handle_file_by_id(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let path = format!("/drive/v3/files/{}", id);
    let gate = {
        let mut s = state.lock();
        s.file_by_id_call_count += 1;
        let call_num = s.file_by_id_call_count;
        s.requests.push(RecordedRequest {
            method: "GET".to_string(),
            path,
            query,
            body: None,
        });
        s.file_by_id_gate
            .as_ref()
            .filter(|g| g.trigger_on_call == call_num)
            .cloned()
    };
    if let Some(g) = gate {
        g.arrived.notify_one();
        g.proceed.notified().await;
    }
    let resp = {
        let s = state.lock();
        s.file_by_id.get(&id).cloned().unwrap_or_else(|| {
            MockResponse::err(
                StatusCode::NOT_FOUND,
                json!({ "error": { "code": 404, "message": "File not found" } }),
            )
        })
    };
    (resp.status, Json(resp.body))
}

async fn handle_watch(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    Query(query): Query<HashMap<String, String>>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    let gate = {
        let mut s = state.lock();
        s.watch_call_count += 1;
        let call_num = s.watch_call_count;
        s.requests.push(RecordedRequest {
            method: "POST".to_string(),
            path: "/drive/v3/changes/watch".to_string(),
            query,
            body: Some(body),
        });
        s.watch_gates
            .iter()
            .find(|g| g.trigger_on_call == call_num)
            .cloned()
    };
    if let Some(g) = gate {
        g.arrived.notify_one();
        g.proceed.notified().await;
    }
    let resp = {
        let mut s = state.lock();
        s.watch_queue.pop_front().unwrap_or_else(|| {
            let exp = (Utc::now().timestamp() + 6 * 86400) * 1000;
            MockResponse::ok(json!({
                "resourceId": "res_renewed_default",
                "expiration": exp.to_string(),
            }))
        })
    };
    (resp.status, Json(resp.body))
}

async fn handle_stop(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    Query(query): Query<HashMap<String, String>>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    record_req(
        &state,
        Method::POST,
        "/drive/v3/channels/stop",
        query,
        Some(body),
    );
    let hook = state.lock().on_stop_hook.clone();
    if let Some(f) = hook {
        f().await;
    }
    let resp = {
        let mut s = state.lock();
        s.stop_queue
            .pop_front()
            .unwrap_or_else(|| MockResponse::ok(json!({})))
    };
    (resp.status, Json(resp.body))
}

async fn handle_emby_updated(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    Query(query): Query<HashMap<String, String>>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    record_req(
        &state,
        Method::POST,
        "/emby/Library/Media/Updated",
        query,
        Some(body),
    );
    (StatusCode::NO_CONTENT, Json(json!({})))
}

async fn handle_rclone_refresh(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    Query(query): Query<HashMap<String, String>>,
    body: axum::body::Bytes,
) -> impl IntoResponse {
    let parsed: Option<Value> = serde_json::from_slice(&body).ok();
    record_req(&state, Method::POST, "/vfs/refresh", query, parsed);
    (StatusCode::OK, Json(json!({ "result": { "": "OK" } })))
}

async fn handle_sign_probe(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    Query(query): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    record_req(&state, Method::GET, "/probe/sign", query, None);
    let status = state.lock().sign_probe_status.unwrap_or(StatusCode::OK);
    (status, "")
}

async fn handle_outbound_webhook(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    Query(query): Query<HashMap<String, String>>,
    body: axum::body::Bytes,
) -> impl IntoResponse {
    let parsed: Option<Value> = serde_json::from_slice(&body).ok();
    record_req(&state, Method::POST, "/webhook/outbound", query, parsed);
    (StatusCode::OK, Json(json!({ "ok": true })))
}

pub struct TestHarness {
    pub db_path: PathBuf,
    pub strm_dir: PathBuf,
    pub db: Database,
    pub gdrive: GoogleDriveHub,
    pub coord: SyncCoordinator,
    pub mock: MockDriveServer,
    // Keep last so SQLite/coordinator handles drop before TempDir cleanup on Windows.
    pub temp_dir: TempDir,
}

impl TestHarness {
    pub async fn new() -> Self {
        Self::new_with_allowed_local_roots(Vec::new()).await
    }

    pub async fn new_with_allowed_local_roots(allowed_local_roots: Vec<PathBuf>) -> Self {
        let temp_dir = TempDir::new().expect("create temp_dir");
        let db_path = temp_dir.path().join("strmflow_test.db");
        let strm_dir = temp_dir.path().join("strm_out");
        std::fs::create_dir_all(&strm_dir).expect("create strm_out");

        let mock = MockDriveServer::start().await;
        let db = Database::open(&db_path).expect("open sqlite db");
        let gdrive = GoogleDriveHub::new_with_base_urls("", 100.0, &mock.base_url, &mock.base_url)
            .expect("create GoogleDriveHub");
        let dispatcher = IntegrationDispatcher::new().expect("create IntegrationDispatcher");
        let mut coord = SyncCoordinator::new(db.clone(), gdrive.clone(), dispatcher)
            .with_internal_event_sink(strmflow::workflow_internal_event_sink());
        if !allowed_local_roots.is_empty() {
            coord = coord.with_allowed_local_roots(allowed_local_roots);
        }

        Self {
            db_path,
            strm_dir,
            db,
            gdrive,
            coord,
            mock,
            temp_dir,
        }
    }

    pub fn allow_local_root(&mut self, root: PathBuf) {
        let mut roots = self.coord.allowed_local_roots.clone();
        roots.push(root);
        self.coord = self.coord.clone().with_allowed_local_roots(roots);
    }

    pub async fn seed_account(&self, id: &str) -> GoogleAccount {
        let acc = GoogleAccount {
            id: id.to_string(),
            name: format!("TestAcc-{}", id),
            email: format!("{}@example.com", id),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".to_string(),
            client_secret: "csec".to_string(),
            refresh_token: "rtok".to_string(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            qps_limit: Some(100.0),
            enabled: true,
            read_only_lock: true,
            oauth_scopes: String::new(),
            created_at: Utc::now(),
        };
        self.db.upsert_account(&acc).await.expect("upsert account");
        self.gdrive
            .seed_access_token(id, &format!("mock_access_token_{}", id));
        acc
    }

    pub async fn seed_drive(
        &self,
        drive_id: &str,
        account_id: &str,
        start_page_token: &str,
    ) -> DriveRecord {
        let drv = DriveRecord {
            drive_id: drive_id.to_string(),
            account_id: account_id.to_string(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "manual".to_string(),
            pull_concurrency: 1,
            pull_stream_cap: 1,
            pull_calibrated_at: None,
            drive_name: "MediaDrive".to_string(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: start_page_token.to_string(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        self.db.upsert_drive(&drv).await.expect("upsert drive");
        drv
    }

    pub async fn seed_task(&self, task_id: &str, drive_id: &str, monitor_path: &str) -> SyncTask {
        let task = SyncTask {
            id: task_id.to_string(),
            name: format!("Task-{}", task_id),
            enabled: true,
            drive_id: drive_id.to_string(),
            cloud_monitor_path: monitor_path.to_string(),
            cloud_monitor_folder_id: String::new(),
            local_mount_root: String::new(),
            strm_output_dir: self.strm_dir.to_string_lossy().to_string(),
            folder_mappings: Vec::new(),
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: true,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 1,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Cloud,
            cloud_link_type: CloudLinkType::Alist,
            cloud_base_url: "http://127.0.0.1:5244/d".to_string(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv,.mp4".to_string(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: false,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo,.srt".to_string(),
            conflict_policy: MetaConflictPolicy::CloudOverwrite,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: ".nfo".to_string(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: false,
            max_delete_count: 50,
            max_delete_ratio: 0.3,
            last_run_at: None,
            last_status: String::new(),
        };
        self.db.upsert_task(&task).await.expect("upsert task");
        task
    }
}

pub fn drive_folder_json(id: &str, parent_id: &str, name: &str) -> Value {
    json!({
        "id": id,
        "name": name,
        "parents": [parent_id],
        "mimeType": "application/vnd.google-apps.folder",
        "modifiedTime": "2026-01-01T00:00:00Z",
        "trashed": false
    })
}

pub fn drive_video_json(id: &str, parent_id: &str, name: &str, size: i64) -> Value {
    json!({
        "id": id,
        "name": name,
        "parents": [parent_id],
        "mimeType": "video/x-matroska",
        "size": size.to_string(),
        "md5Checksum": format!("md5_{}", id),
        "modifiedTime": "2026-01-01T00:00:00Z",
        "trashed": false
    })
}

pub fn test_sa_private_key_pem() -> &'static str {
    use rsa::pkcs8::EncodePrivateKey;
    use rsa::RsaPrivateKey;
    use std::sync::OnceLock;

    static TEST_RSA_PKCS8_PEM: OnceLock<String> = OnceLock::new();
    TEST_RSA_PKCS8_PEM
        .get_or_init(|| {
            let mut rng = rand::thread_rng();
            let pk = RsaPrivateKey::new(&mut rng, 2048).expect("generate 2048-bit test RSA key");
            pk.to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
                .expect("encode test RSA key as PKCS#8 PEM")
                .to_string()
        })
        .as_str()
}
