#![allow(dead_code)]

use axum::{
    body::{Body, Bytes},
    extract::{Path as AxumPath, Query, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, patch, post, put},
    Json, Router,
};
use chrono::Utc;
use md5::{Digest, Md5};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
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
    pub headers: Vec<(String, String)>,
}

impl MockResponse {
    pub fn ok(body: Value) -> Self {
        Self {
            status: StatusCode::OK,
            body,
            headers: Vec::new(),
        }
    }

    pub fn err(status: StatusCode, body: Value) -> Self {
        Self {
            status,
            body,
            headers: Vec::new(),
        }
    }

    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
}

#[derive(Debug, Clone)]
pub struct RecordedRequest {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub body: Option<Value>,
    pub raw_body: Option<String>,
}

#[derive(Clone)]
pub struct RequestGate {
    pub trigger_on_call: usize,
    pub arrived: Arc<Notify>,
    pub proceed: Arc<Notify>,
}

type StopHook =
    Arc<dyn Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> + Send + Sync>;

#[derive(Debug, Clone)]
struct ResumableSessionState {
    existing_id: Option<String>,
    file_name: String,
    parents: Value,
    total_size: usize,
    received: Vec<u8>,
}

#[derive(Default)]
struct MockStateInner {
    requests: Vec<RecordedRequest>,
    changes_queue: VecDeque<MockResponse>,
    files_queue: VecDeque<MockResponse>,
    file_by_id: HashMap<String, MockResponse>,
    file_media_by_id: HashMap<String, (StatusCode, Vec<u8>)>,
    file_media_stream_by_id: HashMap<String, (StatusCode, usize, bool)>,
    file_media_mid_stream_error_by_id: HashMap<String, Vec<u8>>,
    uploaded_media_by_id: HashMap<String, Vec<u8>>,
    resumable_sessions: HashMap<String, ResumableSessionState>,
    resumable_session_seq: usize,
    non_empty_cloud_folders: HashSet<String>,
    files_faults: HashMap<String, MockResponse>,
    patch_faults: HashMap<String, MockResponse>,
    patch_queue: VecDeque<MockResponse>,
    upload_faults: HashMap<String, MockResponse>,
    upload_queue: VecDeque<MockResponse>,
    upload_parents: HashMap<String, String>,
    upload_id_seq: usize,
    start_page_token_queue: VecDeque<MockResponse>,
    watch_queue: VecDeque<MockResponse>,
    stop_queue: VecDeque<MockResponse>,
    default_start_page_token: String,
    files_call_count: usize,
    changes_call_count: usize,
    file_by_id_call_count: usize,
    watch_call_count: usize,
    patch_call_count: usize,
    upload_call_count: usize,
    files_gates: Vec<RequestGate>,
    changes_gates: Vec<RequestGate>,
    watch_gates: Vec<RequestGate>,
    file_by_id_gate: Option<RequestGate>,
    patch_gates: Vec<RequestGate>,
    upload_gates: Vec<RequestGate>,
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
            .route(
                "/drive/v3/files/:id",
                get(handle_file_by_id).patch(handle_patch_file),
            )
            .route("/upload/drive/v3/files", post(handle_upload_create))
            .route("/upload/drive/v3/files/:id", patch(handle_upload_update))
            .route("/upload/resumable/:session_id", put(handle_resumable_put))
            .route("/emby/Library/Media/Updated", post(handle_emby_updated))
            .route("/emby/System/Info", get(handle_emby_system_info))
            .route(
                "/emby/Library/VirtualFolders",
                get(handle_emby_virtual_folders),
            )
            .route("/emby/Items/Counts", get(handle_emby_item_counts))
            .route("/emby/Items", get(handle_emby_items))
            .route("/emby/Items/:id/Refresh", post(handle_emby_item_refresh))
            .route("/vfs/refresh", post(handle_rclone_refresh))
            .route("/probe/sign", get(handle_sign_probe))
            .route("/webhook/outbound", post(handle_outbound_webhook))
            .route("/token", post(handle_oauth_token))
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

