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
use crate::models::*;
use chrono::Utc;
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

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

pub(in crate::engine::tests) async fn spawn_barrier_http_server(
) -> (String, Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>) {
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
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let entered_req = entered_srv.clone();
            let release_req = release_srv.clone();
            let released_req = released_srv.clone();
            tokio::spawn(async move {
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
    (format!("http://{}", addr), entered, release)
}
