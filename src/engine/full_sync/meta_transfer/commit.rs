use super::dispatch::download_meta_to_stage;
use super::reporting::{
    apply_move_results, cleanup_aborted_stage_batch, empty_batch_outcome, StagedMoveResultRow,
};
use super::types::{MetaDownloadBatchOutcome, PendingMetaDl, StagedMetaDownloadReq};
use crate::engine::full_sync::meta_stage::{move_staged_file, StagedMetaDownloadBatch};
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::metadata_transfer::CancelOnDrop;
use crate::models::DownstreamChangeEvent;
use std::sync::Arc;

/// Moves previously staged metadata files into their final target paths and cleans up the
/// staging directory. Caller should hold `strm_dir_locks` when applicable.
pub(in crate::engine::full_sync) async fn commit_staged_meta_downloads(
    mut batch: StagedMetaDownloadBatch,
    ctrl: Option<&JobControl>,
) -> MetaDownloadBatchOutcome {
    let mut final_events: Vec<Option<DownstreamChangeEvent>> = vec![None; batch.orig_len];
    let mut moved_count = 0usize;
    let mut errors = std::mem::take(&mut batch.errors);
    let mut was_cancelled = batch.was_cancelled;
    let ready_moves = std::mem::take(&mut batch.ready_moves);

    // Declare cancel_guard after `batch` so dropping this future cancels in-flight
    // cross-device fallback copies before `batch`'s StageDirGuard::drop runs.
    let (move_ctrl, mut cancel_guard) = match ctrl {
        Some(parent) => {
            let child = Arc::new(JobControl::new());
            parent.link_child(&child);
            let guard = CancelOnDrop::new(Arc::clone(&child));
            (Some(child), Some(guard))
        }
        None => (None, None),
    };

    if !ready_moves.is_empty() {
        let move_ctrl_blocking = move_ctrl.clone();
        let move_results = tokio::task::spawn_blocking(move || {
            ready_moves
                .into_iter()
                .map(|mut mv| {
                    let res = move_staged_file(
                        &mv.staged_path,
                        &mv.final_dst,
                        mv.require_existing_parent,
                        move_ctrl_blocking.as_deref(),
                    );
                    mv.event.local_path = mv.final_dst.to_string_lossy().to_string();
                    StagedMoveResultRow {
                        orig_idx: mv.orig_idx,
                        rel_path: mv.rel_path,
                        final_dst: mv.final_dst,
                        event: mv.event,
                        res,
                    }
                })
                .collect::<Vec<_>>()
        })
        .await;
        match move_results {
            Ok(results) => {
                apply_move_results(
                    results,
                    move_ctrl.as_deref(),
                    &mut moved_count,
                    &mut final_events,
                    &mut was_cancelled,
                    &mut errors,
                );
            }
            Err(e) => {
                errors.push(format!("元数据暂存落盘任务异常: {}", e));
            }
        }
    }

    if let Some(guard) = cancel_guard.as_mut() {
        guard.disarm();
    }
    batch.cleanup_async().await;

    MetaDownloadBatchOutcome {
        was_cancelled,
        downloaded: moved_count,
        events: final_events,
        errors,
    }
}

/// Downloads metadata files into a per-run same-filesystem staging directory outside
/// `strm_dir_locks`, then briefly re-acquires `strm_dir_locks` (when `req.lock_roots` is
/// provided) to atomically rename staged files into their final target paths and removes the
/// staging directory on completion, error, or cancellation.
pub(in crate::engine::full_sync) async fn run_staged_meta_downloads(
    coord: &SyncCoordinator,
    pending_meta_dls: Vec<PendingMetaDl>,
    req: StagedMetaDownloadReq<'_>,
) -> MetaDownloadBatchOutcome {
    if pending_meta_dls.is_empty() {
        return empty_batch_outcome();
    }

    let lock_roots = req.lock_roots;
    let stage_ctrl = Arc::new(JobControl::new());
    if let Some(parent) = req.task_ctrl {
        parent.link_child(&stage_ctrl);
    }
    let stage_req = StagedMetaDownloadReq {
        task_ctrl: Some(&stage_ctrl),
        ..req
    };
    let batch = download_meta_to_stage(coord, pending_meta_dls, stage_req).await;

    if batch.ready_moves.is_empty() {
        let was_cancelled = batch.was_cancelled;
        return cleanup_aborted_stage_batch(batch, was_cancelled).await;
    }

    if stage_ctrl.is_cancelled() {
        return cleanup_aborted_stage_batch(batch, true).await;
    }

    let reacquire_res = match lock_roots {
        Some(roots) if !roots.is_empty() => coord
            .lock_for_strm_dirs_cancellable(roots, Some(stage_ctrl.as_ref()))
            .await
            .map(Some),
        _ => Ok(None),
    };
    match reacquire_res {
        Ok(_fs_guard) => commit_staged_meta_downloads(batch, Some(stage_ctrl.as_ref())).await,
        Err(_) => cleanup_aborted_stage_batch(batch, true).await,
    }
}
