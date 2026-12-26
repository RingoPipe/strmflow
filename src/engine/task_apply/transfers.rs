use super::super::full_sync::{PendingMetaDl, StagedMetaDownloadBatch, StagedMetaDownloadReq};
use super::super::pool::ResolvedReadPool;
use super::super::SyncCoordinator;
use super::state::{TaskDeferredTransferCtx, TaskLocalApplyOutput};
use crate::metadata_transfer::{
    MetaUploadItem, MetaUploadOptions, MetaWritePool, MetadataTransferPipeline,
};
use crate::models::*;
use anyhow::{bail, Result};
use std::path::PathBuf;
use std::sync::Arc;

/// Pre-commit deferred metadata transfers (run OUTSIDE `strm_dir_locks`):
/// downloads metadata into a temp staging directory and uploads queued metadata before CAS
/// commit without mutating final local target paths or SQLite `pending_approvals`.
pub(super) async fn run_task_pre_commit_transfers(
    coord: &SyncCoordinator,
    ctx: TaskDeferredTransferCtx<'_>,
    mut local_out: TaskLocalApplyOutput,
    cached_read_pool: &mut Option<ResolvedReadPool>,
) -> Result<(
    TaskLocalApplyOutput,
    Vec<PendingApprovalBatch>,
    Vec<CloudNode>,
)> {
    let pending_meta_dls = std::mem::take(&mut local_out.pending_meta_dls);
    local_out.staged_meta_downloads = stage_pending_meta_downloads(
        coord,
        &ctx,
        pending_meta_dls,
        cached_read_pool,
        &mut local_out.stats,
    )
    .await?;

    let pending_meta_ups = std::mem::take(&mut local_out.pending_meta_ups);
    let deferred_uploaded_nodes =
        flush_pending_meta_uploads(coord, &ctx, pending_meta_ups, &mut local_out.stats).await?;

    let mut approval_batches = Vec::new();
    if let Some(cb_batch) = local_out.deferred_pending_approval.take() {
        approval_batches.push(cb_batch);
    }

    let pending_oversized_meta = std::mem::take(&mut local_out.pending_oversized_meta);
    if let Some(oversized_batch) = coord
        .build_oversized_meta_approval_batch(ctx.task, pending_oversized_meta, ctx.dry_run)
        .await
    {
        if local_out.stats.pending_approval_id.is_none() {
            local_out.stats.pending_approval_id = Some(oversized_batch.id.clone());
        }
        local_out.oversized_meta_log = Some((
            oversized_batch.id.clone(),
            oversized_batch.oversized_meta_items.len(),
            oversized_batch.reason.clone(),
        ));
        approval_batches.push(oversized_batch);
    }

    Ok((local_out, approval_batches, deferred_uploaded_nodes))
}

async fn stage_pending_meta_downloads(
    coord: &SyncCoordinator,
    ctx: &TaskDeferredTransferCtx<'_>,
    pending_meta_dls: Vec<PendingMetaDl>,
    cached_read_pool: &mut Option<ResolvedReadPool>,
    stats: &mut SyncExecutionStats,
) -> Result<Option<StagedMetaDownloadBatch>> {
    if ctx.task_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
        bail!("任务已取消");
    }
    if pending_meta_dls.is_empty() {
        return Ok(None);
    }

    if cached_read_pool.is_none() {
        *cached_read_pool = if ctx.drive.is_openlist() {
            Some(ResolvedReadPool {
                accounts: Arc::new(Vec::new()),
                pool_key: String::new(),
                strategy: PoolScheduleStrategy::RoundRobin,
                cooldown_base_secs: 60,
            })
        } else {
            Some(
                coord
                    .resolve_drive_read_pool_cached(ctx.drive, ctx.acc)
                    .await,
            )
        };
    }
    let read_pool = cached_read_pool.as_ref().expect("cached read pool");
    let stage_parent = PathBuf::from(&ctx.task.strm_output_dir);
    let mut batch = coord
        .download_meta_to_stage(
            pending_meta_dls,
            StagedMetaDownloadReq {
                stage_parent: &stage_parent,
                lock_roots: ctx.lock_roots,
                drive_id: &ctx.drive.drive_id,
                drive: Some(ctx.drive),
                read_pool,
                num_threads: ctx.task.num_threads,
                meta_download_cap: ctx.task.meta_download_cap,
                job_id: ctx.job_id,
                task_ctrl: ctx.task_ctrl,
            },
        )
        .await;
    if batch.was_cancelled {
        batch.cleanup_async().await;
        bail!("任务已取消");
    }
    stats.errors.extend(std::mem::take(&mut batch.errors));
    Ok(Some(batch))
}

async fn flush_pending_meta_uploads(
    coord: &SyncCoordinator,
    ctx: &TaskDeferredTransferCtx<'_>,
    pending_meta_ups: Vec<MetaUploadItem>,
    stats: &mut SyncExecutionStats,
) -> Result<Vec<CloudNode>> {
    if ctx.task_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
        bail!("任务已取消");
    }
    if pending_meta_ups.is_empty() {
        return Ok(Vec::new());
    }
    let (w_accts, w_pkey, w_strat, w_cd) = coord
        .resolve_drive_write_pool(ctx.drive, ctx.acc, None, false)
        .await;
    if w_accts.is_empty() {
        let warn_msg =
            "元数据回传跳过：当前网盘没有可用的可写账号（均开启只读锁或仅为查看者）".to_string();
        coord.emit_log(
            "WARN",
            "MetaUpload",
            format!("任务 '{}' {}", ctx.task.name, warn_msg),
        );
        stats.errors.push(warn_msg);
        return Ok(Vec::new());
    }
    let up_conc = SyncCoordinator::resolve_meta_upload_streams(
        ctx.task.meta_upload_streams,
        w_accts.len(),
        ctx.task.meta_upload_cap,
        pending_meta_ups.len(),
    );
    let write_pool = MetaWritePool {
        accounts: Arc::new(w_accts),
        pool_key: w_pkey,
        strategy: w_strat,
        cooldown_base_secs: w_cd,
    };
    let pipeline = MetadataTransferPipeline::new(coord.gdrive.clone(), coord.db.clone());
    let up_outcome = pipeline
        .upload_batch(
            pending_meta_ups,
            &write_pool,
            MetaUploadOptions {
                concurrency: up_conc,
                use_resumable: false,
                upsert_node_immediately: false,
                control: ctx.task_ctrl.cloned(),
            },
        )
        .await;

    let mut uploaded_nodes = Vec::with_capacity(up_outcome.uploaded_items.len());
    let mut self_upload_marks: Vec<(String, String)> =
        Vec::with_capacity(up_outcome.uploaded_items.len());
    for (_rel_s, up_node) in up_outcome.uploaded_items {
        stats.meta_uploaded += 1;
        self_upload_marks.push((up_node.id.clone(), up_node.md5_checksum.clone()));
        uploaded_nodes.push(up_node);
    }
    for (_rel, err) in up_outcome.errors {
        stats.errors.push(err);
    }
    if !self_upload_marks.is_empty() {
        let _ = coord
            .db
            .run_blocking_write(move |db| {
                for (fid, md5) in &self_upload_marks {
                    let _ = db.record_self_upload(fid, md5);
                }
                Ok(())
            })
            .await;
    }
    if up_outcome.was_cancelled {
        bail!("任务已取消");
    }
    Ok(uploaded_nodes)
}
