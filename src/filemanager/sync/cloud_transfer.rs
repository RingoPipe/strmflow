use super::super::security::resolve_allowed_existing_path_with_roots;
use super::super::types::{FmSyncSelectedReq, FmSyncSelectedResp};
use crate::engine::{wait_for_shutdown, SyncCoordinator};
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::metadata_transfer::{
    MetaDownloadItem, MetaDownloadOptions, MetaReadPool, MetaUploadItem, MetaUploadOptions,
    MetaWritePool, MetadataTransferPipeline,
};
use crate::models::{
    AppConfig, CloudNode, DownstreamChangeEvent, DriveRecord, GoogleAccount, SyncTask,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) struct SyncTransferContext<'a> {
    pub(super) coord: &'a SyncCoordinator,
    pub(super) pipeline: &'a MetadataTransferPipeline,
    pub(super) drive: &'a DriveRecord,
    pub(super) acc: &'a GoogleAccount,
    pub(super) base_task: &'a SyncTask,
}

struct TransferShutdownGuard {
    control: Arc<JobControl>,
    watcher: Option<tokio::task::JoinHandle<()>>,
}

impl TransferShutdownGuard {
    fn new(coord: &SyncCoordinator) -> Self {
        let control = Arc::new(JobControl::new());
        if coord.is_shutting_down() {
            control.cancel();
            return Self {
                control,
                watcher: None,
            };
        }
        let mut rx = coord.shutdown_rx();
        let ctrl_bg = Arc::clone(&control);
        let watcher = tokio::spawn(async move {
            wait_for_shutdown(&mut rx).await;
            ctrl_bg.cancel();
        });
        Self {
            control,
            watcher: Some(watcher),
        }
    }

    fn control_arc(&self) -> Arc<JobControl> {
        Arc::clone(&self.control)
    }
}

impl Drop for TransferShutdownGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.watcher.take() {
            handle.abort();
        }
    }
}

fn build_meta_download_options(
    coord: &SyncCoordinator,
    drive_id: String,
    concurrency: usize,
    allowed_roots: Arc<Vec<PathBuf>>,
    control: Arc<JobControl>,
) -> MetaDownloadOptions {
    let coord_lm = coord.clone();
    let coord_rl = coord.clone();
    MetaDownloadOptions {
        drive_id,
        concurrency,
        control: Some(control),
        stream_to_path: true,
        local_mount_resolver: Some(Arc::new(move |raw_src: &Path| {
            resolve_allowed_existing_path_with_roots(
                &coord_lm,
                &raw_src.to_string_lossy(),
                &allowed_roots,
            )
        })),
        on_rate_limit_backoff: Some(Arc::new(move |prev, next| {
            let msg = format!(
                "文件管理元数据并发拉取检测到连续 429 限流，自动降速：{} → {} 并发",
                prev, next,
            );
            coord_rl.emit_log("WARN", "FileManager", msg);
        })),
        on_progress: None,
    }
}

pub(super) async fn run_pooled_meta_downloads(
    ctx: &SyncTransferContext<'_>,
    req: &FmSyncSelectedReq,
    allowed_roots: Arc<Vec<PathBuf>>,
    pending_dls: Vec<MetaDownloadItem>,
    out: &mut FmSyncSelectedResp,
    events: &mut Vec<DownstreamChangeEvent>,
) {
    let (read_accts, read_pkey, read_strat, _pc, read_cd) =
        ctx.coord.resolve_drive_read_pool(ctx.drive, ctx.acc).await;
    let read_projects = crate::gdrive::count_distinct_projects(&read_accts);
    let desired_conc = req.concurrency.filter(|c| *c > 0).unwrap_or_else(|| {
        let (cfg, cap) = if !req.task_id.trim().is_empty() {
            (ctx.base_task.num_threads, ctx.base_task.meta_download_cap)
        } else {
            (0, 0)
        };
        SyncCoordinator::resolve_meta_download_streams(
            cfg,
            read_accts.len(),
            read_projects,
            cap,
            false,
            pending_dls.len(),
        )
    });
    let read_pool = MetaReadPool {
        accounts: Arc::new(read_accts),
        pool_key: read_pkey,
        strategy: read_strat,
        cooldown_base_secs: read_cd,
    };
    let shutdown_guard = TransferShutdownGuard::new(ctx.coord);
    let options = build_meta_download_options(
        ctx.coord,
        ctx.drive.drive_id.clone(),
        desired_conc,
        allowed_roots,
        shutdown_guard.control_arc(),
    );
    let dl_outcome = ctx
        .pipeline
        .download_batch(pending_dls, &read_pool, options)
        .await;

    out.meta_downloaded += dl_outcome.downloaded;
    out.succeeded += dl_outcome.downloaded;
    for (_, item) in dl_outcome.succeeded_items {
        if out.messages.len() < 150 {
            out.messages.push(format!(
                "[{}元数据] {}",
                if item.is_overwrite { "~" } else { "+" },
                item.dst_display
            ));
        }
    }
    events.extend(dl_outcome.events.into_iter().flatten());
    for (rel, err) in dl_outcome.errors {
        out.failed += 1;
        out.errors.push(format!("元数据 {}: {}", rel, err));
    }
}

