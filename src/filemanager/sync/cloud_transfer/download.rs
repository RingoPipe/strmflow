use super::super::super::security::resolve_allowed_existing_path_with_roots;
use super::super::super::types::{FmSyncSelectedReq, FmSyncSelectedResp};
use super::shutdown::TransferShutdownGuard;
use super::SyncTransferContext;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::metadata_transfer::{MetaDownloadItem, MetaDownloadOptions, MetaReadPool};
use crate::models::DownstreamChangeEvent;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

pub(in super::super) async fn run_pooled_meta_downloads(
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
    let (cfg_streams, cap) = match req.concurrency.filter(|c| *c > 0) {
        Some(requested) => (requested, ctx.base_task.meta_download_cap),
        None if !req.task_id.trim().is_empty() => {
            (ctx.base_task.num_threads, ctx.base_task.meta_download_cap)
        }
        None => (0, 0),
    };
    let all_local_mount = !pending_dls.is_empty() && pending_dls.iter().all(|d| d.use_local_mount);
    let desired_conc = SyncCoordinator::resolve_meta_download_streams(
        cfg_streams,
        read_accts.len(),
        read_projects,
        cap,
        all_local_mount,
        pending_dls.len(),
    );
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
