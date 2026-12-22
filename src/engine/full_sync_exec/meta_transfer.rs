use super::super::full_sync::StagedMetaDownloadReq;
use super::super::locks::{lock_mutex_owned_cancellable, StrmDirLockGuard};
use super::super::{SyncCoordinator, MAX_SAMPLE_ACTIONS};
use super::snapshot;
use super::state::{FullSyncRunCtx, FullSyncRunState, FullSyncSnapshot, MetaUploadBatchCfg};
use crate::metadata_transfer::{
    MetaUploadItem, MetaUploadOptions, MetaWritePool, MetadataTransferPipeline,
};
use crate::models::*;
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) struct DeferredMetaPhaseTarget<'a> {
    pub(super) task: &'a SyncTask,
    pub(super) base_strm_root: &'a Path,
    pub(super) task_strm_roots: &'a [PathBuf],
    pub(super) mappings: &'a [TaskFolderMapping],
}

pub(super) async fn run_deferred_mapping_meta_phase(
    coord: &SyncCoordinator,
    ctx: &FullSyncRunCtx<'_>,
    target: &DeferredMetaPhaseTarget<'_>,
    snapshot: &mut FullSyncSnapshot,
    state: &mut FullSyncRunState,
    fs_guard: &mut Option<StrmDirLockGuard>,
) -> Result<()> {
    // Keep `strm_dir_locks` held when no mapping metadata transfers are queued so routine
    // runs enter orphan cleanup without an unnecessary lock release and re-acquisition gap.
    let has_deferred_meta_transfers =
        !state.pending_meta_dls.is_empty() || !state.pending_overwrite_meta_ups.is_empty();
    let mut released_fs_guard = false;
    if has_deferred_meta_transfers && !ctx.dry_run && !state.was_cancelled {
        SyncCoordinator::snapshot_pending_meta_dl_parents(&mut state.pending_meta_dls).await?;

        // Release `strm_dir_locks` before slow mapping metadata transfers, and execute them
        // before orphan cleanup so cancelling mid-transfer skips orphan deletion and circuit breaker.
        released_fs_guard = fs_guard.take().is_some();

        Box::pin(execute_deferred_full_sync_mapping_meta_transfers(
            coord,
            target.task,
            ctx,
            target.base_strm_root,
            target.task_strm_roots,
            snapshot,
            state,
        ))
        .await?;
    }

    if ctx.task_ctrl.is_cancelled() {
        state.was_cancelled = true;
    }

    if released_fs_guard && !state.was_cancelled {
        match coord
            .lock_for_strm_dirs_cancellable(target.task_strm_roots, Some(ctx.task_ctrl))
            .await
        {
            Ok(guard) => {
                *fs_guard = Some(guard);
            }
            Err(_) if ctx.task_ctrl.is_cancelled() => {
                state.was_cancelled = true;
            }
            Err(e) => return Err(e),
        }
    }

    if released_fs_guard
        && !ctx.dry_run
        && !state.was_cancelled
        && ctx.mode != SyncTriggerMode::FullLocal
    {
        snapshot::refresh_expected_sets_if_token_drifted(
            coord,
            target.task,
            ctx,
            target.base_strm_root,
            target.mappings,
            snapshot,
            state,
        )
        .await?;
    }

    Ok(())
}

async fn execute_deferred_full_sync_mapping_meta_transfers(
    coord: &SyncCoordinator,
    task: &SyncTask,
    ctx: &FullSyncRunCtx<'_>,
    base_strm_root: &Path,
    task_strm_roots: &[PathBuf],
    snapshot: &FullSyncSnapshot,
    state: &mut FullSyncRunState,
) -> Result<()> {
    if ctx.dry_run || state.was_cancelled {
        return Ok(());
    }
    let (Some(ref drive), Some(ref acc)) = (&snapshot.maybe_drive, &snapshot.maybe_acc) else {
        return Ok(());
    };

    let pending_meta_dls = std::mem::take(&mut state.pending_meta_dls);
    if !pending_meta_dls.is_empty() {
        if state.cached_read_pool.is_none() {
            state.cached_read_pool = Some(coord.resolve_drive_read_pool_cached(drive, acc).await);
        }
        let read_pool = state.cached_read_pool.as_ref().expect("cached read pool");
        let lock_roots = if !ctx.drive_lock_held && !task_strm_roots.is_empty() {
            Some(task_strm_roots)
        } else {
            None
        };
        let dl_outcome = coord
            .run_staged_meta_downloads(
                pending_meta_dls,
                StagedMetaDownloadReq {
                    stage_parent: base_strm_root,
                    lock_roots,
                    drive_id: &drive.drive_id,
                    read_pool,
                    num_threads: task.num_threads,
                    meta_download_cap: task.meta_download_cap,
                    job_id: Some(ctx.task_job_id),
                    task_ctrl: Some(ctx.task_ctrl),
                },
            )
            .await;
        state.was_cancelled |= dl_outcome.was_cancelled;
        state.stats.meta_downloaded += dl_outcome.downloaded;
        state.stats.errors.extend(dl_outcome.errors);
        state
            .downstream_events
            .extend(dl_outcome.events.into_iter().flatten());
    }

    let pending_overwrite_meta_ups = std::mem::take(&mut state.pending_overwrite_meta_ups);
    if !state.was_cancelled && !pending_overwrite_meta_ups.is_empty() {
        upload_pending_metadata_batch(
            coord,
            task,
            MetaUploadBatchCfg {
                drive,
                acc,
                meta_upload_streams: task.meta_upload_streams,
                meta_upload_cap: task.meta_upload_cap,
                drive_lock_held: ctx.drive_lock_held,
                task_ctrl: ctx.task_ctrl,
                empty_pool_error:
                    "元数据回传跳过：当前网盘没有可用的可写账号（均开启只读锁或仅为查看者）",
                record_sample_actions: false,
            },
            pending_overwrite_meta_ups,
            &mut state.stats,
            Some(&mut state.was_cancelled),
        )
        .await?;
    }

    Ok(())
}

