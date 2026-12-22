use super::super::security::resolve_allowed_existing_path_with_roots;
use super::super::types::{FmSyncSelectedReq, FmSyncSelectedResp};
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::metadata_transfer::{
    MetaDownloadItem, MetaDownloadOptions, MetaReadPool, MetaUploadItem, MetaUploadOptions,
    MetaWritePool, MetadataTransferPipeline,
};
use crate::models::{AppConfig, DownstreamChangeEvent, DriveRecord, GoogleAccount, SyncTask};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) struct SyncTransferContext<'a> {
    pub(super) coord: &'a SyncCoordinator,
    pub(super) pipeline: &'a MetadataTransferPipeline,
    pub(super) drive: &'a DriveRecord,
    pub(super) acc: &'a GoogleAccount,
    pub(super) base_task: &'a SyncTask,
}

fn build_meta_download_options(
    coord: &SyncCoordinator,
    drive_id: String,
    concurrency: usize,
    allowed_roots: Arc<Vec<PathBuf>>,
) -> MetaDownloadOptions {
    let coord_lm = coord.clone();
    let coord_rl = coord.clone();
    MetaDownloadOptions {
        drive_id,
        concurrency,
        control: None,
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
    let options = build_meta_download_options(
        ctx.coord,
        ctx.drive.drive_id.clone(),
        desired_conc,
        allowed_roots,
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
) {
    if write_pool.accounts.is_empty() {
        for item in pending_ups {
            out.failed += 1;
            out.errors.push(format!(
                "回传 {}: 无可用可写账号（请检查只读锁或共享盘写权限）",
                item.rel_path
            ));
        }
        return;
    }
    let up_conc = SyncCoordinator::resolve_meta_upload_streams(
        ctx.base_task.meta_upload_streams,
        write_pool.accounts.len(),
        ctx.base_task.meta_upload_cap,
        pending_ups.len(),
    );
    let up_outcome = ctx
        .pipeline
        .upload_batch(
            pending_ups,
            write_pool,
            MetaUploadOptions {
                concurrency: up_conc,
                use_resumable: true,
                upsert_node_immediately: true,
                control: None,
            },
        )
        .await;
    for (rel, _node) in up_outcome.uploaded_items {
        out.meta_uploaded += 1;
        out.succeeded += 1;
        if out.messages.len() < 150 {
            out.messages.push(format!("[↑回传元数据] {}", rel));
        }
    }
    for (rel, err) in up_outcome.errors {
        out.failed += 1;
        out.errors.push(format!("{} 回传: {}", rel, err));
    }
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
    use crate::models::RcloneTarget;
    use axum::{http::StatusCode, routing::post, Router};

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
}