    pub fn set_file_media(&self, file_id: &str, status: StatusCode, bytes: Vec<u8>) {
        self.state
            .lock()
            .file_media_by_id
            .insert(file_id.to_string(), (status, bytes));
    }

    pub fn set_file_media_stream(
        &self,
        file_id: &str,
        status: StatusCode,
        total_bytes: usize,
        omit_content_length: bool,
    ) {
        self.state.lock().file_media_stream_by_id.insert(
            file_id.to_string(),
            (status, total_bytes, omit_content_length),
        );
    }

    pub fn set_file_media_mid_stream_error(&self, file_id: &str, prefix_bytes: Vec<u8>) {
        self.state
            .lock()
            .file_media_mid_stream_error_by_id
            .insert(file_id.to_string(), prefix_bytes);
    }

    pub fn uploaded_media(&self, file_id: &str) -> Option<Vec<u8>> {
        self.state.lock().uploaded_media_by_id.get(file_id).cloned()
    }

    pub fn mark_cloud_folder_non_empty(&self, folder_id: &str) {
        self.state
            .lock()
            .non_empty_cloud_folders
            .insert(folder_id.to_string());
    }

    pub fn set_live_child_fault(&self, folder_id: &str, resp: MockResponse) {
        self.state
            .lock()
            .files_faults
            .insert(folder_id.to_string(), resp);
    }

    pub fn set_patch_fault(&self, file_id: &str, resp: MockResponse) {
        self.state
            .lock()
            .patch_faults
            .insert(file_id.to_string(), resp);
    }

    pub fn clear_patch_fault(&self, file_id: &str) {
        self.state.lock().patch_faults.remove(file_id);
    }

    pub fn push_patch_response(&self, resp: MockResponse) {
        self.state.lock().patch_queue.push_back(resp);
    }

    pub fn set_upload_fault(&self, key: &str, resp: MockResponse) {
        self.state
            .lock()
            .upload_faults
            .insert(key.to_string(), resp);
    }

    pub fn clear_upload_fault(&self, key: &str) {
        self.state.lock().upload_faults.remove(key);
    }

    pub fn push_upload_response(&self, resp: MockResponse) {
        self.state.lock().upload_queue.push_back(resp);
    }

    pub fn set_upload_parent(&self, file_id: &str, parent_id: &str) {
        self.state
            .lock()
            .upload_parents
            .insert(file_id.to_string(), parent_id.to_string());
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
        let mut s = self.state.lock();
        s.files_call_count = 0;
        s.files_gates = vec![RequestGate {
            trigger_on_call,
            arrived: arrived.clone(),
            proceed: proceed.clone(),
        }];
        (arrived, proceed)
    }

