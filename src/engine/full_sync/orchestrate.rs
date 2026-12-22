use super::tree_refresh::{
    prepare_pre_sync_tree_state, run_with_deferred_tree_outcome, DeferredTreeSyncCtx,
    PreSyncTreeState,
};
use crate::engine::full_sync_exec::{record_full_sync_metrics, FullSyncBodyArgs};
use crate::engine::{ActiveJobGuard, SyncCoordinator};
use crate::job_control::JobControl;
use crate::models::{
    DuplicateStrmPolicy, SyncExecutionStats, SyncTask, SyncTriggerMode, TaskRunJobOutcome,
    TaskRunStartResponse,
};
use anyhow::{anyhow, bail, Result};
use std::sync::Arc;
use std::time::Instant;

#[cfg(test)]
pub(in crate::engine) struct FullSyncLockedReq<'a> {
    pub(in crate::engine) task_id: &'a str,
    pub(in crate::engine) mode: SyncTriggerMode,
    pub(in crate::engine) refresh_cloud_tree_first: bool,
    pub(in crate::engine) dry_run: bool,
    pub(in crate::engine) duplicate_policy: DuplicateStrmPolicy,
    pub(in crate::engine) mode_override: Option<&'a str>,
    pub(in crate::engine) skip_empty_history: bool,
}

pub(super) struct FullSyncCoreArgs<'a> {
    pub(super) task_id: &'a str,
    pub(super) mode: SyncTriggerMode,
    pub(super) refresh_cloud_tree_first: bool,
    pub(super) dry_run: bool,
    pub(super) duplicate_policy: DuplicateStrmPolicy,
    pub(super) mode_override: Option<&'a str>,
    pub(super) skip_empty_history: bool,
    pub(super) existing_job: Option<(String, Arc<JobControl>)>,
}

pub(super) async fn run_task_full_sync_with_policy_and_control(
    coord: &SyncCoordinator,
    task_id: &str,
    mode: SyncTriggerMode,
    refresh_cloud_tree_first: bool,
    dry_run: bool,
    duplicate_policy: DuplicateStrmPolicy,
    parent_ctrl: Option<&JobControl>,
) -> Result<SyncExecutionStats> {
    let t0 = Instant::now();
    let mut task_job_guard = None;
    let run_result: Result<(SyncExecutionStats, bool)> = async {
        if parent_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
            bail!("任务已取消");
        }
        let task_meta = coord
            .db
            .get_task(task_id)
            .await?
            .ok_or_else(|| anyhow!("同步任务 '{}' 不存在", task_id))?;
        let drive_id = task_meta.drive_id.clone();

        let friendly_action = if dry_run {
            "全量演练 (Dry-Run)"
        } else if mode == SyncTriggerMode::FullLocal {
            "本地挂载扫描"
        } else {
            "全量目录树同步"
        };
        let initial_phase = if !drive_id.is_empty() {
            "正在等待网盘操作队列释放..."
        } else {
            "正在准备扫描..."
        };
        let task_job = coord.begin_job(
            "task_sync",
            &task_meta.id,
            &task_meta.name,
            friendly_action,
            initial_phase,
        );
        let ctrl = task_job.control();
        if let Some(p) = parent_ctrl {
            p.link_child(&ctrl);
        }
        let job_ctx = (task_job.id().to_string(), ctrl);
        // Keep the guard alive across metric recording because Drop cancels its JobControl.
        task_job_guard = Some(task_job);

        Box::pin(run_task_full_sync_core_unmetered(
            coord,
            FullSyncCoreArgs {
                task_id,
                mode,
                refresh_cloud_tree_first,
                dry_run,
                duplicate_policy,
                mode_override: None,
                skip_empty_history: false,
                existing_job: Some(job_ctx),
            },
        ))
        .await
    }
    .await;

    let child_ctrl = task_job_guard.as_ref().map(|g| g.control());
    let effective_ctrl = child_ctrl.as_deref().or(parent_ctrl);
    record_full_sync_metrics(
        mode,
        dry_run,
        match &run_result {
            Ok((stats, was_cancelled)) => Ok((stats, *was_cancelled)),
            Err(err) => Err(err),
        },
        effective_ctrl,
        t0.elapsed().as_secs_f64(),
    );
    drop(task_job_guard);

    run_result.map(|(stats, _)| stats)
}