pub(super) async fn run_pooled_meta_uploads(
    ctx: &SyncTransferContext<'_>,
    write_pool: &MetaWritePool,
    pending_ups: Vec<MetaUploadItem>,
    out: &mut FmSyncSelectedResp,
) -> Vec<CloudNode> {
    if write_pool.accounts.is_empty() {
        for item in pending_ups {
            out.failed += 1;
            out.errors.push(format!(
                "回传 {}: 无可用可写账号（请检查只读锁或共享盘写权限）",
                item.rel_path
            ));
        }
        return Vec::new();
    }
    let up_conc = SyncCoordinator::resolve_meta_upload_streams(
        ctx.base_task.meta_upload_streams,
        write_pool.accounts.len(),
        ctx.base_task.meta_upload_cap,
        pending_ups.len(),
    );
    let shutdown_guard = TransferShutdownGuard::new(ctx.coord);
    let up_outcome = ctx
        .pipeline
        .upload_batch(
            pending_ups,
            write_pool,
            MetaUploadOptions {
                concurrency: up_conc,
                use_resumable: true,
                upsert_node_immediately: false,
                control: Some(shutdown_guard.control_arc()),
            },
        )
        .await;
    let mut uploaded_nodes = Vec::with_capacity(up_outcome.uploaded_items.len());
    for (rel, node) in up_outcome.uploaded_items {
        out.meta_uploaded += 1;
        out.succeeded += 1;
        if out.messages.len() < 150 {
            out.messages.push(format!("[↑回传元数据] {}", rel));
        }
        uploaded_nodes.push(node);
    }
    for (rel, err) in up_outcome.errors {
        out.failed += 1;
        out.errors.push(format!("{} 回传: {}", rel, err));
    }
    uploaded_nodes
}

