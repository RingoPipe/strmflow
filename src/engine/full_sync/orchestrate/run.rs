use super::super::tree_refresh::{
    prepare_pre_sync_tree_state, run_with_deferred_tree_outcome, DeferredTreeSyncCtx,
    PreSyncTreeState,
};
use super::FullSyncCoreArgs;
use crate::engine::full_sync_exec::{record_full_sync_metrics, FullSyncBodyArgs};
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::{DuplicateStrmPolicy, SyncExecutionStats, SyncTriggerMode};
use anyhow::{anyhow, bail, Result};
use std::time::Instant;

pub(in super::super) async fn run_task_full_sync_with_policy_and_control(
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
        if parent_ctrl.is_some_and(JobControl::is_cancelled) {
            bail!("任务已取消");
        }
        let task_meta = coord
            .db
            .get_task(task_id)
            .await?
            .ok_or_else(|| anyhow!("同步任务 '{task_id}' 不存在"))?;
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

    let child_ctrl = task_job_guard
        .as_ref()
        .map(crate::engine::lifecycle::ActiveJobGuard::control);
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

pub(in super::super) async fn run_task_full_sync_core_unmetered(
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
