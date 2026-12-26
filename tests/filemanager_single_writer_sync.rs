use axum::{
    body::Bytes,
    extract::{Path as AxumPath, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, patch, post, put},
    Json, Router,
};
use chrono::Utc;
use md5::{Digest, Md5};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use strmflow::db::Database;
use strmflow::engine::SyncCoordinator;
use strmflow::filemanager::{
    delete_items, execute_batch_rename, list_directory, mkdir, rename_item, save_file_content,
    transfer_items, FmBatchRenameExecuteReq, FmBatchRenamePreviewRow, FmDeleteReq, FmListQuery,
    FmMkdirReq, FmRenameReq, FmSaveContentReq, FmTransferReq,
};
use strmflow::gdrive::GoogleDriveHub;
use strmflow::integrations::IntegrationDispatcher;
use strmflow::models::{
    CloudLinkType, CloudNode, DriveRecord, FileManagerRoot, GoogleAccount, GoogleAuthType,
    MetaConflictPolicy, MetaDownloadSource, MetaLocalOnlyPolicy, StrmMode, SyncTask,
};
use tempfile::TempDir;

#[derive(Debug, Clone)]
struct MockDriveFile {
    id: String,
    drive_id: String,
    parent_id: String,
    name: String,
    mime_type: String,
    size: i64,
    md5: String,
    trashed: bool,
    content: Vec<u8>,
}

impl MockDriveFile {
    fn to_drive_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "mimeType": self.mime_type,
            "parents": [self.parent_id],
            "size": self.size.to_string(),
            "md5Checksum": self.md5,
            "modifiedTime": "2026-01-01T00:00:00Z",
            "trashed": self.trashed,
            "driveId": self.drive_id
        })
    }

    fn to_change_json(&self) -> Value {
        json!({
            "fileId": self.id,
            "removed": false,
            "file": self.to_drive_json()
        })
    }
}

#[derive(Debug, Clone)]
struct ResumableUploadSession {
    drive_id: String,
    parent_id: String,
    name: String,
    received: Vec<u8>,
}

#[derive(Default)]
struct StatefulDriveInner {
    files: HashMap<String, MockDriveFile>,
    changes_by_drive: HashMap<String, Vec<Value>>,
    token_seq_by_drive: HashMap<String, usize>,
    lag_empty_changes_remaining: HashMap<String, usize>,
    changes_calls_by_drive: HashMap<String, usize>,
    sessions: HashMap<String, ResumableUploadSession>,
    id_seq: usize,
    base_url: String,
}

impl StatefulDriveInner {
    fn next_id(&mut self, prefix: &str) -> String {
        self.id_seq += 1;
        format!("{}_{}", prefix, self.id_seq)
    }

    fn record_change(&mut self, file: &MockDriveFile) {
        self.changes_by_drive
            .entry(file.drive_id.clone())
            .or_default()
            .push(file.to_change_json());
    }
}

#[derive(Clone)]
struct StatefulDriveMock {
    inner: Arc<Mutex<StatefulDriveInner>>,
}

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl StatefulDriveMock {
    async fn start() -> (Self, String, AbortOnDrop) {
        let mock = Self {
            inner: Arc::new(Mutex::new(StatefulDriveInner::default())),
        };
        let app = Router::new()
            .route("/drive/v3/changes", get(handle_changes))
            .route(
                "/drive/v3/files",
                get(handle_list_files).post(handle_create_file),
            )
            .route(
                "/drive/v3/files/:id",
                get(handle_get_file).patch(handle_patch_file),
            )
            .route("/drive/v3/files/:id/copy", post(handle_copy_file))
            .route("/upload/drive/v3/files", post(handle_resumable_init))
            .route("/upload/drive/v3/files/:id", patch(handle_upload_patch))
            .route("/upload/resumable/:sid", put(handle_resumable_put))
            .with_state(mock.clone());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{}", addr);
        mock.inner.lock().base_url = base_url.clone();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (mock, base_url, AbortOnDrop(handle))
    }

    fn seed_file(&self, file: MockDriveFile) {
        self.inner.lock().files.insert(file.id.clone(), file);
    }

    fn set_changes_lag(&self, drive_id: &str, empty_responses: usize) {
        self.inner
            .lock()
            .lag_empty_changes_remaining
            .insert(drive_id.to_string(), empty_responses);
    }

    fn changes_calls(&self, drive_id: &str) -> usize {
        self.inner
            .lock()
            .changes_calls_by_drive
            .get(drive_id)
            .copied()
            .unwrap_or(0)
    }
}

