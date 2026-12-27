use super::super::{
    IncrementalRunCtx, IncrementalTaskTarget, PlannedIncrementalTask, PreCommitTaskPlanAggregate,
    StagedIncrementalWindow,
};
use crate::engine::overlay::IncrementalApplySnapshot;
use crate::engine::pool::ResolvedReadPool;
use crate::engine::task_apply::TaskDeferredTransferCtx;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::SyncTask;
use anyhow::{bail, Result};
use std::path::PathBuf;

pub(in super::super) async fn cleanup_planned_tasks_staged_downloads(
    planned_tasks: &mut [PlannedIncrementalTask],
) {
    for planned in planned_tasks {
        planned.local_out.cleanup_staged_downloads_async().await;
    }
}

pub(in super::super) async fn plan_incremental_tasks_before_commit(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    window: &StagedIncrementalWindow,
    apply_snapshot: &IncrementalApplySnapshot,
) -> Result<PreCommitTaskPlanAggregate> {
    let mut agg = PreCommitTaskPlanAggregate {
        planned_tasks: Vec::new(),
        pending_approval_batches: Vec::new(),
        uploaded_meta_nodes: Vec::new(),
    };
    if let Err(err) =
        plan_incremental_tasks_before_commit_inner(coord, ctx, window, apply_snapshot, &mut agg)
            .await
    {
        cleanup_planned_tasks_staged_downloads(&mut agg.planned_tasks).await;
        return Err(err);
    }
    Ok(agg)
}

async fn plan_incremental_tasks_before_commit_inner(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    window: &StagedIncrementalWindow,
    apply_snapshot: &IncrementalApplySnapshot,
    agg: &mut PreCommitTaskPlanAggregate,
) -> Result<()> {
    let mut cached_read_pool: Option<ResolvedReadPool> = None;
    let mut contended_tasks: Vec<(SyncTask, Vec<PathBuf>)> = Vec::new();

    // Ready-first pass: plan immediately available tasks without waiting on contended tasks.
    // Never hold one task's `strm_dir_locks` while acquiring another task's lock.
    let effective_ctrl = ctx.ctrl_ref();
    for task in ctx.tasks.iter().cloned() {
        if coord.is_shutting_down() || effective_ctrl.is_some_and(JobControl::is_cancelled) {
            bail!("任务已取消");
        }
        if ctx.dry_run {
            plan_single_incremental_task(
                coord,
                ctx,
                window,
                apply_snapshot,
                IncrementalTaskTarget {
                    task,
                    fs_guard: None,
                    task_roots: Vec::new(),
                },
                &mut cached_read_pool,
                agg,
            )
            .await?;
            continue;
        }
        let task_roots = SyncCoordinator::collect_task_strm_roots(&task);
        if task_roots.is_empty() {
            plan_single_incremental_task(
                coord,
                ctx,
                window,
                apply_snapshot,
                IncrementalTaskTarget {
                    task,
                    fs_guard: None,
                    task_roots,
                },
                &mut cached_read_pool,
                agg,
            )
            .await?;
            continue;
        }
        if let Some(fs_guard) = coord.try_lock_for_strm_dirs(&task_roots) {
            plan_single_incremental_task(
                coord,
                ctx,
                window,
                apply_snapshot,
                IncrementalTaskTarget {
                    task,
                    fs_guard: Some(fs_guard),
                    task_roots,
                },
                &mut cached_read_pool,
                agg,
            )
            .await?;
        } else {
            contended_tasks.push((task, task_roots));
        }
    }

    // Contended pass: await per-task `strm_dir_locks` for remaining tasks one at a time.
    for (task, task_roots) in contended_tasks {
        if coord.is_shutting_down() || effective_ctrl.is_some_and(JobControl::is_cancelled) {
            bail!("任务已取消");
        }
        let fs_guard = coord
            .lock_for_strm_dirs_cancellable(&task_roots, effective_ctrl)
            .await?;
        plan_single_incremental_task(
            coord,
            ctx,
            window,
            apply_snapshot,
            IncrementalTaskTarget {
                task,
                fs_guard: Some(fs_guard),
                task_roots,
            },
            &mut cached_read_pool,
            agg,
        )
        .await?;
    }

    Ok(())
}

async fn plan_single_incremental_task(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    window: &StagedIncrementalWindow,
    apply_snapshot: &IncrementalApplySnapshot,
    target: IncrementalTaskTarget,
    cached_read_pool: &mut Option<ResolvedReadPool>,
    agg: &mut PreCommitTaskPlanAggregate,
) -> Result<()> {
    let IncrementalTaskTarget {
        task,
        fs_guard,
        task_roots,
    } = target;
    let planned = coord
        .plan_task_local_changes_snapshot(
            &task,
            &window.drive,
            &window.resolved_changes,
            apply_snapshot,
            ctx.trigger_source,
            ctx.dry_run,
        )
        .await?;

    // Drop per-task `strm_dir_locks` BEFORE metadata downloads and uploads.
    drop(fs_guard);

    let lock_roots = if !ctx.dry_run && !task_roots.is_empty() {
        Some(task_roots.as_slice())
    } else {
        None
    };
    let (local_out, approval_batches, mut up_nodes) = coord
        .run_task_pre_commit_transfers(
            TaskDeferredTransferCtx {
                task: &task,
                acc: &window.acc,
                drive: &window.drive,
                dry_run: ctx.dry_run,
                lock_roots,
                job_id: ctx.inc_job_id,
                task_ctrl: ctx.effective_ctrl,
            },
            planned,
            cached_read_pool,
        )
        .await?;

    agg.pending_approval_batches.extend(approval_batches);
    agg.uploaded_meta_nodes.append(&mut up_nodes);
    agg.planned_tasks.push(PlannedIncrementalTask {
        task,
        task_roots,
        local_out,
    });
    Ok(())
}
