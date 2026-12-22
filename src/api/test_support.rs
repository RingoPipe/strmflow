use super::*;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::models::*;
use axum::body::Body;
use axum::http::Request;
use axum::response::Response;
use std::path::Path;

pub(in crate::api) fn build_test_app() -> (tempfile::TempDir, crate::db::Database, Router) {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = crate::db::Database::open(&tmp.path().join("api_test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher).with_disk_logging_disabled();
    let workflow_webhook_semaphore = coord.workflow_semaphore();
    let blocking_fs_semaphore = coord.blocking_fs_semaphore();
    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let state = ApiState {
        coord,
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        webhook_grace: Arc::new(Mutex::new(WebhookGraceState::default())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        allowed_local_roots: Vec::new(),
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
        metrics_handle: crate::metrics::install_prometheus_recorder().unwrap(),
        metrics_overrides: crate::metrics::MetricsRuntimeOverrides::default(),
        import_root: crate::path_utils::canonicalize_clean(tmp.path())
            .unwrap_or_else(|_| tmp.path().to_path_buf()),
        sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
            SYNC_ALL_INCREMENTAL_CONCURRENCY,
        )),
        workflow_webhook_semaphore,
        blocking_fs_semaphore,
        archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
            ARCHIVE_DOWNLOAD_CONCURRENCY,
        )),
        shutdown_rx,
    };
    let app = build_router(state);
    (tmp, db, app)
}

