use super::super::locks::StrmDirLockGuard;
use super::super::overlay::IncrementalApplySnapshot;
use super::super::pool::ResolvedReadPool;
use super::super::task_apply::TaskDeferredTransferCtx;
use super::super::SyncCoordinator;
use super::{
    IncrementalRunCtx, IncrementalTaskTarget, PlannedIncrementalTask, PreCommitTaskPlanAggregate,
    StagedIncrementalWindow, TaskApplyAggregate,
};
use crate::models::*;
use anyhow::{bail, Result};
use chrono::Utc;
use std::path::PathBuf;

pub(super) async fn plan_incremental_tasks_before_commit(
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
    let mut cached_read_pool: Option<ResolvedReadPool> = None;
    let mut contended_tasks: Vec<(SyncTask, Vec<PathBuf>)> = Vec::new();

    // Ready-first pass: plan immediately available tasks without waiting on contended tasks.
    // Never hold one task's `strm_dir_locks` while acquiring another task's lock.
    let effective_ctrl = ctx.ctrl_ref();
    for task in ctx.tasks.iter().cloned() {
        if effective_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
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
                &mut agg,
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
                &mut agg,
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
                &mut agg,
            )
            .await?;
        } else {
            contended_tasks.push((task, task_roots));
        }
    }

    // Contended pass: await per-task `strm_dir_locks` for remaining tasks one at a time.
    for (task, task_roots) in contended_tasks {
        if effective_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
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
            &mut agg,
        )
        .await?;
    }

    Ok(agg)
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

pub(super) async fn apply_committed_incremental_tasks(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    window: &StagedIncrementalWindow,
    planned_tasks: Vec<PlannedIncrementalTask>,
    skip_local_deletes: bool,
) -> Result<TaskApplyAggregate> {
    let mut agg = TaskApplyAggregate {
        all_reports: Vec::new(),
        pending_downstream: Vec::new(),
        task_updates: Vec::new(),
        delete_events: Vec::new(),
        approval_telemetry: Vec::new(),
    };
    let mut contended_tasks: Vec<PlannedIncrementalTask> = Vec::new();

    for item in planned_tasks {
        if ctx.dry_run || item.task_roots.is_empty() {
            apply_single_committed_incremental_task(
                coord,
                ctx,
                window,
                item,
                skip_local_deletes,
                None,
                &mut agg,
            )
            .await;
            continue;
        }
        if let Some(fs_guard) = coord.try_lock_for_strm_dirs(&item.task_roots) {
            apply_single_committed_incremental_task(
                coord,
                ctx,
                window,
                item,
                skip_local_deletes,
                Some(fs_guard),
                &mut agg,
            )
            .await;
        } else {
            contended_tasks.push(item);
        }
    }

    // Acquire per-task `strm_dir_locks` without holding `drive_locks` to preserve lock ordering.
    for item in contended_tasks {
        let fs_guard = coord.lock_for_strm_dirs(&item.task_roots).await;
        apply_single_committed_incremental_task(
            coord,
            ctx,
            window,
            item,
            skip_local_deletes,
            Some(fs_guard),
            &mut agg,
        )
        .await;
    }

    Ok(agg)
}

pub(super) async fn persist_incremental_task_updates(
    coord: &SyncCoordinator,
    task_updates: Vec<(SyncTask, SyncExecutionStats)>,
    skip_history: bool,
) -> Result<()> {
    if task_updates.is_empty() {
        return Ok(());
    }
    coord
        .db
        .run_blocking_write(move |db| {
            for (task, rep) in &task_updates {
                let _ = db.update_task_run_status(&task.id, task.last_run_at, &task.last_status);
                if !skip_history {
                    let _ = db.append_history(rep);
                }
            }
            Ok(())
        })
        .await
}

async fn apply_single_committed_incremental_task(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    window: &StagedIncrementalWindow,
    item: PlannedIncrementalTask,
    skip_local_deletes: bool,
    fs_guard: Option<StrmDirLockGuard>,
    agg: &mut TaskApplyAggregate,
) {
    let PlannedIncrementalTask {
        mut task,
        local_out,
        ..
    } = item;
    let (rep, pd, actual_net_deletes, approval_telemetry) = match coord
        .apply_committed_task_local_changes(
            &task,
            &window.drive,
            ctx.cfg,
            ctx.dry_run,
            skip_local_deletes,
            local_out,
        )
        .await
    {
        Ok(quad) => quad,
        Err(e) => {
            let err_msg = format!("本地落盘失败: {}", e);
            coord.emit_log(
                "ERROR",
                ctx.trigger_source,
                format!("任务 '{}' {}", task.name, err_msg),
            );
            let mut fallback = SyncExecutionStats {
                task_id: task.id.clone(),
                task_name: task.name.clone(),
                mode: ctx.trigger_source.to_string(),
                dry_run: ctx.dry_run,
                ..Default::default()
            };
            fallback.errors.push(err_msg);
            (fallback, None, 0, None)
        }
    };
    drop(fs_guard);

    if let Some(telemetry) = approval_telemetry {
        agg.approval_telemetry.push(telemetry);
    }

    if actual_net_deletes > 0 {
        agg.delete_events.push(crate::db::IncrementalDeleteEvent {
            task_id: task.id.clone(),
            net_deletes: actual_net_deletes,
            recorded_at: Utc::now().timestamp(),
            window_secs: super::super::INCREMENTAL_DELETE_WINDOW.as_secs() as i64,
        });
    }
    if let Some(pd) = pd {
        agg.pending_downstream.push(pd);
    }
    let has_effective_activity = rep.strm_created > 0
        || rep.strm_updated > 0
        || rep.strm_deleted > 0
        || rep.folders_fast_deleted > 0
        || rep.meta_downloaded > 0
        || rep.meta_uploaded > 0
        || rep.meta_deleted_or_gc > 0
        || rep.duplicate_siblings_spared > 0
        || rep.wash_upgrades_refreshed > 0
        || rep.circuit_breaker_triggered
        || !rep.errors.is_empty();
    if !ctx.dry_run && has_effective_activity {
        task.last_run_at = Some(Utc::now());
        task.last_status = format!(
            "{}: +{} / ~{} / -{} STRM",
            ctx.trigger_source, rep.strm_created, rep.strm_updated, rep.strm_deleted
        );
        agg.task_updates.push((task, rep.clone()));
    }
    agg.all_reports.push(rep);
}
