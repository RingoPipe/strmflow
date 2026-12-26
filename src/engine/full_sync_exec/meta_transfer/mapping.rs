use super::super::super::full_sync::StagedMetaDownloadReq;
use super::super::super::SyncCoordinator;
use super::super::state::{FullSyncRunCtx, FullSyncRunState, FullSyncSnapshot, MetaUploadBatchCfg};
use super::upload::upload_pending_metadata_batch;
use crate::models::SyncTask;
use anyhow::Result;
use std::path::{Path, PathBuf};

pub(super) async fn execute_deferred_full_sync_mapping_meta_transfers(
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
    let Some(ref drive) = snapshot.maybe_drive else {
        return Ok(());
    };
    if !drive.is_openlist() && snapshot.maybe_acc.is_none() {
        return Ok(());
    }

    let pending_meta_dls = std::mem::take(&mut state.pending_meta_dls);
    if !pending_meta_dls.is_empty() {
        if state.cached_read_pool.is_none() {
            state.cached_read_pool = if let Some(ref acc) = snapshot.maybe_acc {
                Some(coord.resolve_drive_read_pool_cached(drive, acc).await)
            } else {
                Some(crate::engine::pool::ResolvedReadPool {
                    accounts: std::sync::Arc::new(Vec::new()),
                    pool_key: String::new(),
                    strategy: crate::models::PoolScheduleStrategy::RoundRobin,
                    cooldown_base_secs: 60,
                })
            };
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
                    drive: Some(drive),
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
        if let Some(ref acc) = snapshot.maybe_acc {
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
    }

    Ok(())
}