    pub fn add_files_gate(&self, trigger_on_call: usize) -> (Arc<Notify>, Arc<Notify>) {
        let arrived = Arc::new(Notify::new());
        let proceed = Arc::new(Notify::new());
        self.state.lock().files_gates.push(RequestGate {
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

    pub fn set_patch_gate(&self, trigger_on_call: usize) -> (Arc<Notify>, Arc<Notify>) {
        let arrived = Arc::new(Notify::new());
        let proceed = Arc::new(Notify::new());
        let mut s = self.state.lock();
        s.patch_call_count = 0;
        s.patch_gates = vec![RequestGate {
            trigger_on_call,
            arrived: arrived.clone(),
            proceed: proceed.clone(),
        }];
        (arrived, proceed)
    }

    pub fn add_patch_gate(&self, trigger_on_call: usize) -> (Arc<Notify>, Arc<Notify>) {
        let arrived = Arc::new(Notify::new());
        let proceed = Arc::new(Notify::new());
        self.state.lock().patch_gates.push(RequestGate {
            trigger_on_call,
            arrived: arrived.clone(),
            proceed: proceed.clone(),
        });
        (arrived, proceed)
    }

    pub fn set_upload_gate(&self, trigger_on_call: usize) -> (Arc<Notify>, Arc<Notify>) {
        let arrived = Arc::new(Notify::new());
        let proceed = Arc::new(Notify::new());
        let mut s = self.state.lock();
        s.upload_call_count = 0;
        s.upload_gates = vec![RequestGate {
            trigger_on_call,
            arrived: arrived.clone(),
            proceed: proceed.clone(),
        }];
        (arrived, proceed)
    }

    pub fn add_upload_gate(&self, trigger_on_call: usize) -> (Arc<Notify>, Arc<Notify>) {
        let arrived = Arc::new(Notify::new());
        let proceed = Arc::new(Notify::new());
        self.state.lock().upload_gates.push(RequestGate {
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

    pub fn patch_requests(&self) -> Vec<RecordedRequest> {
        self.state
            .lock()
            .requests
            .iter()
            .filter(|r| r.method == "PATCH" && r.path.starts_with("/drive/v3/files/"))
            .cloned()
            .collect()
    }

    pub fn upload_requests(&self) -> Vec<RecordedRequest> {
        self.state
            .lock()
            .requests
            .iter()
            .filter(|r| r.path.starts_with("/upload/drive/v3/files"))
            .cloned()
            .collect()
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
        raw_body: None,
    });
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn parse_multipart_related(body: &[u8]) -> (Option<Value>, Vec<u8>) {
    let Some(first_crlf) = find_subslice(body, b"\r\n") else {
        return (None, body.to_vec());
    };
    let delimiter = &body[..first_crlf];
    if !delimiter.starts_with(b"--") {
        return (None, body.to_vec());
    }
    let part_sep = [b"\r\n".as_slice(), delimiter].concat();
    let after_first = &body[first_crlf + 2..];
    let Some(second_delim_pos) = find_subslice(after_first, &part_sep) else {
        return (None, Vec::new());
    };
    let meta_part = &after_first[..second_delim_pos];
    let meta_json = find_subslice(meta_part, b"\r\n\r\n")
        .and_then(|pos| serde_json::from_slice::<Value>(&meta_part[pos + 4..]).ok());

    let rest = &after_first[second_delim_pos + part_sep.len()..];
    let rest = rest.strip_prefix(b"\r\n").unwrap_or(rest);
    let end_sep = [b"\r\n".as_slice(), delimiter, b"--"].concat();
    let content_part = match find_subslice(rest, &end_sep) {
        Some(pos) => &rest[..pos],
        None => rest,
    };
    let content_bytes = match find_subslice(content_part, b"\r\n\r\n") {
        Some(pos) => content_part[pos + 4..].to_vec(),
        None => Vec::new(),
    };
    (meta_json, content_bytes)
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
            raw_body: None,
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
    let q_str = query.get("q").cloned().unwrap_or_default();
    let gate = {
        let mut s = state.lock();
        s.files_call_count += 1;
        let call_num = s.files_call_count;
        s.requests.push(RecordedRequest {
            method: "GET".to_string(),
            path: "/drive/v3/files".to_string(),
            query,
            body: None,
            raw_body: None,
        });
        s.files_gates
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
        let fault = s.files_faults.iter().find_map(|(fid, r)| {
            q_str
                .contains(&format!("'{}' in parents", fid))
                .then(|| r.clone())
        });
        if let Some(f) = fault {
            f
        } else if let Some(queued) = s.files_queue.pop_front() {
            queued
        } else if s
            .non_empty_cloud_folders
            .iter()
            .any(|fid| q_str.contains(&format!("'{}' in parents", fid)))
        {
            MockResponse::ok(json!({ "files": [{ "id": "unsynced_live_child" }] }))
        } else {
            MockResponse::ok(json!({ "files": [] }))
        }
    };
    (resp.status, Json(resp.body))
}

async fn handle_file_by_id(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let path = format!("/drive/v3/files/{}", id);
    let is_media = query.get("alt").map(String::as_str) == Some("media");
    let gate = {
        let mut s = state.lock();
        s.file_by_id_call_count += 1;
        let call_num = s.file_by_id_call_count;
        s.requests.push(RecordedRequest {
            method: "GET".to_string(),
            path,
            query,
            body: None,
            raw_body: None,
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
    if is_media {
        if let Some(prefix_bytes) = state
            .lock()
            .file_media_mid_stream_error_by_id
            .get(&id)
            .cloned()
        {
            let stream = futures::stream::iter(vec![
                Ok::<Bytes, std::io::Error>(Bytes::from(prefix_bytes)),
                Err(std::io::Error::other("simulated upstream stream error")),
            ]);
            return Response::builder()
                .status(StatusCode::OK)
                .body(Body::from_stream(stream))
                .expect("build mid-stream error media response");
        }
        if let Some((status, total_bytes, omit_content_length)) =
            state.lock().file_media_stream_by_id.get(&id).copied()
        {
            const CHUNK: usize = 64 * 1024;
            let stream = futures::stream::unfold(total_bytes, |remaining| async move {
                if remaining == 0 {
                    return None;
                }
                let n = remaining.min(CHUNK);
                Some((
                    Ok::<Bytes, std::io::Error>(Bytes::from(vec![b'x'; n])),
                    remaining - n,
                ))
            });
            let mut builder = Response::builder().status(status);
            if !omit_content_length {
                builder = builder.header(header::CONTENT_LENGTH, total_bytes.to_string());
            }
            return builder
                .body(Body::from_stream(stream))
                .expect("build streamed media response");
        }
        if let Some((status, bytes)) = state.lock().file_media_by_id.get(&id).cloned() {
            return (status, bytes).into_response();
        }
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
    (resp.status, Json(resp.body)).into_response()
}

async fn handle_patch_file(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<HashMap<String, String>>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    let path = format!("/drive/v3/files/{}", id);
    let gate = {
        let mut s = state.lock();
        s.patch_call_count += 1;
        let call_num = s.patch_call_count;
        s.requests.push(RecordedRequest {
            method: "PATCH".to_string(),
            path,
            query,
            body: Some(body.clone()),
            raw_body: None,
        });
        s.patch_gates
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
        if let Some(fault) = s.patch_faults.get(&id).cloned() {
            fault
        } else if let Some(queued) = s.patch_queue.pop_front() {
            queued
        } else {
            MockResponse::ok(json!({ "id": id, "body": body }))
        }
    };
    (resp.status, Json(resp.body))
}

async fn handle_upload_create(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    handle_upload_common(state, Method::POST, None, query, headers, body).await
}

async fn handle_upload_update(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    handle_upload_common(state, Method::PATCH, Some(id), query, headers, body).await
}

async fn handle_upload_common(
    state: Arc<Mutex<MockStateInner>>,
    method: Method,
    existing_id: Option<String>,
    query: HashMap<String, String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let path = match &existing_id {
        Some(id) => format!("/upload/drive/v3/files/{}", id),
        None => "/upload/drive/v3/files".to_string(),
    };
    let is_resumable = query.get("uploadType").map(String::as_str) == Some("resumable");
    let raw_text = String::from_utf8_lossy(&body).to_string();
    let (meta_json, content_bytes) = if is_resumable {
        (serde_json::from_slice::<Value>(&body).ok(), Vec::new())
    } else {
        parse_multipart_related(&body)
    };
    let file_name = meta_json
        .as_ref()
        .and_then(|v| v.get("name"))
        .and_then(|v| v.as_str())
        .map(String::from);

    let gate = {
        let mut s = state.lock();
        s.upload_call_count += 1;
        let call_num = s.upload_call_count;
        s.requests.push(RecordedRequest {
            method: method.to_string(),
            path,
            query,
            body: meta_json.clone(),
            raw_body: Some(raw_text),
        });
        s.upload_gates
            .iter()
            .find(|g| g.trigger_on_call == call_num)
            .cloned()
    };

    if let Some(g) = gate {
        g.arrived.notify_one();
        g.proceed.notified().await;
    }

    if is_resumable {
        let total_size = headers
            .get("x-upload-content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        let mut s = state.lock();
        let fault = existing_id
            .as_deref()
            .and_then(|id| s.upload_faults.get(id).cloned())
            .or_else(|| {
                file_name
                    .as_deref()
                    .and_then(|name| s.upload_faults.get(name).cloned())
            });
        if let Some(f) = fault {
            return (f.status, Json(f.body)).into_response();
        }
        s.resumable_session_seq += 1;
        let session_id = format!("resumable_{}", s.resumable_session_seq);
        let name =
            file_name.unwrap_or_else(|| format!("resumable_{}.bin", s.resumable_session_seq));
        let parents = meta_json
            .as_ref()
            .and_then(|v| v.get("parents"))
            .cloned()
            .unwrap_or_else(|| json!(["root"]));
        s.resumable_sessions.insert(
            session_id.clone(),
            ResumableSessionState {
                existing_id,
                file_name: name,
                parents,
                total_size,
                received: Vec::with_capacity(total_size.min(64 * 1024)),
            },
        );
        let location = format!("/upload/resumable/{}", session_id);
        return (
            StatusCode::OK,
            [(header::LOCATION, location)],
            Json(json!({})),
        )
            .into_response();
    }

    let resp = {
        let mut s = state.lock();
        let fault = existing_id
            .as_deref()
            .and_then(|id| s.upload_faults.get(id).cloned())
            .or_else(|| {
                file_name
                    .as_deref()
                    .and_then(|name| s.upload_faults.get(name).cloned())
            });
        if let Some(f) = fault {
            f
        } else if let Some(queued) = s.upload_queue.pop_front() {
            queued
        } else {
            s.upload_id_seq += 1;
            let seq = s.upload_id_seq;
            let id = existing_id.unwrap_or_else(|| format!("uploaded_{}", seq));
            let name = file_name.unwrap_or_else(|| format!("file_{}.nfo", seq));
            let parents = meta_json
                .as_ref()
                .and_then(|v| v.get("parents"))
                .cloned()
                .unwrap_or_else(|| {
                    if let Some(pid) = s.upload_parents.get(&id) {
                        json!([pid])
                    } else {
                        json!(["root"])
                    }
                });
            let md5_hex = format!("{:x}", Md5::digest(&content_bytes));
            s.uploaded_media_by_id
                .insert(id.clone(), content_bytes.clone());
            s.file_media_by_id
                .insert(id.clone(), (StatusCode::OK, content_bytes.clone()));
            MockResponse::ok(json!({
                "id": id,
                "name": name,
                "parents": parents,
                "mimeType": "application/octet-stream",
                "size": content_bytes.len().to_string(),
                "md5Checksum": md5_hex,
                "modifiedTime": Utc::now().to_rfc3339()
            }))
        }
    };
    (resp.status, Json(resp.body)).into_response()
}

async fn handle_resumable_put(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    AxumPath(session_id): AxumPath<String>,
    Query(query): Query<HashMap<String, String>>,
    body: axum::body::Bytes,
) -> Response {
    let path = format!("/upload/resumable/{}", session_id);
    record_req(&state, Method::PUT, &path, query, None);

    let mut s = state.lock();
    let Some(mut sess) = s.resumable_sessions.remove(&session_id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": { "code": 404, "message": "Resumable session not found" } })),
        )
            .into_response();
    };
    sess.received.extend_from_slice(&body);
    if sess.total_size > 0 && sess.received.len() < sess.total_size {
        let last_byte = sess.received.len().saturating_sub(1);
        s.resumable_sessions.insert(session_id, sess);
        return (
            StatusCode::PERMANENT_REDIRECT,
            [(header::RANGE, format!("bytes=0-{}", last_byte))],
            "",
        )
            .into_response();
    }

    s.upload_id_seq += 1;
    let seq = s.upload_id_seq;
    let id = sess
        .existing_id
        .unwrap_or_else(|| format!("uploaded_{}", seq));
    let md5_hex = format!("{:x}", Md5::digest(&sess.received));
    let size = sess.received.len();
    s.uploaded_media_by_id
        .insert(id.clone(), sess.received.clone());
    s.file_media_by_id
        .insert(id.clone(), (StatusCode::OK, sess.received));
    let body_json = json!({
        "id": id,
        "name": sess.file_name,
        "parents": sess.parents,
        "mimeType": "application/octet-stream",
        "size": size.to_string(),
        "md5Checksum": md5_hex,
        "modifiedTime": Utc::now().to_rfc3339()
    });
    (StatusCode::OK, Json(body_json)).into_response()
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
            raw_body: None,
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
    let mut headers = HeaderMap::new();
    for (name, value) in resp.headers {
        if let (Ok(hname), Ok(hval)) = (
            axum::http::header::HeaderName::from_bytes(name.as_bytes()),
            axum::http::header::HeaderValue::from_str(&value),
        ) {
            headers.append(hname, hval);
        }
    }
    (resp.status, headers, Json(resp.body))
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

async fn handle_emby_system_info(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    Query(query): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    record_req(&state, Method::GET, "/emby/System/Info", query, None);
    (
        StatusCode::OK,
        Json(json!({
            "Id": "emby-srv-1",
            "ServerName": "MockEmby",
            "Version": "4.8.10.0"
        })),
    )
}

async fn handle_emby_virtual_folders(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    Query(query): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    record_req(
        &state,
        Method::GET,
        "/emby/Library/VirtualFolders",
        query,
        None,
    );
    (
        StatusCode::OK,
        Json(json!([
            { "Name": "Movies", "Locations": ["/media/movies"] }
        ])),
    )
}

async fn handle_emby_item_counts(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    Query(query): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    record_req(&state, Method::GET, "/emby/Items/Counts", query, None);
    (
        StatusCode::OK,
        Json(json!({
            "MovieCount": 12,
            "SeriesCount": 3,
            "EpisodeCount": 42
        })),
    )
}

async fn handle_emby_items(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    Query(query): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    record_req(&state, Method::GET, "/emby/Items", query, None);
    (
        StatusCode::OK,
        Json(json!({
            "Items": [
                {
                    "Id": "item-1",
                    "Name": "Demo Movie",
                    "Type": "Movie",
                    "ProductionYear": 2025,
                    "DateCreated": "2026-01-01T00:00:00Z"
                }
            ]
        })),
    )
}

async fn handle_emby_item_refresh(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let path = format!("/emby/Items/{}/Refresh", id);
    record_req(&state, Method::POST, &path, query, None);
    (StatusCode::NO_CONTENT, "")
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

async fn handle_oauth_token(
    State(state): State<Arc<Mutex<MockStateInner>>>,
    Query(query): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    record_req(&state, Method::POST, "/token", query, None);
    (
        StatusCode::OK,
        Json(json!({
            "access_token": "mock_refreshed_access_token",
            "expires_in": 3600,
            "token_type": "Bearer"
        })),
    )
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
            .with_disk_logging_disabled()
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

    pub fn fresh_coordinator(&self) -> SyncCoordinator {
        let dispatcher = IntegrationDispatcher::new().expect("create IntegrationDispatcher");
        let mut coord = SyncCoordinator::new(self.db.clone(), self.gdrive.clone(), dispatcher)
            .with_disk_logging_disabled()
            .with_internal_event_sink(strmflow::workflow_internal_event_sink());
        if !self.coord.allowed_local_roots.is_empty() {
            coord = coord.with_allowed_local_roots(self.coord.allowed_local_roots.clone());
        }
        coord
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
            max_meta_size_mb: 100,
            oversized_meta_approval_enabled: true,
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