fn md5_hex(bytes: &[u8]) -> String {
    let mut h = Md5::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

async fn handle_changes(
    State(mock): State<StatefulDriveMock>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let drive_id = q
        .get("driveId")
        .cloned()
        .unwrap_or_else(|| "drv_main".to_string());
    let req_token = q.get("pageToken").cloned().unwrap_or_default();

    let mut st = mock.inner.lock();
    *st.changes_calls_by_drive
        .entry(drive_id.clone())
        .or_default() += 1;

    if let Some(rem) = st.lag_empty_changes_remaining.get_mut(&drive_id) {
        if *rem > 0 {
            *rem -= 1;
            return (
                StatusCode::OK,
                Json(json!({
                    "changes": [],
                    "newStartPageToken": req_token
                })),
            )
                .into_response();
        }
    }

    let changes = st.changes_by_drive.remove(&drive_id).unwrap_or_default();
    let new_token = if changes.is_empty() {
        req_token
    } else {
        let seq = st.token_seq_by_drive.entry(drive_id.clone()).or_insert(1);
        *seq += 1;
        format!("tok_{}_{}", drive_id, *seq)
    };
    (
        StatusCode::OK,
        Json(json!({
            "changes": changes,
            "newStartPageToken": new_token
        })),
    )
        .into_response()
}

async fn handle_list_files(
    State(mock): State<StatefulDriveMock>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let drive_id = q.get("driveId").cloned().unwrap_or_default();
    let query_str = q.get("q").cloned().unwrap_or_default();
    let parent_filter = query_str.split('\'').nth(1).map(str::to_string);

    let st = mock.inner.lock();
    let files: Vec<Value> = st
        .files
        .values()
        .filter(|f| {
            !f.trashed
                && (drive_id.is_empty() || f.drive_id == drive_id)
                && parent_filter
                    .as_deref()
                    .is_none_or(|pid| f.parent_id == pid)
        })
        .map(MockDriveFile::to_drive_json)
        .collect();
    (StatusCode::OK, Json(json!({ "files": files }))).into_response()
}

async fn handle_get_file(
    State(mock): State<StatefulDriveMock>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let st = mock.inner.lock();
    let Some(file) = st.files.get(&id) else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "not found" }))).into_response();
    };
    if q.get("alt").map(String::as_str) == Some("media") {
        return (StatusCode::OK, file.content.clone()).into_response();
    }
    (StatusCode::OK, Json(file.to_drive_json())).into_response()
}

async fn handle_create_file(
    State(mock): State<StatefulDriveMock>,
    Json(body): Json<Value>,
) -> Response {
    let mut st = mock.inner.lock();
    let name = body
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("NewFolder")
        .to_string();
    let parent_id = body
        .get("parents")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(Value::as_str)
        .unwrap_or("drv_main")
        .to_string();
    let drive_id = st
        .files
        .get(&parent_id)
        .map(|p| p.drive_id.clone())
        .unwrap_or_else(|| parent_id.clone());
    let mime_type = body
        .get("mimeType")
        .and_then(Value::as_str)
        .unwrap_or("application/vnd.google-apps.folder")
        .to_string();
    let id = st.next_id("created");
    let file = MockDriveFile {
        id: id.clone(),
        drive_id,
        parent_id,
        name,
        mime_type,
        size: 0,
        md5: String::new(),
        trashed: false,
        content: Vec::new(),
    };
    st.files.insert(id, file.clone());
    st.record_change(&file);
    (StatusCode::OK, Json(file.to_drive_json())).into_response()
}

async fn handle_patch_file(
    State(mock): State<StatefulDriveMock>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<HashMap<String, String>>,
    Json(body): Json<Value>,
) -> Response {
    let mut st = mock.inner.lock();
    let Some(mut file) = st.files.get(&id).cloned() else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "not found" }))).into_response();
    };
    if let Some(trashed) = body.get("trashed").and_then(Value::as_bool) {
        file.trashed = trashed;
    }
    if let Some(name) = body.get("name").and_then(Value::as_str) {
        file.name = name.to_string();
    }
    if let Some(add_parent) = q.get("addParents") {
        file.parent_id = add_parent.clone();
    }
    st.files.insert(id, file.clone());
    st.record_change(&file);
    (StatusCode::OK, Json(file.to_drive_json())).into_response()
}

async fn handle_copy_file(
    State(mock): State<StatefulDriveMock>,
    AxumPath(src_id): AxumPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let mut st = mock.inner.lock();
    let Some(src) = st.files.get(&src_id).cloned() else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "not found" }))).into_response();
    };
    let parent_id = body
        .get("parents")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(Value::as_str)
        .unwrap_or(&src.parent_id)
        .to_string();
    let drive_id = st
        .files
        .get(&parent_id)
        .map(|p| p.drive_id.clone())
        .unwrap_or_else(|| parent_id.clone());
    let name = body
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(&src.name)
        .to_string();
    let id = st.next_id("copied");
    let copied = MockDriveFile {
        id: id.clone(),
        drive_id,
        parent_id,
        name,
        mime_type: src.mime_type,
        size: src.size,
        md5: src.md5,
        trashed: false,
        content: src.content,
    };
    st.files.insert(id, copied.clone());
    st.record_change(&copied);
    (StatusCode::OK, Json(copied.to_drive_json())).into_response()
}

