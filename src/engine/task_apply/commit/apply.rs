use super::super::super::incremental::PendingTaskDownstream;
use super::super::super::{SyncCoordinator, MAX_SAMPLE_ACTIONS};
use super::super::deletes::run_blocking_local_deletes;
use super::super::state::{
    CandidateEventSlot, DeferredApprovalTelemetry, LocalDeleteConfig, TaskLocalApplyOutput,
};
use super::super::strm_stage::{
    execute_strm_create_candidates, resolve_meta_candidate_slots, resolve_strm_candidate_slots,
};
use super::downstream::{append_created_or_moved_dir_events, build_task_apply_downstream};
use super::telemetry::build_approval_telemetry;
use crate::models::*;
use anyhow::Result;

/// Local filesystem apply phase (run under per-task `strm_dir_locks` before atomic CAS
/// commit): executes local deletes (unless `skip_local_deletes` is set on a deferred window),
/// then deferred STRM creates, then moves staged metadata downloads into place, and returns
/// actual net STRM deletes plus deferred approval telemetry so the caller only emits approval
/// logs/metrics after SQLite actually persists `pending_approvals`.
pub(in super::super) async fn apply_committed_task_local_changes(
    coord: &SyncCoordinator,
    task: &SyncTask,
    drive: &DriveRecord,
    cfg: &AppConfig,
    dry_run: bool,
    skip_local_deletes: bool,
    mut local_out: TaskLocalApplyOutput,
) -> Result<(
    SyncExecutionStats,
    Option<PendingTaskDownstream>,
    usize,
    Option<DeferredApprovalTelemetry>,
)> {
    let approval_telemetry =
        build_approval_telemetry(task, dry_run, skip_local_deletes, &mut local_out);

    if !skip_local_deletes || local_out.strms_applied_pre_commit {
        if let Some(ref mut staged_batch) = local_out.staged_meta_downloads {
            staged_batch.prune_concurrently_deleted_parents().await?;
        }
    }

    if !skip_local_deletes && local_out.plan.has_local_deletes() {
        let del_res = run_blocking_local_deletes(
            std::mem::take(&mut local_out.plan.pending_folder_deletes),
            std::mem::take(&mut local_out.plan.pending_strm_deletes),
            std::mem::take(&mut local_out.plan.pending_meta_deletes),
            LocalDeleteConfig {
                meta_exts: std::mem::take(&mut local_out.rules.meta_exts),
                protect_subs: task.protect_subtitles_on_delete,
                direct_fastpath: task.direct_folder_delete_fastpath,
                enable_gc: task.enable_paired_orphan_gc,
                clean_empty: task.clean_empty_folders,
                dry_run,
            },
        )
        .await?;

        local_out.stats.folders_fast_deleted = local_out
            .stats
            .folders_fast_deleted
            .saturating_add(del_res.folders_fast_deleted);
        local_out.stats.strm_deleted = local_out
            .stats
            .strm_deleted
            .saturating_add(del_res.strm_deleted);
        local_out.stats.meta_deleted_or_gc = local_out
            .stats
            .meta_deleted_or_gc
            .saturating_add(del_res.meta_deleted_or_gc);
        let sample_room = MAX_SAMPLE_ACTIONS.saturating_sub(local_out.stats.sample_actions.len());
        local_out
            .stats
            .sample_actions
            .extend(del_res.sample_actions.into_iter().take(sample_room));
        local_out.stats.errors.extend(del_res.errors);
        local_out.plan.downstream_events.extend(del_res.events);
    }

    if !skip_local_deletes && !local_out.strms_applied_pre_commit {
        let strm_events = execute_strm_create_candidates(
            dry_run,
            &mut local_out.stats,
            &mut local_out.plan,
            local_out.prevalidated_strms,
        )
        .await?;
        resolve_strm_candidate_slots(&mut local_out.candidate_events, strm_events);
    }

    if let Some(mut staged_batch) = local_out.staged_meta_downloads.take() {
        if skip_local_deletes && !local_out.strms_applied_pre_commit {
            staged_batch.cleanup_async().await;
        } else {
            let dl_outcome =
                SyncCoordinator::commit_staged_meta_downloads(staged_batch, None).await;
            local_out.stats.meta_downloaded += dl_outcome.downloaded;
            local_out.stats.errors.extend(dl_outcome.errors);
            resolve_meta_candidate_slots(&mut local_out.candidate_events, dl_outcome.events);
        }
    }

    for slot in local_out.candidate_events {
        if let CandidateEventSlot::Ready(ev) = slot {
            local_out.plan.downstream_events.push(ev);
        }
    }

    let actual_net_deletes =
        if !dry_run && !skip_local_deletes && !local_out.stats.circuit_breaker_triggered {
            local_out
                .stats
                .strm_deleted
                .saturating_sub(local_out.stats.strm_created)
        } else {
            0
        };

    append_created_or_moved_dir_events(&mut local_out.plan).await?;
    local_out.stats.duration_ms = local_out.t0.elapsed().as_millis();

    let pending_downstream = build_task_apply_downstream(
        coord,
        task,
        drive,
        cfg,
        dry_run,
        &local_out.stats,
        local_out.plan,
    )
    .await;

    Ok((
        local_out.stats,
        pending_downstream,
        actual_net_deletes,
        approval_telemetry,
    ))
}
