use crate::engine::full_sync_exec::FullSyncBodyArgs;
use crate::engine::helpers::{has_retryable_apply_errors, should_use_sync_rclone_barrier};
use crate::engine::locks::{lock_mutex_cancellable, sleep_cancellable};
use crate::engine::overlay::StagedTreeOverlay;
use crate::engine::tree_pull::TreeRebuildOutcome;
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::{
    AppConfig, DriveRecord, DuplicateStrmPolicy, SyncExecutionStats, SyncTask, SyncTriggerMode,
};
use anyhow::{anyhow, bail, Result};
use std::sync::Arc;
use std::time::Duration;

use super::orchestrate::FullSyncCoreArgs;

pub(super) struct PreSyncTreeState {
    pub(super) pre_sync_tree_notice: Option<String>,
    pub(super) deferred_tree_outcome: Option<TreeRebuildOutcome>,
}

pub(super) struct DeferredTreeSyncCtx<'a> {
    pub(super) task: SyncTask,
    pub(super) cfg: AppConfig,
    pub(super) mode: SyncTriggerMode,
    pub(super) dry_run: bool,
    pub(super) duplicate_policy: DuplicateStrmPolicy,
    pub(super) mode_override: Option<&'a str>,
    pub(super) skip_empty_history: bool,
    pub(super) task_job_id: String,
    pub(super) task_ctrl: Arc<JobControl>,
    pub(super) pre_sync_tree_notice: Option<String>,
}

async fn peek_dry_run_tree_staleness(coord: &SyncCoordinator, drv: &DriveRecord) -> Option<String> {
    let watch_aid = drv.effective_watch_account_id().to_string();
    let primary_aid = drv.account_id.clone();
    let peek_acc = coord
        .db
        .run_blocking(move |db| {
            Ok(db
                .get_account(&watch_aid)
                .ok()
                .flatten()
                .or_else(|| db.get_account(&primary_aid).ok().flatten()))
        })
        .await
        .ok()
        .flatten()?;
    match coord
        .gdrive
        .drive()
        .fetch_incremental_changes_with_progress(
            &peek_acc,
            &drv.drive_id,
            drv.is_team_drive,
            &drv.start_page_token,
            Some(3),
            |_, _| {},
        )
        .await
    {
        Ok((_, raw_pending)) if !raw_pending.is_empty() => Some(format!(
            "[目录树提示] 云端尚有 {} 条未追平变更；正式执行「树同步」前会自动先增量追平至最新",
            raw_pending.len()
        )),
        Err(e) if e.to_string().contains("INCREMENTAL_BACKLOG_OVERFLOW") => Some(
            "[目录树提示] 云端尚有超过 3,000 条未追平变更；正式执行「树同步」前会自动切换为多流并发重建目录树以快速追平"
                .to_string(),
        ),
        _ => None,
    }
}

async fn catchup_or_heal_tree_before_sync(
    coord: &SyncCoordinator,
    task: &SyncTask,
    drv: &DriveRecord,
    task_job_id: &str,
    task_ctrl: &Arc<JobControl>,
) -> Result<Option<TreeRebuildOutcome>> {
    if drv.total_nodes == 0 || drv.start_page_token.trim().is_empty() {
        coord.emit_log(
            "WARN",
            "TreeHealth",
            format!(
                "网盘 '{}' 缺少目录树或游标，树同步前自动执行全量拉取目录树...",
                drv.drive_name
            ),
        );
        coord.update_job_progress(
            task_job_id,
            "缺少本地目录树，正在并发拉取全量目录树...".to_string(),
            0,
            None,
        );
        let _ = coord
            .pull_drive_full_tree_two_phase_with_control(
                &task.drive_id,
                Some(task_job_id),
                false,
                false,
                false,
                Some(task_ctrl),
            )
            .await?
            .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;
        return Ok(None);
    }

    let Err(e) = Box::pin(coord.run_drive_incremental_sync_with_job(
        &task.drive_id,
        "PreTreeSyncCatchup",
        false,
        Some(task_job_id),
        Some(task_ctrl),
    ))
    .await
    else {
        return Ok(None);
    };

    let es = e.to_string();
    if es.contains("INCREMENTAL_BACKLOG_OVERFLOW") {
        coord.emit_log(
            "WARN",
            "TreeHealth",
            format!(
                "网盘 '{}' 待追平云端变更超过 20,000 条（{}），自动切换为多流并发重建目录树并推进游标...",
                drv.drive_name, es
            ),
        );
        coord.update_job_progress(
            task_job_id,
            "待追平变更超 2 万条，切换为多流并发重建目录树...".to_string(),
            0,
            None,
        );
        let outcome = coord
            .pull_drive_full_tree_two_phase_with_control(
                &task.drive_id,
                Some(task_job_id),
                false,
                true,
                false,
                Some(task_ctrl),
            )
            .await?
            .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;
        return Ok(Some(outcome));
    }
    if es.contains("HTTP 400") || es.contains("HTTP 410") || es.contains("pageToken") {
        coord.emit_log(
            "WARN",
            "TreeHealth",
            format!(
                "网盘 '{}' 增量游标已失效 ({})，自动触发全量拉取目录树自愈...",
                drv.drive_name, es
            ),
        );
        coord.update_job_progress(
            task_job_id,
            "游标已失效，正在并发拉取全量目录树自愈...".to_string(),
            0,
            None,
        );
        let outcome = coord
            .pull_drive_full_tree_two_phase_with_control(
                &task.drive_id,
                Some(task_job_id),
                false,
                true,
                false,
                Some(task_ctrl),
            )
            .await?
            .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;
        return Ok(Some(outcome));
    }

    coord.emit_log(
        "WARN",
        "TreeHealth",
        format!(
            "网盘 '{}' 树同步前置增量追平失败，将继续基于当前本地目录树对账: {}",
            drv.drive_name, es
        ),
    );
    Ok(None)
}