fn task_run_action_label(mode: SyncTriggerMode, dry_run: bool) -> &'static str {
    if dry_run {
        match mode {
            SyncTriggerMode::IncrementalApi | SyncTriggerMode::RealtimeWebhook => {
                "增量演练 (Dry-Run)"
            }
            SyncTriggerMode::FullLocal => "本地扫描演练 (Dry-Run)",
            SyncTriggerMode::FullTree => "全量演练 (Dry-Run)",
        }
    } else {
        match mode {
            SyncTriggerMode::IncrementalApi | SyncTriggerMode::RealtimeWebhook => "增量同步",
            SyncTriggerMode::FullLocal => "本地挂载扫描",
            SyncTriggerMode::FullTree => "全量目录树同步",
        }
    }
}

async fn execute_spawned_task_run(
    coord: SyncCoordinator,
    task_owned: SyncTask,
    mode: SyncTriggerMode,
    refresh_cloud_tree_first: bool,
    dry_run: bool,
    duplicate_policy: DuplicateStrmPolicy,
    task_job_guard: ActiveJobGuard,
) {
    let job_id_bg = task_job_guard.id().to_string();
    let ctrl = task_job_guard.control();
    let t0 = Instant::now();

    let outcome_res: Result<SyncExecutionStats> = match mode {
        SyncTriggerMode::IncrementalApi | SyncTriggerMode::RealtimeWebhook => {
            coord.update_job_progress(&job_id_bg, "正在拉取云端增量变更...", 0, None);
            match coord
                .run_drive_incremental_sync(&task_owned.drive_id, "TaskIncremental", dry_run)
                .await
            {
                Ok(mut list) => {
                    let found = list
                        .iter()
                        .position(|r| r.task_id == task_owned.id)
                        .map(|i| list.remove(i))
                        .unwrap_or_else(|| SyncExecutionStats {
                            task_id: task_owned.id.clone(),
                            task_name: task_owned.name.clone(),
                            mode: "incremental_api".into(),
                            dry_run,
                            sample_actions: vec!["网盘游标无新增变更".into()],
                            ..Default::default()
                        });
                    Ok(found)
                }
                Err(e) => Err(e),
            }
        }
        SyncTriggerMode::FullTree | SyncTriggerMode::FullLocal => {
            let run_result = Box::pin(run_task_full_sync_core_unmetered(
                &coord,
                FullSyncCoreArgs {
                    task_id: &task_owned.id,
                    mode,
                    refresh_cloud_tree_first,
                    dry_run,
                    duplicate_policy,
                    mode_override: None,
                    skip_empty_history: false,
                    existing_job: Some((job_id_bg.clone(), Arc::clone(&ctrl))),
                },
            ))
            .await;

            record_full_sync_metrics(
                mode,
                dry_run,
                match &run_result {
                    Ok((stats, was_cancelled)) => Ok((stats, *was_cancelled)),
                    Err(err) => Err(err),
                },
                Some(ctrl.as_ref()),
                t0.elapsed().as_secs_f64(),
            );
            run_result.map(|(stats, _)| stats)
        }
    };

    let outcome = match outcome_res {
        Ok(stats) => TaskRunJobOutcome {
            job_id: job_id_bg,
            task_id: task_owned.id.clone(),
            task_name: task_owned.name.clone(),
            status: "completed".to_string(),
            stats: Some(stats),
            error: None,
            finished_at: Some(chrono::Utc::now()),
        },
        Err(err) => {
            let msg = err.to_string();
            coord.emit_log(
                "ERROR",
                "TaskSync",
                format!("任务 '{}' 后台执行失败: {}", task_owned.name, msg),
            );
            TaskRunJobOutcome {
                job_id: job_id_bg,
                task_id: task_owned.id.clone(),
                task_name: task_owned.name.clone(),
                status: "failed".to_string(),
                stats: None,
                error: Some(msg),
                finished_at: Some(chrono::Utc::now()),
            }
        }
    };

    coord.record_task_run_outcome(outcome);
    drop(task_job_guard);
}