async fn handle_resumable_init(
    State(mock): State<StatefulDriveMock>,
    Json(body): Json<Value>,
) -> Response {
    let mut st = mock.inner.lock();
    let name = body
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("upload.mkv")
        .to_string();
    let parent_id = body
        .get("parents")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(Value::as_str)
        .unwrap_or("drv_main")
        .to_string();
    let drive_id = st
        .files
        .get(&parent_id)
        .map(|p| p.drive_id.clone())
        .unwrap_or_else(|| parent_id.clone());
    let sid = st.next_id("sess");
    let loc = format!("{}/upload/resumable/{}", st.base_url, sid);
    st.sessions.insert(
        sid,
        ResumableUploadSession {
            drive_id,
            parent_id,
            name,
            received: Vec::new(),
        },
    );
    (StatusCode::OK, [(header::LOCATION, loc)], "").into_response()
}

async fn handle_resumable_put(
    State(mock): State<StatefulDriveMock>,
    AxumPath(sid): AxumPath<String>,
    _headers: HeaderMap,
    body: Bytes,
) -> Response {
    let mut st = mock.inner.lock();
    let Some(mut sess) = st.sessions.remove(&sid) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "session missing" })),
        )
            .into_response();
    };
    sess.received.extend_from_slice(&body);
    let id = st.next_id("uploaded");
    let md5 = md5_hex(&sess.received);
    let size = sess.received.len() as i64;
    let file = MockDriveFile {
        id: id.clone(),
        drive_id: sess.drive_id,
        parent_id: sess.parent_id,
        name: sess.name,
        mime_type: "video/x-matroska".into(),
        size,
        md5,
        trashed: false,
        content: sess.received,
    };
    st.files.insert(id, file.clone());
    st.record_change(&file);
    (StatusCode::OK, Json(file.to_drive_json())).into_response()
}

async fn handle_upload_patch(
    State(mock): State<StatefulDriveMock>,
    AxumPath(id): AxumPath<String>,
    body: Bytes,
) -> Response {
    let mut st = mock.inner.lock();
    let Some(mut file) = st.files.get(&id).cloned() else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "not found" }))).into_response();
    };
    let raw = String::from_utf8_lossy(&body);
    let content_bytes = if let Some(first_boundary_end) = raw.find("\r\n") {
        let boundary = &raw[..first_boundary_end];
        raw.split(boundary)
            .nth(2)
            .and_then(|part| part.split_once("\r\n\r\n").map(|(_, payload)| payload))
            .map(|payload| payload.strip_suffix("\r\n").unwrap_or(payload))
            .unwrap_or("")
            .as_bytes()
            .to_vec()
    } else {
        body.to_vec()
    };
    file.md5 = md5_hex(&content_bytes);
    file.size = content_bytes.len() as i64;
    file.content = content_bytes;
    st.files.insert(id, file.clone());
    st.record_change(&file);
    (StatusCode::OK, Json(file.to_drive_json())).into_response()
}

struct TestEnv {
    coord: SyncCoordinator,
    db: Database,
    mock: StatefulDriveMock,
    local_root: PathBuf,
    strm_root: PathBuf,
    _srv: AbortOnDrop,
    _tmp: TempDir,
}

impl TestEnv {
    async fn new(drive_id: &str, drive_name: &str, start_page_token: &str) -> Self {
        let tmp = TempDir::new().unwrap();
        let data_dir = tmp.path().join("data");
        let local_root = tmp.path().join("local_uploads");
        let strm_root = tmp.path().join("strm_out");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&local_root).unwrap();
        std::fs::create_dir_all(&strm_root).unwrap();

        let db = Database::open(&data_dir.join("test.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "root-local".into(),
            name: "LocalUploads".into(),
            path: local_root.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.unwrap();

        let acc = GoogleAccount {
            id: "acc_rw".into(),
            name: "RW".into(),
            email: "rw@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(200.0),
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        };
        db.upsert_account(&acc).await.unwrap();

        let (mock, base_url, srv) = StatefulDriveMock::start().await;
        let gdrive = GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url).unwrap();
        gdrive.auth().seed_access_token(&acc.id, "tok_rw");
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let coord =
            SyncCoordinator::new(db.clone(), gdrive, dispatcher).with_disk_logging_disabled();

        let env = Self {
            coord,
            db,
            mock,
            local_root,
            strm_root,
            _srv: srv,
            _tmp: tmp,
        };
        env.add_drive_with_task(
            drive_id,
            drive_name,
            start_page_token,
            env.strm_root.clone(),
        )
        .await;
        env
    }

