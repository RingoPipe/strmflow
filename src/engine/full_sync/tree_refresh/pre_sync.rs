use super::super::orchestrate::FullSyncCoreArgs;
use super::PreSyncTreeState;
use crate::engine::tree_pull::TreeRebuildOutcome;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::{DriveRecord, SyncTask, SyncTriggerMode};
use anyhow::{anyhow, bail, Result};
use std::sync::Arc;

async fn peek_dry_run_tree_staleness(
    coord: &SyncCoordinator,
    drv: &DriveRecord,
    task_ctrl: &JobControl,
) -> Option<String> {
    if task_ctrl.is_cancelled() {
        return None;
    }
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
    let drive = coord.gdrive.drive();
    let fetch_fut = drive.fetch_incremental_changes_with_progress(
        &peek_acc,
        &drv.drive_id,
        drv.is_team_drive,
        &drv.start_page_token,
        Some(3),
        |_, _| {},
    );
    let fetch_res = tokio::select! {
        biased;
        _ = task_ctrl.cancelled() => return None,
        res = fetch_fut => res,
    };
    match fetch_res {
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
    if task_ctrl.is_cancelled() || es.contains("任务已取消") || es.contains("已手动停止")
    {
        bail!("任务已取消");
    }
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

pub(in crate::engine::full_sync) async fn prepare_pre_sync_tree_state(
    coord: &SyncCoordinator,
    task: &SyncTask,
    args: &FullSyncCoreArgs<'_>,
    task_job_id: &str,
    task_ctrl: &Arc<JobControl>,
) -> Result<PreSyncTreeState> {
    if task_ctrl.is_cancelled() {
        bail!("任务已取消");
    }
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
            if !drv.provider_type.capabilities().supports_incremental_cursor {
                if !args.dry_run && drv.total_nodes == 0 {
                    coord.emit_log(
                        "WARN",
                        "TreeHealth",
                        format!(
                            "网盘 '{}' 尚未建立本地目录树，树同步前自动执行全量拉取目录树...",
                            drv.drive_name
                        ),
                    );
                    coord.update_job_progress(
                        task_job_id,
                        "缺少本地目录树，正在拉取全量目录树...".to_string(),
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
                }
            } else if !args.dry_run {
                deferred_tree_outcome =
                    catchup_or_heal_tree_before_sync(coord, task, &drv, task_job_id, task_ctrl)
                        .await?;
            } else if !drv.start_page_token.trim().is_empty() {
                pre_sync_tree_notice =
                    peek_dry_run_tree_staleness(coord, &drv, task_ctrl.as_ref()).await;
            }
        }
    }

    Ok(PreSyncTreeState {
        pre_sync_tree_notice,
        deferred_tree_outcome,
    })
}