pub(super) async fn prepare_pre_sync_tree_state(
    coord: &SyncCoordinator,
    task: &SyncTask,
    args: &FullSyncCoreArgs<'_>,
    task_job_id: &str,
    task_ctrl: &Arc<JobControl>,
) -> Result<PreSyncTreeState> {
    let mut pre_sync_tree_notice = None;
    let mut deferred_tree_outcome = None;

    if args.mode == SyncTriggerMode::FullTree
        && args.refresh_cloud_tree_first
        && !task.drive_id.is_empty()
    {
        coord.update_job_progress(
            task_job_id,
            "正在并发刷新全量目录树...".to_string(),
            0,
            None,
        );
        let outcome = coord
            .pull_drive_full_tree_two_phase_with_control(
                &task.drive_id,
                Some(task_job_id),
                false,
                !args.dry_run,
                false,
                Some(task_ctrl),
            )
            .await?
            .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;
        if !args.dry_run {
            deferred_tree_outcome = Some(outcome);
        }
    } else if args.mode == SyncTriggerMode::FullTree
        && !args.refresh_cloud_tree_first
        && !task.drive_id.is_empty()
        && args.mode_override != Some("TreeRebuildReconcile")
    {
        // Ensure local SQLite tree is fresh before reconciling.
        if let Ok(Some(drv)) = coord.db.get_drive(&task.drive_id).await {
            if !args.dry_run {
                deferred_tree_outcome =
                    catchup_or_heal_tree_before_sync(coord, task, &drv, task_job_id, task_ctrl)
                        .await?;
            } else if !drv.start_page_token.trim().is_empty() {
                pre_sync_tree_notice = peek_dry_run_tree_staleness(coord, &drv).await;
            }
        }
    }

    Ok(PreSyncTreeState {
        pre_sync_tree_notice,
        deferred_tree_outcome,
    })
}

async fn dispatch_deferred_tree_rclone_barrier(
    coord: &SyncCoordinator,
    task: &SyncTask,
    sibling_tasks: &[SyncTask],
    cfg: &AppConfig,
    rclone_hints: &[RcloneRefreshHint],
    task_ctrl: &Arc<JobControl>,
) -> Result<()> {
    if rclone_hints.is_empty() {
        return Ok(());
    }
    let mut all_drive_tasks = Vec::with_capacity(sibling_tasks.len() + 1);
    all_drive_tasks.push(task.clone());
    all_drive_tasks.extend(sibling_tasks.iter().cloned());
    let need_sync_rclone = should_use_sync_rclone_barrier(&all_drive_tasks, cfg);
    let notify_fut = coord.dispatcher.notify_rclone(
        &cfg.rclone_shared_mappings,
        &cfg.rclone_targets,
        rclone_hints,
        need_sync_rclone,
    );
    let rc_logs = tokio::select! {
        biased;
        _ = task_ctrl.cancelled() => bail!("任务已取消"),
        logs = notify_fut => logs,
    };
    let did_rclone = !rc_logs.is_empty();
    for msg in rc_logs {
        coord.emit_log("INFO", "Rclone", msg);
    }
    if did_rclone && need_sync_rclone && cfg.server.rclone_wait_seconds > 0 {
        sleep_cancellable(
            Duration::from_secs(cfg.server.rclone_wait_seconds.min(120)),
            Some(task_ctrl.as_ref()),
        )
        .await?;
    }
    Ok(())
}