pub(super) async fn emit_sync_notifications(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    req: &FmSyncSelectedReq,
    rclone_hints: &[RcloneRefreshHint],
    events: &[DownstreamChangeEvent],
    out_root: &Path,
) {
    if !req.dry_run && req.notify_rclone && !rclone_hints.is_empty() {
        let rc_report = coord
            .dispatcher
            .notify_rclone_report(
                &cfg.rclone_shared_mappings,
                &cfg.rclone_targets,
                rclone_hints,
                false,
            )
            .await;
        for (is_failure, msg) in rc_report.into_classified_logs() {
            let level = if is_failure { "WARN" } else { "INFO" };
            coord.emit_log(level, "Rclone", msg);
        }
    }
    if !req.dry_run && req.notify_emby && !events.is_empty() {
        let emby_logs = coord
            .dispatcher
            .notify_emby_changes(
                &cfg.emby_servers,
                events,
                &[out_root.to_string_lossy().to_string()],
            )
            .await;
        for msg in emby_logs {
            coord.emit_log("INFO", "Emby", msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::{CloudNode, GoogleAuthType, PoolScheduleStrategy, RcloneTarget};
    use axum::{
        http::{header, StatusCode},
        routing::{get, post, put},
        Json, Router,
    };
    use chrono::Utc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[tokio::test]
    async fn test_emit_sync_notifications_logs_rclone_failures_at_warn() {
        let app = Router::new()
            .route("/ok/vfs/refresh", post(|| async { StatusCode::OK }))
            .route(
                "/fail/vfs/refresh",
                post(|| async { StatusCode::FORBIDDEN }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let tmp = std::env::temp_dir().join(format!(
            "strmflow_fm_cloud_transfer_warn_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let db = Database::open(&tmp.join("test.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.rclone_targets = vec![
            RcloneTarget {
                id: "rc-ok".into(),
                name: "SyncRcloneOK".into(),
                enabled: true,
                host: format!("http://{}/ok", addr),
                endpoint: "/vfs/refresh".into(),
                username: String::new(),
                password: String::new(),
                clear_password: false,
                timeout_seconds: 5,
                wait_sync: true,
                regex_mappings: vec![],
                mappings: vec![],
            },
            RcloneTarget {
                id: "rc-fail".into(),
                name: "SyncRcloneFail".into(),
                enabled: true,
                host: format!("http://{}/fail", addr),
                endpoint: "/vfs/refresh".into(),
                username: String::new(),
                password: String::new(),
                clear_password: false,
                timeout_seconds: 5,
                wait_sync: true,
                regex_mappings: vec![],
                mappings: vec![],
            },
        ];

        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);

        let req: FmSyncSelectedReq = serde_json::from_value(serde_json::json!({
            "drive_id": "",
            "item_ids": [],
            "dry_run": false,
            "notify_rclone": true,
            "notify_emby": false
        }))
        .unwrap();
        let hints = vec![RcloneRefreshHint {
            path: "/Movies/Demo/movie.mkv".into(),
            is_dir: false,
            is_deleted: false,
        }];

        emit_sync_notifications(&coord, &cfg, &req, &hints, &[], &tmp).await;

        let logs = coord.get_buffered_logs();
        assert!(
            logs.iter().any(|ev| ev.scope == "Rclone"
                && ev.level == "WARN"
                && ev.message.contains("SyncRcloneFail")),
            "expected WARN log for failed Rclone sync notification, got: {:?}",
            logs
        );
        assert!(
            logs.iter().any(|ev| ev.scope == "Rclone"
                && ev.level == "INFO"
                && ev.message.contains("SyncRcloneOK")),
            "expected INFO log for succeeded Rclone sync notification, got: {:?}",
            logs
        );

        server.abort();
        coord.shutdown_log_writer().await;
        let _ = std::fs::remove_dir_all(&tmp);
    }

    fn make_test_account(id: &str) -> GoogleAccount {
        GoogleAccount {
            id: id.into(),
            name: id.into(),
            email: format!("{}@example.com", id),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(500.0),
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        }
    }

    fn make_test_drive(drive_id: &str, account_id: &str) -> DriveRecord {
        DriveRecord {
            drive_id: drive_id.into(),
            drive_name: "MetaDrive".into(),
            account_id: account_id.into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            total_nodes: 0,
        }
    }

    fn empty_sync_resp(output_dir: &Path) -> FmSyncSelectedResp {
        FmSyncSelectedResp {
            dry_run: false,
            output_dir: output_dir.to_string_lossy().to_string(),
            succeeded: 0,
            failed: 0,
            strm_created: 0,
            strm_updated: 0,
            meta_downloaded: 0,
            meta_uploaded: 0,
            skipped: 0,
            messages: Vec::new(),
            errors: Vec::new(),
        }
    }

    #[tokio::test]
    async fn test_run_pooled_meta_downloads_cancels_promptly_on_shutdown() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("meta_dl_shutdown.db")).unwrap();
        let acc = make_test_account("acc_mdl");
        let drive = make_test_drive("drv_mdl", &acc.id);
        db.upsert_account(&acc).await.unwrap();
        db.upsert_drive(&drive).await.unwrap();

        let dl_hits = Arc::new(AtomicUsize::new(0));
        let dl_hits_c = Arc::clone(&dl_hits);
        let (entered_tx, mut entered_rx) = tokio::sync::watch::channel(false);

        let app = Router::new().route(
            "/drive/v3/files/:id",
            get(move || {
                let hits = Arc::clone(&dl_hits_c);
                let entered = entered_tx.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    let _ = entered.send(true);
                    std::future::pending::<(StatusCode, &'static str)>().await
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
        gdrive.seed_test_access_token(&acc.id, "tok_mdl");
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let coord = SyncCoordinator::new(
            db.clone(),
            gdrive.clone(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_shutdown_rx(shutdown_rx);
        let pipeline = MetadataTransferPipeline::new(gdrive, db);
        let base_task = SyncTask::default();
        let ctx = SyncTransferContext {
            coord: &coord,
            pipeline: &pipeline,
            drive: &drive,
            acc: &acc,
            base_task: &base_task,
        };
        let req: FmSyncSelectedReq = serde_json::from_value(serde_json::json!({
            "drive_id": drive.drive_id,
            "item_ids": [],
            "concurrency": 1
        }))
        .unwrap();

        let pending_dls: Vec<MetaDownloadItem> = (0..4usize)
            .map(|i| MetaDownloadItem {
                node: CloudNode {
                    id: format!("meta_dl_{}", i),
                    drive_id: drive.drive_id.clone(),
                    parent_id: drive.drive_id.clone(),
                    name: format!("movie_{}.nfo", i),
                    mime_type: "application/xml".into(),
                    is_dir: false,
                    size: 16,
                    md5_checksum: String::new(),
                    modified_time: 100,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                },
                full_cp: format!("/MetaDrive/movie_{}.nfo", i),
                rel_path: format!("movie_{}.nfo", i),
                dst: tmp.path().join(format!("movie_{}.nfo", i)),
                dst_display: format!("movie_{}.nfo", i),
                local_mount_root: String::new(),
                use_local_mount: false,
                is_overwrite: false,
            })
            .collect();

        let mut out = empty_sync_resp(tmp.path());
        let mut events = Vec::new();
        let dl_fut = run_pooled_meta_downloads(
            &ctx,
            &req,
            Arc::new(Vec::new()),
            pending_dls,
            &mut out,
            &mut events,
        );
        tokio::pin!(dl_fut);

        tokio::select! {
            _ = &mut dl_fut => panic!("download batch should wait before shutdown"),
            res = entered_rx.wait_for(|&v| v) => {
                res.unwrap();
            }
        }
        shutdown_tx.send(true).unwrap();

        tokio::time::timeout(Duration::from_secs(5), dl_fut)
            .await
            .expect("run_pooled_meta_downloads must cancel promptly on shutdown");
        assert_eq!(dl_hits.load(Ordering::SeqCst), 1);

        srv.abort();
        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_run_pooled_meta_uploads_cancels_promptly_on_shutdown() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("meta_ul_shutdown.db")).unwrap();
        let acc = make_test_account("acc_mul");
        let drive = make_test_drive("drv_mul", &acc.id);
        db.upsert_account(&acc).await.unwrap();
        db.upsert_drive(&drive).await.unwrap();

        let ul_hits = Arc::new(AtomicUsize::new(0));
        let ul_hits_c = Arc::clone(&ul_hits);
        let (entered_tx, mut entered_rx) = tokio::sync::watch::channel(false);
        let (release_tx, release_rx) = tokio::sync::watch::channel(false);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let upload_session_url = format!("{}/upload-session", base_url);

        let app = Router::new()
            .route(
                "/upload/drive/v3/files",
                post({
                    let hits = Arc::clone(&ul_hits_c);
                    let entered = entered_tx.clone();
                    let rel_rx = release_rx.clone();
                    let session_url = upload_session_url.clone();
                    move || {
                        let hits = Arc::clone(&hits);
                        let entered = entered.clone();
                        let mut rel = rel_rx.clone();
                        let session_url = session_url.clone();
                        async move {
                            hits.fetch_add(1, Ordering::SeqCst);
                            let _ = entered.send(true);
                            let _ = rel.wait_for(|&v| v).await;
                            (StatusCode::OK, [(header::LOCATION, session_url)], "")
                        }
                    }
                }),
            )
            .route(
                "/upload-session",
                put(|| async {
                    Json(serde_json::json!({
                        "id": "up_node_1",
                        "name": "meta.nfo",
                        "mimeType": "application/xml",
                        "parents": ["drv_mul"],
                        "size": "5",
                        "modifiedTime": "2026-01-01T00:00:00Z"
                    }))
                }),
            );

        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let gdrive = GoogleDriveHub::new_with_base_urls("", 1000.0, &base_url, &base_url).unwrap();
        gdrive.seed_test_access_token(&acc.id, "tok_mul");
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let coord = SyncCoordinator::new(
            db.clone(),
            gdrive.clone(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_shutdown_rx(shutdown_rx);
        let pipeline = MetadataTransferPipeline::new(gdrive, db);
        let base_task = SyncTask {
            meta_upload_streams: 1,
            meta_upload_cap: 1,
            ..SyncTask::default()
        };
        let ctx = SyncTransferContext {
            coord: &coord,
            pipeline: &pipeline,
            drive: &drive,
            acc: &acc,
            base_task: &base_task,
        };
        let write_pool = MetaWritePool {
            accounts: Arc::new(vec![acc.clone()]),
            pool_key: "pool_mul".into(),
            strategy: PoolScheduleStrategy::RoundRobin,
            cooldown_base_secs: 1,
        };

        let mut pending_ups = Vec::new();
        for i in 0..4usize {
            let src = tmp.path().join(format!("up_{}.nfo", i));
            std::fs::write(&src, b"<nfo/>").unwrap();
            pending_ups.push(MetaUploadItem {
                drive_id: drive.drive_id.clone(),
                parent_id: drive.drive_id.clone(),
                existing_file_id: None,
                file_name: format!("up_{}.nfo", i),
                rel_path: format!("up_{}.nfo", i),
                src,
                preloaded_bytes: None,
            });
        }

        let mut out = empty_sync_resp(tmp.path());
        let ul_fut = run_pooled_meta_uploads(&ctx, &write_pool, pending_ups, &mut out);
        tokio::pin!(ul_fut);

        tokio::select! {
            _ = &mut ul_fut => panic!("upload batch should wait before shutdown"),
            res = entered_rx.wait_for(|&v| v) => {
                res.unwrap();
            }
        }
        shutdown_tx.send(true).unwrap();
        // Allow the single in-flight upload to finish so the loop checks JobControl on item 2.
        release_tx.send(true).unwrap();

        tokio::time::timeout(Duration::from_secs(5), ul_fut)
            .await
            .expect("run_pooled_meta_uploads must stop dispatching uploads on shutdown");
        assert_eq!(
            ul_hits.load(Ordering::SeqCst),
            1,
            "remaining queued uploads must not start after shutdown"
        );

        srv.abort();
        coord.shutdown_log_writer().await;
    }
}
