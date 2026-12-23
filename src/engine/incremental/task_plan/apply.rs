use super::super::{
    IncrementalRunCtx, PlannedIncrementalTask, StagedIncrementalWindow, TaskApplyAggregate,
};
use crate::engine::locks::StrmDirLockGuard;
use crate::engine::{SyncCoordinator, INCREMENTAL_DELETE_WINDOW};
use crate::models::SyncExecutionStats;
use anyhow::Result;
use chrono::Utc;

pub(in super::super) async fn apply_committed_incremental_tasks(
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

fn has_effective_incremental_activity(rep: &SyncExecutionStats) -> bool {
    rep.strm_created > 0
        || rep.strm_updated > 0
        || rep.strm_deleted > 0
        || rep.folders_fast_deleted > 0
        || rep.meta_downloaded > 0
        || rep.meta_uploaded > 0
        || rep.meta_deleted_or_gc > 0
        || rep.duplicate_siblings_spared > 0
        || rep.wash_upgrades_refreshed > 0
        || rep.circuit_breaker_triggered
        || !rep.errors.is_empty()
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
            window_secs: INCREMENTAL_DELETE_WINDOW.as_secs() as i64,
        });
    }
    if let Some(pd) = pd {
        agg.pending_downstream.push(pd);
    }
    if !ctx.dry_run && has_effective_incremental_activity(&rep) {
        task.last_run_at = Some(Utc::now());
        task.last_status = format!(
            "{}: +{} / ~{} / -{} STRM",
            ctx.trigger_source, rep.strm_created, rep.strm_updated, rep.strm_deleted
        );
        agg.task_updates.push((task, rep.clone()));
    }
    agg.all_reports.push(rep);
}

#[cfg(test)]
mod tests {
    use super::has_effective_incremental_activity;
    use crate::models::SyncExecutionStats;

    #[test]
    fn effective_incremental_activity_detects_empty_vs_non_empty_stats() {
        let empty = SyncExecutionStats::default();
        assert!(!has_effective_incremental_activity(&empty));

        let cases: Vec<SyncExecutionStats> = vec![
            SyncExecutionStats {
                strm_created: 1,
                ..Default::default()
            },
            SyncExecutionStats {
                strm_updated: 1,
                ..Default::default()
            },
            SyncExecutionStats {
                strm_deleted: 1,
                ..Default::default()
            },
            SyncExecutionStats {
                folders_fast_deleted: 1,
                ..Default::default()
            },
            SyncExecutionStats {
                meta_downloaded: 1,
                ..Default::default()
            },
            SyncExecutionStats {
                meta_uploaded: 1,
                ..Default::default()
            },
            SyncExecutionStats {
                meta_deleted_or_gc: 1,
                ..Default::default()
            },
            SyncExecutionStats {
                duplicate_siblings_spared: 1,
                ..Default::default()
            },
            SyncExecutionStats {
                wash_upgrades_refreshed: 1,
                ..Default::default()
            },
            SyncExecutionStats {
                circuit_breaker_triggered: true,
                ..Default::default()
            },
            SyncExecutionStats {
                errors: vec!["boom".to_string()],
                ..Default::default()
            },
        ];
        for stats in cases {
            assert!(has_effective_incremental_activity(&stats));
        }
    }
}
