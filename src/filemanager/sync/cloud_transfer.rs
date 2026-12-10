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
    pending_ups: Vec<MetaUploadItem>,
    out: &mut FmSyncSelectedResp,
) {
    let (w_accts, w_pkey, w_strat, w_cd) = ctx
        .coord
        .resolve_drive_write_pool(ctx.drive, ctx.acc, None, false)
        .await;
    if w_accts.is_empty() {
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
        w_accts.len(),
        ctx.base_task.meta_upload_cap,
        pending_ups.len(),
    );
    let write_pool = MetaWritePool {
        accounts: Arc::new(w_accts),
        pool_key: w_pkey,
        strategy: w_strat,
        cooldown_base_secs: w_cd,
    };
    let up_outcome = ctx
        .pipeline
        .upload_batch(
            pending_ups,
            &write_pool,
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
        let rc_logs = coord
            .dispatcher
            .notify_rclone(
                &cfg.rclone_shared_mappings,
                &cfg.rclone_targets,
                rclone_hints,
                false,
            )
            .await;
        for msg in rc_logs {
            coord.emit_log("INFO", "Rclone", msg);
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