/// Spawns a sync task execution in the background and immediately returns a `job_id`.
/// Prevents HTTP reverse-proxy timeouts (such as Cloudflare 100s 524) on long-running syncs.
pub(super) fn spawn_task_run(
    coord: &SyncCoordinator,
    task: &SyncTask,
    mode: SyncTriggerMode,
    refresh_cloud_tree_first: bool,
    dry_run: bool,
    duplicate_policy: DuplicateStrmPolicy,
) -> Result<TaskRunStartResponse> {
    let friendly_action = task_run_action_label(mode, dry_run);
    let initial_phase = if !task.drive_id.is_empty() {
        "正在等待网盘操作队列释放..."
    } else {
        "正在准备扫描..."
    };

    let Some(job_guard) = coord.try_begin_unique_job(
        "task_sync",
        &task.id,
        &task.name,
        friendly_action,
        initial_phase,
    ) else {
        if coord.is_shutting_down() {
            bail!("服务正在关闭，无法启动同步任务");
        }
        let existing_id = coord
            .find_active_job_id("task_sync", &task.id)
            .unwrap_or_default();
        return Ok(TaskRunStartResponse {
            started: false,
            job_id: existing_id,
            message: format!("任务 '{}' 已有正在运行的后台同步任务", task.name),
        });
    };

    let job_id = job_guard.id().to_string();
    let coord_bg = coord.clone();
    let task_owned = task.clone();

    let spawned = coord.spawn_background_task(async move {
        execute_spawned_task_run(
            coord_bg,
            task_owned,
            mode,
            refresh_cloud_tree_first,
            dry_run,
            duplicate_policy,
            job_guard,
        )
        .await;
    });

    if !spawned {
        bail!("服务正在关闭，无法启动同步任务");
    }

    Ok(TaskRunStartResponse {
        started: true,
        job_id,
        message: format!(
            "已启动「{}」后台{}，可在顶部进度条查看实时进度或随时停止",
            task.name, friendly_action
        ),
    })
}

pub(super) async fn run_task_full_sync_core_unmetered(
    coord: &SyncCoordinator,
    args: FullSyncCoreArgs<'_>,
) -> Result<(SyncExecutionStats, bool)> {
    let task = coord
        .db
        .get_task(args.task_id)
        .await?
        .ok_or_else(|| anyhow!("同步任务 '{}' 不存在", args.task_id))?;

    let cfg = coord.db.load_config()?;
    if !args.dry_run {
        coord.ensure_task_mount_healthy(&task, &cfg).await?;
    }

    let friendly_action = if args.dry_run {
        "全量演练 (Dry-Run)"
    } else if args.mode == SyncTriggerMode::FullLocal {
        "本地挂载扫描"
    } else if args.mode_override == Some("TreeRebuildReconcile") {
        "建树并发对账"
    } else {
        "全量目录树同步"
    };
    let (_owned_task_job, task_job_id, task_ctrl) =
        if let Some((jid, ctrl)) = args.existing_job.clone() {
            (None, jid, ctrl)
        } else {
            let g = coord.begin_job(
                "task_sync",
                &task.id,
                &task.name,
                friendly_action,
                "正在准备扫描...",
            );
            let jid = g.id().to_string();
            let ctrl = g.control();
            (Some(g), jid, ctrl)
        };

    let PreSyncTreeState {
        pre_sync_tree_notice,
        deferred_tree_outcome,
    } = prepare_pre_sync_tree_state(coord, &task, &args, &task_job_id, &task_ctrl).await?;

    if let Some(outcome) = deferred_tree_outcome {
        return run_with_deferred_tree_outcome(
            coord,
            DeferredTreeSyncCtx {
                task,
                cfg,
                mode: args.mode,
                dry_run: args.dry_run,
                duplicate_policy: args.duplicate_policy,
                mode_override: args.mode_override,
                skip_empty_history: args.skip_empty_history,
                task_job_id,
                task_ctrl,
                pre_sync_tree_notice,
            },
            outcome,
        )
        .await;
    }

    let (stats, pending_downstream, was_cancelled) =
        Box::pin(coord.run_task_full_sync_body_unmetered(FullSyncBodyArgs {
            task,
            cfg,
            mode: args.mode,
            dry_run: args.dry_run,
            duplicate_policy: args.duplicate_policy,
            mode_override: args.mode_override,
            skip_empty_history: args.skip_empty_history,
            existing_job: Some((task_job_id, task_ctrl)),
            pre_sync_tree_notice,
            drive_lock_held: false,
            window_overlay: None,
        }))
        .await?;

    if let Some(pd) = pending_downstream {
        coord.dispatch_pending_downstream(vec![pd]).await;
    }

    Ok((stats, was_cancelled))
}
