use super::super::super::locks::StrmDirLockGuard;
use super::super::super::SyncCoordinator;
use super::super::snapshot;
use super::super::state::{FullSyncRunCtx, FullSyncRunState, FullSyncSnapshot};
use super::mapping::execute_deferred_full_sync_mapping_meta_transfers;
use crate::models::{SyncTask, SyncTriggerMode, TaskFolderMapping};
use anyhow::Result;
use std::path::{Path, PathBuf};

pub(in crate::engine::full_sync_exec) struct DeferredMetaPhaseTarget<'a> {
    pub(in crate::engine::full_sync_exec) task: &'a SyncTask,
    pub(in crate::engine::full_sync_exec) base_strm_root: &'a Path,
    pub(in crate::engine::full_sync_exec) task_strm_roots: &'a [PathBuf],
    pub(in crate::engine::full_sync_exec) mappings: &'a [TaskFolderMapping],
}

pub(in crate::engine::full_sync_exec) async fn run_deferred_mapping_meta_phase(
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