    async fn add_drive_with_task(
        &self,
        drive_id: &str,
        drive_name: &str,
        start_page_token: &str,
        strm_root: PathBuf,
    ) {
        std::fs::create_dir_all(&strm_root).unwrap();
        let drive = DriveRecord {
            drive_id: drive_id.into(),
            drive_name: drive_name.into(),
            account_id: "acc_rw".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            remark: String::new(),
            is_team_drive: true,
            start_page_token: start_page_token.into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            total_nodes: 0,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        };
        self.db.upsert_drive(&drive).await.unwrap();

        let task = SyncTask {
            id: format!("task_{}", drive_id),
            name: format!("Task {}", drive_name),
            enabled: true,
            drive_id: drive_id.into(),
            cloud_monitor_path: format!("/{}", drive_name),
            cloud_monitor_folder_id: drive_id.into(),
            local_mount_root: "/mnt/gdrive".into(),
            strm_output_dir: strm_root.to_string_lossy().to_string(),
            folder_mappings: Vec::new(),
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 2,
            meta_download_cap: 0,
            meta_upload_streams: 2,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Local,
            cloud_link_type: CloudLinkType::Alist,
            cloud_base_url: String::new(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv;.mp4".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: false,
            force_overwrite_strm: false,
            download_missing_meta: true,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo;.srt".into(),
            max_meta_size_mb: 100,
            oversized_meta_approval_enabled: true,
            conflict_policy: MetaConflictPolicy::CloudOverwrite,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: String::new(),
            enable_paired_orphan_gc: false,
            protect_subtitles_on_delete: false,
            clean_empty_folders: false,
            direct_folder_delete_fastpath: false,
            circuit_breaker_enabled: false,
            max_delete_count: 1000,
            max_delete_ratio: 1.0,
            last_run_at: None,
            last_status: String::new(),
        };
        self.db.upsert_task(&task).await.unwrap();
    }

    async fn seed_nodes(&self, drive_id: &str, nodes: Vec<MockDriveFile>) {
        let drive = self.db.get_drive(drive_id).await.unwrap().unwrap();
        let cloud_nodes: Vec<CloudNode> = nodes
            .iter()
            .map(|f| {
                self.mock.seed_file(f.clone());
                CloudNode {
                    id: f.id.clone(),
                    drive_id: f.drive_id.clone(),
                    parent_id: f.parent_id.clone(),
                    name: f.name.clone(),
                    mime_type: f.mime_type.clone(),
                    is_dir: f.mime_type == "application/vnd.google-apps.folder",
                    size: f.size,
                    md5_checksum: f.md5.clone(),
                    modified_time: 1,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                }
            })
            .collect();
        self.db
            .replace_drive_tree(&drive, &cloud_nodes)
            .await
            .unwrap();
    }
}

fn dir_node(id: &str, drive_id: &str, parent_id: &str, name: &str) -> MockDriveFile {
    MockDriveFile {
        id: id.into(),
        drive_id: drive_id.into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: "application/vnd.google-apps.folder".into(),
        size: 0,
        md5: String::new(),
        trashed: false,
        content: Vec::new(),
    }
}

fn video_node(id: &str, drive_id: &str, parent_id: &str, name: &str) -> MockDriveFile {
    MockDriveFile {
        id: id.into(),
        drive_id: drive_id.into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: "video/x-matroska".into(),
        size: 2048,
        md5: md5_hex(name.as_bytes()),
        trashed: false,
        content: Vec::new(),
    }
}

fn meta_node(
    id: &str,
    drive_id: &str,
    parent_id: &str,
    name: &str,
    content: &[u8],
) -> MockDriveFile {
    MockDriveFile {
        id: id.into(),
        drive_id: drive_id.into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: "text/xml".into(),
        size: content.len() as i64,
        md5: md5_hex(content),
        trashed: false,
        content: content.to_vec(),
    }
}

#[tokio::test]
async fn test_tokenized_delete_reconciles_strm_gd_nodes_and_token() {
    let env = TestEnv::new("drv_del", "DelDrive", "tok_init").await;
    env.seed_nodes(
        "drv_del",
        vec![
            dir_node("dir_movies", "drv_del", "drv_del", "Movies"),
            video_node("vid_1", "drv_del", "dir_movies", "Film.mkv"),
        ],
    )
    .await;

    let strm_path = env.strm_root.join("Movies").join("Film.strm");
    std::fs::create_dir_all(strm_path.parent().unwrap()).unwrap();
    std::fs::write(&strm_path, "/mnt/gdrive/Movies/Film.mkv").unwrap();

    let res = delete_items(
        &env.coord,
        &FmDeleteReq {
            medium: "gdrive".into(),
            drive_id: "drv_del".into(),
            item_ids: vec!["vid_1".into()],
        },
    )
    .await
    .unwrap();

    assert_eq!(res.succeeded, 1);
    assert!(res.errors.is_empty(), "unexpected errors: {:?}", res.errors);
    assert!(
        !strm_path.exists(),
        "local .strm must be deleted by incremental catchup"
    );
    assert!(
        env.db.get_node("vid_1").await.unwrap().is_none(),
        "gd_nodes row must be removed by incremental catchup"
    );
    let drive = env.db.get_drive("drv_del").await.unwrap().unwrap();
    assert_ne!(
        drive.start_page_token, "tok_init",
        "start_page_token must advance after catchup"
    );
}

#[tokio::test]
async fn test_tokenized_same_drive_move_reconciles_strm_gd_nodes_and_token() {
    let env = TestEnv::new("drv_mv", "MoveDrive", "tok_init").await;
    env.seed_nodes(
        "drv_mv",
        vec![
            dir_node("dir_a", "drv_mv", "drv_mv", "Inbox"),
            dir_node("dir_b", "drv_mv", "drv_mv", "Archive"),
            video_node("vid_mv", "drv_mv", "dir_a", "Episode01.mkv"),
        ],
    )
    .await;

    let old_strm = env.strm_root.join("Inbox").join("Episode01.strm");
    let new_strm = env.strm_root.join("Archive").join("Episode01.strm");
    std::fs::create_dir_all(old_strm.parent().unwrap()).unwrap();
    std::fs::write(&old_strm, "/mnt/gdrive/Inbox/Episode01.mkv").unwrap();

    let res = transfer_items(
        &env.coord,
        &FmTransferReq {
            src_medium: "gdrive".into(),
            src_drive_id: "drv_mv".into(),
            item_ids: vec!["vid_mv".into()],
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv_mv".into(),
            dst_folder_id: "dir_b".into(),
            dst_path: String::new(),
            delete_source: false,
        },
        true,
    )
    .await
    .unwrap();

    assert_eq!(res.succeeded, 1);
    assert!(res.errors.is_empty(), "unexpected errors: {:?}", res.errors);
    assert!(!old_strm.exists(), "old .strm must be removed after move");
    assert!(new_strm.exists(), "new .strm must be created after move");
    let node = env.db.get_node("vid_mv").await.unwrap().unwrap();
    assert_eq!(node.parent_id, "dir_b");
    let drive = env.db.get_drive("drv_mv").await.unwrap().unwrap();
    assert_ne!(drive.start_page_token, "tok_init");
}

#[tokio::test]
async fn test_tokenized_cross_drive_move_reconciles_both_drives_and_strms() {
    let env = TestEnv::new("drv_src", "SrcDrive", "tok_src_init").await;
    let dst_strm_root = env._tmp.path().join("strm_dst");
    env.add_drive_with_task("drv_dst", "DstDrive", "tok_dst_init", dst_strm_root.clone())
        .await;

    env.seed_nodes(
        "drv_src",
        vec![
            dir_node("src_dir", "drv_src", "drv_src", "Shows"),
            video_node("src_vid", "drv_src", "src_dir", "Pilot.mkv"),
        ],
    )
    .await;
    env.seed_nodes(
        "drv_dst",
        vec![dir_node("dst_dir", "drv_dst", "drv_dst", "Shows")],
    )
    .await;

    let src_strm = env.strm_root.join("Shows").join("Pilot.strm");
    let dst_strm = dst_strm_root.join("Shows").join("Pilot.strm");
    std::fs::create_dir_all(src_strm.parent().unwrap()).unwrap();
    std::fs::write(&src_strm, "/mnt/gdrive/Shows/Pilot.mkv").unwrap();

    let res = transfer_items(
        &env.coord,
        &FmTransferReq {
            src_medium: "gdrive".into(),
            src_drive_id: "drv_src".into(),
            item_ids: vec!["src_vid".into()],
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv_dst".into(),
            dst_folder_id: "dst_dir".into(),
            dst_path: String::new(),
            delete_source: false,
        },
        true,
    )
    .await
    .unwrap();

    assert_eq!(res.succeeded, 1);
    assert!(res.errors.is_empty(), "unexpected errors: {:?}", res.errors);
    assert!(
        !src_strm.exists(),
        "source .strm must be deleted by source drive catchup"
    );
    assert!(
        dst_strm.exists(),
        "destination .strm must be created by destination drive catchup"
    );
    assert!(env.db.get_node("src_vid").await.unwrap().is_none());
    assert_ne!(
        env.db
            .get_drive("drv_src")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_src_init"
    );
    assert_ne!(
        env.db
            .get_drive("drv_dst")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_dst_init"
    );
}

#[tokio::test]
async fn test_tokenized_copy_file_and_folder_reconciles_strm_without_eager_writes() {
    let env = TestEnv::new("drv_cp", "CopyDrive", "tok_cp_init").await;
    env.seed_nodes(
        "drv_cp",
        vec![
            dir_node("src_pack", "drv_cp", "drv_cp", "Pack"),
            video_node("pack_ep1", "drv_cp", "src_pack", "Ep01.mkv"),
            video_node("top_vid", "drv_cp", "drv_cp", "Standalone.mkv"),
            dir_node("dst_box", "drv_cp", "drv_cp", "Copied"),
        ],
    )
    .await;

    // Verify no eager gd_nodes writes occur during copy by lagging changes.list for 1 call first.
    env.mock.set_changes_lag("drv_cp", 1);
    let res = transfer_items(
        &env.coord,
        &FmTransferReq {
            src_medium: "gdrive".into(),
            src_drive_id: "drv_cp".into(),
            item_ids: vec!["top_vid".into(), "src_pack".into()],
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv_cp".into(),
            dst_folder_id: "dst_box".into(),
            dst_path: String::new(),
            delete_source: false,
        },
        false,
    )
    .await
    .unwrap();

    assert_eq!(res.succeeded, 2);
    assert!(res.errors.is_empty(), "unexpected errors: {:?}", res.errors);
    let children_before_sync = env
        .db
        .run_blocking(|db| db.browse_children("drv_cp", "dst_box"))
        .await
        .unwrap();
    assert!(
        children_before_sync.is_empty(),
        "tokenized copy must not eagerly write copied files or folders into gd_nodes"
    );

    env.coord
        .run_drive_incremental_sync("drv_cp", "FileManagerTransfer", false)
        .await
        .unwrap();
    assert!(env
        .strm_root
        .join("Copied")
        .join("Standalone.strm")
        .exists());
    assert!(env
        .strm_root
        .join("Copied")
        .join("Pack")
        .join("Ep01.strm")
        .exists());
    let drive = env.db.get_drive("drv_cp").await.unwrap().unwrap();
    assert_ne!(drive.start_page_token, "tok_cp_init");
}

#[tokio::test]
async fn test_tokenized_single_and_batch_rename_reconciles_strm_gd_nodes_and_token() {
    let env = TestEnv::new("drv_ren", "RenDrive", "tok_ren_init").await;
    env.seed_nodes(
        "drv_ren",
        vec![
            dir_node("dir_s1", "drv_ren", "drv_ren", "Season 1"),
            video_node("vid_r1", "drv_ren", "dir_s1", "Raw01.mkv"),
            video_node("vid_r2", "drv_ren", "dir_s1", "Raw02.mkv"),
            video_node("vid_r3", "drv_ren", "dir_s1", "Raw03.mkv"),
        ],
    )
    .await;

    let s1 = env.strm_root.join("Season 1");
    std::fs::create_dir_all(&s1).unwrap();
    for raw in ["Raw01.strm", "Raw02.strm", "Raw03.strm"] {
        std::fs::write(s1.join(raw), format!("/mnt/gdrive/Season 1/{}", raw)).unwrap();
    }

    rename_item(
        &env.coord,
        &FmRenameReq {
            medium: "gdrive".into(),
            drive_id: "drv_ren".into(),
            item_id: "vid_r1".into(),
            new_name: "Show S01E01.mkv".into(),
        },
    )
    .await
    .unwrap();

    assert!(!s1.join("Raw01.strm").exists());
    assert!(s1.join("Show S01E01.strm").exists());
    assert_eq!(
        env.db.get_node("vid_r1").await.unwrap().unwrap().name,
        "Show S01E01.mkv"
    );

    let batch_res = execute_batch_rename(
        &env.coord,
        &FmBatchRenameExecuteReq {
            medium: "gdrive".into(),
            drive_id: "drv_ren".into(),
            items: vec![
                FmBatchRenamePreviewRow {
                    id: "vid_r2".into(),
                    old_name: "Raw02.mkv".into(),
                    new_name: "Show S01E02.mkv".into(),
                    changed: true,
                    conflict: None,
                },
                FmBatchRenamePreviewRow {
                    id: "vid_r3".into(),
                    old_name: "Raw03.mkv".into(),
                    new_name: "Show S01E03.mkv".into(),
                    changed: true,
                    conflict: None,
                },
            ],
        },
    )
    .await
    .unwrap();

    assert_eq!(batch_res.succeeded, 2);
    assert!(
        batch_res.errors.is_empty(),
        "unexpected batch rename errors: {:?}",
        batch_res.errors
    );
    assert!(!s1.join("Raw02.strm").exists());
    assert!(!s1.join("Raw03.strm").exists());
    assert!(s1.join("Show S01E02.strm").exists());
    assert!(s1.join("Show S01E03.strm").exists());
    assert_eq!(
        env.db.get_node("vid_r2").await.unwrap().unwrap().name,
        "Show S01E02.mkv"
    );
    assert_eq!(
        env.db.get_node("vid_r3").await.unwrap().unwrap().name,
        "Show S01E03.mkv"
    );
    let drive = env.db.get_drive("drv_ren").await.unwrap().unwrap();
    assert_ne!(drive.start_page_token, "tok_ren_init");
}

#[tokio::test]
async fn test_tokenized_upload_skips_self_uploads_and_creates_strm_via_incremental_sync() {
    let env = TestEnv::new("drv_up", "UpDrive", "tok_up_init").await;
    env.seed_nodes(
        "drv_up",
        vec![dir_node("dir_up", "drv_up", "drv_up", "Uploads")],
    )
    .await;

    let local_video = env.local_root.join("NewMovie.mkv");
    std::fs::write(&local_video, b"fake-video-payload-bytes").unwrap();

    let res = transfer_items(
        &env.coord,
        &FmTransferReq {
            src_medium: "local".into(),
            src_drive_id: String::new(),
            item_ids: vec![local_video.to_string_lossy().to_string()],
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv_up".into(),
            dst_folder_id: "dir_up".into(),
            dst_path: String::new(),
            delete_source: false,
        },
        false,
    )
    .await
    .unwrap();

    assert_eq!(res.succeeded, 1);
    assert!(res.errors.is_empty(), "unexpected errors: {:?}", res.errors);
    assert!(
        env.strm_root.join("Uploads").join("NewMovie.strm").exists(),
        "uploaded video must produce a local .strm via incremental sync (not filtered by self_uploads)"
    );
    let uploaded_nodes = env
        .db
        .run_blocking(|db| db.browse_children("drv_up", "dir_up"))
        .await
        .unwrap();
    assert_eq!(uploaded_nodes.len(), 1);
    let uploaded_id = uploaded_nodes[0].id.clone();
    let self_uploads = env
        .db
        .run_blocking(move |db| db.get_self_upload_md5s_batch(&[uploaded_id.as_str()]))
        .await
        .unwrap();
    assert!(
        self_uploads.is_empty(),
        "File Manager uploads must not write to self_uploads"
    );
    let drive = env.db.get_drive("drv_up").await.unwrap().unwrap();
    assert_ne!(drive.start_page_token, "tok_up_init");
}

#[tokio::test]
async fn test_tokenized_content_edit_skips_self_uploads_and_updates_local_metadata() {
    let env = TestEnv::new("drv_edit", "EditDrive", "tok_edit_init").await;
    let initial_nfo = b"<movie><title>Old Title</title></movie>";
    env.seed_nodes(
        "drv_edit",
        vec![
            dir_node("dir_m", "drv_edit", "drv_edit", "Movies"),
            meta_node("nfo_1", "drv_edit", "dir_m", "movie.nfo", initial_nfo),
        ],
    )
    .await;

    let local_nfo = env.strm_root.join("Movies").join("movie.nfo");
    std::fs::create_dir_all(local_nfo.parent().unwrap()).unwrap();
    std::fs::write(&local_nfo, initial_nfo).unwrap();

    let updated_nfo = "<movie><title>Updated Title</title></movie>";
    save_file_content(
        &env.coord,
        &FmSaveContentReq {
            medium: "gdrive".into(),
            drive_id: "drv_edit".into(),
            item_id: "nfo_1".into(),
            content: updated_nfo.into(),
        },
    )
    .await
    .unwrap();

    assert_eq!(
        std::fs::read_to_string(&local_nfo).unwrap(),
        updated_nfo,
        "local metadata file must be updated via incremental catchup"
    );
    let self_uploads = env
        .db
        .run_blocking(|db| db.get_self_upload_md5s_batch(&["nfo_1"]))
        .await
        .unwrap();
    assert!(
        self_uploads.is_empty(),
        "File Manager content edit must not write to self_uploads"
    );
    let drive = env.db.get_drive("drv_edit").await.unwrap().unwrap();
    assert_ne!(drive.start_page_token, "tok_edit_init");
}

#[tokio::test]
async fn test_tokenized_mkdir_and_live_browse_do_not_desync_gd_nodes() {
    let env = TestEnv::new("drv_br", "BrowseDrive", "tok_br_init").await;
    env.seed_nodes(
        "drv_br",
        vec![dir_node("dir_root_sub", "drv_br", "drv_br", "Existing")],
    )
    .await;

    let created = mkdir(
        &env.coord,
        &FmMkdirReq {
            medium: "gdrive".into(),
            drive_id: "drv_br".into(),
            parent_id: "drv_br".into(),
            parent_path: String::new(),
            name: "CreatedByFm".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(created.name, "CreatedByFm");
    assert!(env.db.get_node(&created.id).await.unwrap().is_some());
    assert_ne!(
        env.db
            .get_drive("drv_br")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_br_init"
    );

    // Add a live-only file on Google Drive that has not yet been synced into gd_nodes.
    env.mock.seed_file(video_node(
        "live_only_1",
        "drv_br",
        "drv_br",
        "LiveOnly.mkv",
    ));

    let resp = list_directory(
        &env.coord,
        &FmListQuery {
            medium: "gdrive".into(),
            drive_id: "drv_br".into(),
            folder_id: "drv_br".into(),
            path: String::new(),
            live: true,
        },
    )
    .await
    .unwrap();

    assert_eq!(resp.source, "live_api");
    assert!(
        resp.entries.iter().any(|e| e.id == "live_only_1"),
        "live browse must still return fresh entries from Drive API"
    );
    assert!(
        env.db.get_node("live_only_1").await.unwrap().is_none(),
        "live browse on a tokenized drive must not write into gd_nodes"
    );
}

#[tokio::test]
async fn test_tokenized_changes_lag_does_not_fabricate_gd_nodes_and_recovers_on_next_sync() {
    let env = TestEnv::new("drv_lag", "LagDrive", "tok_lag_init").await;
    env.seed_nodes(
        "drv_lag",
        vec![
            dir_node("dir_m", "drv_lag", "drv_lag", "Movies"),
            video_node("vid_lag", "drv_lag", "dir_m", "LagFilm.mkv"),
        ],
    )
    .await;

    let strm_path = env.strm_root.join("Movies").join("LagFilm.strm");
    std::fs::create_dir_all(strm_path.parent().unwrap()).unwrap();
    std::fs::write(&strm_path, "/mnt/gdrive/Movies/LagFilm.mkv").unwrap();

    // Simulate Drive changes.list lagging for 1 call right after trash_file.
    env.mock.set_changes_lag("drv_lag", 1);

    let res = delete_items(
        &env.coord,
        &FmDeleteReq {
            medium: "gdrive".into(),
            drive_id: "drv_lag".into(),
            item_ids: vec!["vid_lag".into()],
        },
    )
    .await
    .unwrap();

    assert_eq!(res.succeeded, 1);
    assert!(res.errors.is_empty());
    // Because changes.list returned 0 changes, gd_nodes and token remain untouched (not fabricated).
    assert!(
        env.db.get_node("vid_lag").await.unwrap().is_some(),
        "must not fabricate gd_nodes deletion when changes.list lags"
    );
    assert_eq!(
        env.db
            .get_drive("drv_lag")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_lag_init"
    );

    // Next incremental sync picks up the lagged event and deletes both gd_nodes and local .strm.
    env.coord
        .run_drive_incremental_sync("drv_lag", "RealtimeWebhook", false)
        .await
        .unwrap();
    assert!(env.db.get_node("vid_lag").await.unwrap().is_none());
    assert!(!strm_path.exists());
    assert_ne!(
        env.db
            .get_drive("drv_lag")
            .await
            .unwrap()
            .unwrap()
            .start_page_token,
        "tok_lag_init"
    );
}

#[tokio::test]
async fn test_untokenized_fallback_writes_gd_nodes_without_changes_api_and_live_browse_updates() {
    let env = TestEnv::new("drv_untok", "UntokDrive", "").await;
    env.seed_nodes(
        "drv_untok",
        vec![
            dir_node("dir_u", "drv_untok", "drv_untok", "Movies"),
            video_node("vid_u", "drv_untok", "dir_u", "OldName.mkv"),
        ],
    )
    .await;

    rename_item(
        &env.coord,
        &FmRenameReq {
            medium: "gdrive".into(),
            drive_id: "drv_untok".into(),
            item_id: "vid_u".into(),
            new_name: "NewName.mkv".into(),
        },
    )
    .await
    .unwrap();

    assert_eq!(
        env.mock.changes_calls("drv_untok"),
        0,
        "untokenized drive must not call changes.list"
    );
    assert_eq!(
        env.db.get_node("vid_u").await.unwrap().unwrap().name,
        "NewName.mkv"
    );

    env.mock
        .seed_file(video_node("live_u2", "drv_untok", "dir_u", "Fresh.mkv"));
    let resp = list_directory(
        &env.coord,
        &FmListQuery {
            medium: "gdrive".into(),
            drive_id: "drv_untok".into(),
            folder_id: "dir_u".into(),
            path: String::new(),
            live: true,
        },
    )
    .await
    .unwrap();
    assert_eq!(resp.source, "live_api");
    assert!(
        env.db.get_node("live_u2").await.unwrap().is_some(),
        "live browse on untokenized drive should update gd_nodes under drive_locks"
    );
}