pub(super) async fn run_with_deferred_tree_outcome(
    coord: &SyncCoordinator,
    ctx: DeferredTreeSyncCtx<'_>,
    outcome: TreeRebuildOutcome,
) -> Result<(SyncExecutionStats, bool)> {
    let sibling_tasks: Vec<SyncTask> = coord
        .db
        .list_tasks()
        .await?
        .into_iter()
        .filter(|t| t.enabled && t.drive_id == ctx.task.drive_id && t.id != ctx.task.id)
        .collect();

    dispatch_deferred_tree_rclone_barrier(
        coord,
        &ctx.task,
        &sibling_tasks,
        &ctx.cfg,
        &outcome.rclone_hints,
        &ctx.task_ctrl,
    )
    .await?;

    let mut all_siblings_healthy = true;
    let mut healthy_siblings = Vec::with_capacity(sibling_tasks.len());
    for sibling in sibling_tasks {
        if let Err(e) = coord.ensure_task_mount_healthy(&sibling, &ctx.cfg).await {
            all_siblings_healthy = false;
            coord.emit_log(
                "ERROR",
                "TreeRebuildReconcile",
                format!("同盘任务 '{}' 建树并发对账失败: {}", sibling.name, e),
            );
        } else {
            healthy_siblings.push(sibling);
        }
    }

    let trigger_window_overlay: Option<StagedTreeOverlay> = if all_siblings_healthy
        && !outcome.deferred_window_changes.is_empty()
    {
        let lock = coord.lock_for_drive(&ctx.task.drive_id);
        let _guard = lock_mutex_cancellable(&lock, Some(ctx.task_ctrl.as_ref())).await?;
        let cur_token = coord
            .db
            .get_drive(&ctx.task.drive_id)
            .await?
            .map(|d| d.start_page_token)
            .unwrap_or_default();
        if cur_token == outcome.token_before {
            let preview_input = outcome.deferred_window_changes.clone();
            let (overlay, _, _, _) = coord
                .db
                .run_blocking(move |db| SyncCoordinator::stage_window_changes(&db, preview_input))
                .await?;
            Some(overlay)
        } else {
            None
        }
    } else {
        None
    };

    let drive_id = ctx.task.drive_id.clone();
    let (stats, pending_downstream, was_cancelled) = Box::pin(
        coord.run_task_full_sync_body_unmetered(FullSyncBodyArgs {
            task: ctx.task,
            cfg: ctx.cfg.clone(),
            mode: ctx.mode,
            dry_run: ctx.dry_run,
            duplicate_policy: ctx.duplicate_policy,
            mode_override: ctx.mode_override,
            skip_empty_history: ctx.skip_empty_history,
            existing_job: Some((ctx.task_job_id, ctx.task_ctrl.clone())),
            pre_sync_tree_notice: ctx.pre_sync_tree_notice,
            drive_lock_held: false,
            window_overlay: trigger_window_overlay
                .as_ref()
                .map(|ov| (outcome.token_before.as_str(), ov)),
        }),
    )
    .await?;

    let mut all_downstream = Vec::new();
    if let Some(pd) = pending_downstream {
        all_downstream.push(pd);
    }

    if !was_cancelled {
        let trigger_ok = !has_retryable_apply_errors(&stats);
        let allow_window_commit = all_siblings_healthy && trigger_ok;
        let has_deferred =
            !outcome.deferred_window_changes.is_empty() || outcome.pending_window_token.is_some();
        if !allow_window_commit && has_deferred {
            coord.emit_log(
                "WARN",
                "TreeRebuildReconcile",
                format!(
                    "网盘 '{}' 建树窗口期存在任务失败或挂载校验异常，暂缓应用窗口变更与推进游标至 {}，待下轮增量自动补齐",
                    outcome.drive.drive_name,
                    outcome
                        .pending_window_token
                        .as_deref()
                        .unwrap_or(&outcome.token_before)
                ),
            );
        }
        let (_, mut sibling_downstream) = coord
            .reconcile_tree_rebuild_window_with_control(
                &drive_id,
                &outcome.drive.drive_name,
                &outcome.token_before,
                if allow_window_commit {
                    outcome.deferred_window_changes
                } else {
                    Vec::new()
                },
                if allow_window_commit {
                    outcome.pending_window_token.as_deref()
                } else {
                    None
                },
                healthy_siblings,
                &ctx.cfg,
                allow_window_commit,
                Some(ctx.task_ctrl.as_ref()),
            )
            .await?;
        all_downstream.append(&mut sibling_downstream);
    }

    if !all_downstream.is_empty() {
        coord.dispatch_pending_downstream(all_downstream).await;
    }

    Ok((stats, was_cancelled))
}