pub(in crate::api) async fn read_json_body(resp: Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

pub(in crate::api) static PROMETHEUS_METRICS_TEST_LOCK: tokio::sync::Mutex<()> =
    tokio::sync::Mutex::const_new(());

pub(in crate::api) fn build_test_api_state(temp_dir: &Path, cfg: &AppConfig) -> ApiState {
    build_test_api_state_with_gdrive_urls(temp_dir, cfg, "", "")
}

pub(in crate::api) fn build_test_api_state_with_gdrive_urls(
    temp_dir: &Path,
    cfg: &AppConfig,
    api_base_url: &str,
    oauth_base_url: &str,
) -> ApiState {
    let db = crate::db::Database::open_with_config(&temp_dir.join("test.db"), cfg)
        .expect("open test db with config");
    let gdrive = GoogleDriveHub::new_with_policy_and_base_urls(
        &cfg.google.proxy_url,
        10.0,
        cfg.server.block_private_outbound,
        &cfg.server.outbound_allowlist,
        api_base_url,
        oauth_base_url,
    )
    .expect("init gdrive hub");
    let dispatcher = IntegrationDispatcher::new_with_policy(
        cfg.server.block_private_outbound,
        &cfg.server.outbound_allowlist,
    )
    .expect("init dispatcher");
    let coord = if cfg.logging.log_dir == "./logs" {
        SyncCoordinator::new(db, gdrive, dispatcher).with_disk_logging_disabled()
    } else {
        SyncCoordinator::new(db, gdrive, dispatcher)
    };
    let import_root =
        crate::path_utils::canonicalize_clean(temp_dir).unwrap_or_else(|_| temp_dir.to_path_buf());
    let workflow_webhook_semaphore = coord.workflow_semaphore();
    let blocking_fs_semaphore = coord.blocking_fs_semaphore();
    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    ApiState {
        coord,
        webhook_debouncer: Arc::new(Mutex::new(HashMap::new())),
        webhook_tasks: Arc::new(Mutex::new(tokio::task::JoinSet::new())),
        webhook_grace: Arc::new(Mutex::new(WebhookGraceState::default())),
        oauth_states: Arc::new(Mutex::new(HashMap::new())),
        allowed_local_roots: Vec::new(),
        auth_sessions: Arc::new(Mutex::new(HashMap::new())),
        login_rate_limiter: Arc::new(Mutex::new(LoginRateLimiter::new())),
        login_verify_semaphore: Arc::new(tokio::sync::Semaphore::new(LOGIN_VERIFY_CONCURRENCY)),
        metrics_handle: crate::metrics::install_prometheus_recorder()
            .expect("install test prometheus recorder"),
        metrics_overrides: MetricsRuntimeOverrides::default(),
        import_root,
        sync_all_semaphore: Arc::new(tokio::sync::Semaphore::new(
            SYNC_ALL_INCREMENTAL_CONCURRENCY,
        )),
        workflow_webhook_semaphore,
        blocking_fs_semaphore,
        archive_download_semaphore: Arc::new(tokio::sync::Semaphore::new(
            ARCHIVE_DOWNLOAD_CONCURRENCY,
        )),
        shutdown_rx,
    }
}

pub(in crate::api) fn sample_sync_task(id: &str, strm_output_dir: &str) -> SyncTask {
    SyncTask {
        id: id.into(),
        name: format!("Task {}", id),
        enabled: true,
        drive_id: "d1".into(),
        cloud_monitor_path: "/media".into(),
        cloud_monitor_folder_id: "f1".into(),
        local_mount_root: String::new(),
        strm_output_dir: strm_output_dir.into(),
        folder_mappings: Vec::new(),
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 0,
        full_sync_interval_hours: 0,
        num_threads: 4,
        meta_download_cap: 0,
        meta_upload_streams: 0,
        meta_upload_cap: 0,
        strm_mode: StrmMode::Cloud,
        cloud_link_type: CloudLinkType::Alist,
        cloud_base_url: "http://127.0.0.1:5244".into(),
        cloud_url_suffix: "/d/".into(),
        strm_strip_prefix: String::new(),
        strm_exts: ".mkv;.mp4".into(),
        min_video_size_mb: 0,
        exclude_keywords: String::new(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: ".nfo;.jpg;.ass".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::KeepLocal,
        local_only_policy: MetaLocalOnlyPolicy::KeepUnlessCloudDeleted,
        upload_meta_whitelist: ".nfo;.jpg;.ass".into(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: false,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 200,
        max_delete_ratio: 0.15,
        last_run_at: None,
        last_status: String::new(),
    }
}

pub(in crate::api) async fn call_router(
    state: ApiState,
    req: Request<Body>,
) -> (StatusCode, HeaderMap, String) {
    let mut app = build_router(state);
    let resp = tower::Service::call(&mut app, req)
        .await
        .expect("router call");
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = axum::body::to_bytes(resp.into_body(), 4 * 1024 * 1024)
        .await
        .expect("read response body");
    (
        status,
        headers,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

pub(in crate::api) fn parse_prom_metric_value(body: &str, line_prefix: &str) -> Option<f64> {
    body.lines()
        .find(|l| !l.starts_with('#') && l.starts_with(line_prefix))
        .and_then(|l| l.split_whitespace().last())
        .and_then(|v| v.parse::<f64>().ok())
}

pub(in crate::api) fn sample_valid_sync_task(strm_dir: &Path) -> SyncTask {
    SyncTask {
        id: "task-valid-1".into(),
        name: "Movies Sync".into(),
        enabled: true,
        drive_id: "drive-1".into(),
        cloud_monitor_path: "/Movies".into(),
        cloud_monitor_folder_id: "folder-1".into(),
        local_mount_root: String::new(),
        strm_output_dir: strm_dir.to_string_lossy().to_string(),
        folder_mappings: vec![TaskFolderMapping {
            cloud_path: "/Movies/4K".into(),
            cloud_folder_id: "folder-4k".into(),
            strm_sub_dir: "Movies/4K".into(),
            local_mount_path: String::new(),
        }],
        mount_check_group_id: String::new(),
        realtime_webhook_enabled: false,
        poll_interval_seconds: 300,
        full_sync_interval_hours: 24,
        num_threads: 4,
        meta_download_cap: 8,
        meta_upload_streams: 2,
        meta_upload_cap: 4,
        strm_mode: StrmMode::Cloud,
        cloud_link_type: CloudLinkType::Cd2,
        cloud_base_url: "http://127.0.0.1:19798".into(),
        cloud_url_suffix: String::new(),
        strm_strip_prefix: String::new(),
        strm_exts: "mkv;mp4".into(),
        min_video_size_mb: 10,
        exclude_keywords: "sample".into(),
        skip_bdmv_fragments: true,
        force_overwrite_strm: false,
        download_missing_meta: true,
        meta_download_source: MetaDownloadSource::DriveApi,
        meta_exts: "nfo;jpg".into(),
        max_meta_size_mb: 100,
        oversized_meta_approval_enabled: true,
        conflict_policy: MetaConflictPolicy::CloudOverwrite,
        local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
        upload_meta_whitelist: "nfo;srt".into(),
        enable_paired_orphan_gc: true,
        protect_subtitles_on_delete: false,
        clean_empty_folders: true,
        direct_folder_delete_fastpath: true,
        circuit_breaker_enabled: true,
        max_delete_count: 100,
        max_delete_ratio: 0.25,
        last_run_at: None,
        last_status: String::new(),
    }
}
