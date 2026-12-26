mod dedupe;
mod emby_delete;
mod full_sync;
mod helpers;
mod incremental;
mod lifecycle;
mod locks;
mod overlay;
mod tree_pull;

use super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use chrono::Utc;
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

pub(in crate::engine::tests) fn open_test_coordinator(
    db_name: &str,
) -> (tempfile::TempDir, Database, SyncCoordinator) {
    let tmp_dir = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp_dir.path().join(db_name)).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);
    (tmp_dir, db, coord)
}

pub(in crate::engine::tests) fn parse_prometheus_counter(
    snapshot: &str,
    metric_prefix: &str,
) -> u64 {
    snapshot
        .lines()
        .find_map(|line| {
            line.strip_prefix(metric_prefix)
                .and_then(|rest| rest.trim().parse::<u64>().ok())
        })
        .unwrap_or(0)
}

pub(in crate::engine::tests) fn make_test_oauth_account(
    id: &str,
    name: &str,
    email: &str,
    read_only_lock: bool,
) -> GoogleAccount {
    GoogleAccount {
        id: id.into(),
        name: name.into(),
        email: email.into(),
        auth_type: GoogleAuthType::OAuth,
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rt".into(),
        sa_private_key: String::new(),
        sa_project_id: String::new(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock,
        created_at: Utc::now(),
    }
}

pub(in crate::engine::tests) fn build_test_drive_record(
    drive_id: &str,
    account_id: &str,
    drive_name: &str,
    start_page_token: &str,
) -> DriveRecord {
    DriveRecord {
        drive_id: drive_id.into(),
        account_id: account_id.into(),
        watch_account_id: String::new(),
        pool_id: String::new(),
        pull_concurrency_mode: "auto".into(),
        pull_concurrency: 0,
        pull_stream_cap: 0,
        pull_calibrated_at: None,
        drive_name: drive_name.into(),
        remark: String::new(),
        is_team_drive: true,
        start_page_token: start_page_token.into(),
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

pub(in crate::engine::tests) fn make_test_dir_node(
    drive_id: &str,
    id: &str,
    parent_id: &str,
    name: &str,
    modified_time: i64,
) -> CloudNode {
    CloudNode {
        id: id.into(),
        drive_id: drive_id.into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: "application/vnd.google-apps.folder".into(),
        is_dir: true,
        size: 0,
        md5_checksum: String::new(),
        modified_time,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

pub(in crate::engine::tests) fn make_test_file_node(
    drive_id: &str,
    id: &str,
    parent_id: &str,
    name: &str,
    size: i64,
    md5: &str,
    modified_time: i64,
) -> CloudNode {
    CloudNode {
        id: id.into(),
        drive_id: drive_id.into(),
        parent_id: parent_id.into(),
        name: name.into(),
        mime_type: "video/x-matroska".into(),
        is_dir: false,
        size,
        md5_checksum: md5.into(),
        modified_time,
        shortcut_target_id: String::new(),
        shortcut_target_mime: String::new(),
        trashed: false,
    }
}

pub(in crate::engine::tests) fn make_test_sa_account(
    id: &str,
    project_id: &str,
    enabled: bool,
) -> GoogleAccount {
    GoogleAccount {
        id: id.to_string(),
        name: format!("SA {}", id),
        email: format!("{}@example.iam.gserviceaccount.com", id),
        auth_type: GoogleAuthType::ServiceAccount,
        client_id: String::new(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: String::new(),
        sa_project_id: project_id.to_string(),
        sa_token_uri: String::new(),
        oauth_scopes: String::new(),
        qps_limit: Some(1000.0),
        enabled,
        read_only_lock: true,
        created_at: Utc::now(),
    }
}

pub(in crate::engine::tests) fn make_test_meta_task(
    drive_id: &str,
    strm_dir: &Path,
    mount_dir: &Path,
) -> SyncTask {
    SyncTask {
        id: format!("task_{}", Uuid::new_v4().simple()),
        name: "MetaIncTask".into(),
        enabled: true,
        drive_id: drive_id.to_string(),
        cloud_monitor_path: "/MediaDrive".into(),
        cloud_monitor_folder_id: String::new(),
        local_mount_root: mount_dir.to_string_lossy().to_string(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: true,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 0,
        num_threads: 0,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Local,
        cloud_link_type: CloudLinkType::Alist,
        cloud_base_url: String::new(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv".into(),
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo,.jpg,.srt".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::CloudOverwrite,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: String::new(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: true,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: false,
        max_delete_count: 50,
        max_delete_ratio: 0.3,
        last_run_at: None,
        last_status: String::new(),
    }
}

pub(in crate::engine::tests) fn make_test_sa_account_with_token_uri(
    id: &str,
    token_uri: String,
) -> GoogleAccount {
    let pem = crate::gdrive::test_sa_private_key_pem().to_string();
    GoogleAccount {
        id: id.into(),
        name: id.into(),
        email: format!("{}@test-project.iam.gserviceaccount.com", id),
        auth_type: GoogleAuthType::ServiceAccount,
        client_id: String::new(),
        client_secret: String::new(),
        refresh_token: String::new(),
        sa_private_key: pem,
        sa_project_id: "test-project".into(),
        sa_token_uri: token_uri,
        oauth_scopes: String::new(),
        qps_limit: None,
        enabled: true,
        read_only_lock: false,
        created_at: Utc::now(),
    }
}

pub(in crate::engine::tests) struct AbortOnDrop(
    pub(in crate::engine::tests) tokio::task::JoinHandle<()>,
);

impl AbortOnDrop {
    pub(in crate::engine::tests) fn abort(&self) {
        self.0.abort();
    }
}

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(in crate::engine::tests) async fn spawn_mock_axum_server(
    app: axum::Router,
) -> (String, AbortOnDrop) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{}", addr), AbortOnDrop(handle))
}

pub(in crate::engine::tests) async fn spawn_barrier_http_server() -> (
    String,
    Arc<tokio::sync::Notify>,
    Arc<tokio::sync::Notify>,
    AbortOnDrop,
) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let released = Arc::new(AtomicBool::new(false));
    let entered_srv = entered.clone();
    let release_srv = release.clone();
    let released_srv = released.clone();
    let server = tokio::spawn(async move {
        let mut connections = tokio::task::JoinSet::new();
        while let Ok((mut stream, _)) = listener.accept().await {
            let entered_req = entered_srv.clone();
            let release_req = release_srv.clone();
            let released_req = released_srv.clone();
            connections.spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf).await;
                if !released_req.load(Ordering::SeqCst) {
                    // Register the release waiter before notifying `entered` so the caller's
                    // `release.notify_waiters()` can never be lost in a thread scheduling race.
                    let release_fut = release_req.notified();
                    tokio::pin!(release_fut);
                    release_fut.as_mut().enable();
                    entered_req.notify_one();
                    entered_req.notify_waiters();
                    if !released_req.load(Ordering::SeqCst) {
                        release_fut.await;
                        released_req.store(true, Ordering::SeqCst);
                    }
                } else {
                    entered_req.notify_one();
                    entered_req.notify_waiters();
                }
                let body = r#"{"error":"mock_abort"}"#;
                let resp = format!(
                    "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    (
        format!("http://{}", addr),
        entered,
        release,
        AbortOnDrop(server),
    )
}