pub(super) async fn execute_deferred_full_sync_local_meta_uploads(
    coord: &SyncCoordinator,
    task: &SyncTask,
    ctx: &FullSyncRunCtx<'_>,
    snapshot: &FullSyncSnapshot,
    state: &mut FullSyncRunState,
) -> Result<()> {
    if ctx.dry_run || state.was_cancelled {
        return Ok(());
    }
    let (Some(ref drive), Some(ref acc)) = (&snapshot.maybe_drive, &snapshot.maybe_acc) else {
        return Ok(());
    };

    let pending_local_meta_ups = std::mem::take(&mut state.pending_local_meta_ups);
    if !state.was_cancelled && !pending_local_meta_ups.is_empty() {
        upload_pending_metadata_batch(
            coord,
            task,
            MetaUploadBatchCfg {
                drive,
                acc,
                meta_upload_streams: task.meta_upload_streams,
                meta_upload_cap: task.meta_upload_cap,
                drive_lock_held: ctx.drive_lock_held,
                task_ctrl: ctx.task_ctrl,
                empty_pool_error:
                    "本地新增元数据回传跳过：当前网盘没有可用的可写账号（均开启只读锁或仅为查看者）",
                record_sample_actions: true,
            },
            pending_local_meta_ups,
            &mut state.stats,
            Some(&mut state.was_cancelled),
        )
        .await?;
    }

    Ok(())
}

/// Shared helper for uploading pending metadata batches (used by both FullTree overwrite
/// uploads and local-only new metadata uploads) and committing uploaded nodes under `drive_locks`.
async fn upload_pending_metadata_batch(
    coord: &SyncCoordinator,
    task: &SyncTask,
    cfg: MetaUploadBatchCfg<'_>,
    items: Vec<MetaUploadItem>,
    stats: &mut SyncExecutionStats,
    was_cancelled: Option<&mut bool>,
) -> Result<()> {
    let (w_accts, w_pkey, w_strat, w_cd) = coord
        .resolve_drive_write_pool(cfg.drive, cfg.acc, None, false)
        .await;
    if w_accts.is_empty() {
        stats.errors.push(cfg.empty_pool_error.to_string());
        return Ok(());
    }
    let up_conc = SyncCoordinator::resolve_meta_upload_streams(
        cfg.meta_upload_streams,
        w_accts.len(),
        cfg.meta_upload_cap,
        items.len(),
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
            items,
            &write_pool,
            MetaUploadOptions {
                concurrency: up_conc,
                use_resumable: false,
                upsert_node_immediately: false,
                control: Some(cfg.task_ctrl.clone()),
            },
        )
        .await;
    if let Some(cancel_flag) = was_cancelled {
        if up_outcome.was_cancelled {
            *cancel_flag = true;
        }
    }
    let mut uploaded_nodes = Vec::with_capacity(up_outcome.uploaded_items.len());
    for (rel_s, up_node) in up_outcome.uploaded_items {
        stats.meta_uploaded += 1;
        if cfg.record_sample_actions && stats.sample_actions.len() < MAX_SAMPLE_ACTIONS {
            stats.sample_actions.push(format!("[上传元数据] {}", rel_s));
        }
        uploaded_nodes.push(up_node);
    }
    for (_rel, err) in up_outcome.errors {
        stats.errors.push(err);
    }
    if !uploaded_nodes.is_empty() {
        let _commit_guard = if !task.drive_id.is_empty() && !cfg.drive_lock_held {
            let lock = coord.lock_for_drive(&task.drive_id);
            Some(lock_mutex_owned_cancellable(lock, Some(cfg.task_ctrl)).await?)
        } else {
            None
        };
        let _ = coord
            .db
            .run_blocking_write(move |db| db.record_self_uploads_and_upsert_nodes(&uploaded_nodes))
            .await;
    }
    Ok(())
}
