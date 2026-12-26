use super::notify::dispatch_pending_downstream;
use crate::engine::incremental::{IncrementalRunCtx, ReconcileOutcome};
use crate::engine::SyncCoordinator;
use crate::models::{DriveRecord, SyncExecutionStats, SyncTask};
use anyhow::{anyhow, bail, Result};
use std::collections::HashSet;

pub(in crate::engine::incremental) async fn reconcile_bulk_shared_drive_mutation(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    trigger_source: &str,
    mutated_count: usize,
) -> Result<ReconcileOutcome> {
    coord.emit_log(
        "INFO",
        trigger_source,
        format!(
            "网盘 '{}' 本次文件管理操作产生 {} 项云端变更，自动并发刷新目录树并对账本地任务后再推进游标...",
            drive.drive_name, mutated_count
        ),
    );
    let sd_guard = coord.shutdown_linked_control();
    let sd_ctrl = Some(sd_guard.control());
    let outcome = coord
        .pull_drive_full_tree_two_phase_with_control(
            &drive.drive_id,
            None,
            false,
            true,
            false,
            sd_ctrl,
        )
        .await?
        .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;
    let cfg = coord.db.load_config()?;
    let tasks: Vec<SyncTask> = coord
        .db
        .list_tasks()
        .await?
        .into_iter()
        .filter(|t| t.enabled && t.drive_id == drive.drive_id)
        .collect();
    let (reconcile_all_ok, reports, pending_downstream) = coord
        .reconcile_tasks_after_tree_rebuild(&drive.drive_id, outcome, tasks.clone(), &cfg, sd_ctrl)
        .await?;
    if !pending_downstream.is_empty() {
        dispatch_pending_downstream(coord, pending_downstream).await;
    }
    if !reconcile_all_ok {
        let mut failed_details: Vec<String> = Vec::new();
        let reported_ids: HashSet<&str> = reports.iter().map(|r| r.task_id.as_str()).collect();
        for task in &tasks {
            if !reported_ids.contains(task.id.as_str()) {
                failed_details.push(format!("任务 '{}' 对账失败", task.name));
            }
        }
        for rep in &reports {
            if !rep.errors.is_empty() {
                failed_details.push(format!(
                    "任务 '{}' 存在 {} 项错误: {}",
                    rep.task_name,
                    rep.errors.len(),
                    rep.errors.join("; ")
                ));
            }
        }
        if failed_details.is_empty() {
            bail!(
                "网盘 '{}' 批量目录树重建后部分任务对账失败",
                drive.drive_name
            );
        }
        bail!(
            "网盘 '{}' 批量目录树重建后 {} 个任务对账失败: {}",
            drive.drive_name,
            failed_details.len(),
            failed_details.join(" | ")
        );
    }
    Ok(ReconcileOutcome::Committed)
}

pub(in crate::engine::incremental) async fn handle_incremental_backlog_overflow(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    drive_name: &str,
    overflow_err: &anyhow::Error,
) -> Result<Vec<SyncExecutionStats>> {
    coord.emit_log(
        "WARN",
        ctx.trigger_source,
        format!(
            "网盘 '{}' 待追平云端变更超过 20,000 条（{}），自动切换为多流并发重建目录树以快速推进游标...",
            drive_name, overflow_err
        ),
    );
    if let Some(jid) = ctx.inc_job_id {
        coord.update_job_progress(
            jid,
            "待追平变更超 2 万条，切换为多流并发重建目录树...".to_string(),
            0,
            None,
        );
    }
    let outcome = coord
        .pull_drive_full_tree_two_phase_with_control(
            ctx.drive_id,
            ctx.inc_job_id,
            false,
            true,
            false,
            ctx.ctrl_ref(),
        )
        .await?
        .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;

    if let Some(jid) = ctx.inc_job_id {
        coord.update_job_progress(
            jid,
            format!("目录树重建完成，正在对账 {} 个任务...", ctx.tasks.len()),
            0,
            None,
        );
    }

    let (_, reconciled, pending_downstream) = coord
        .reconcile_tasks_after_tree_rebuild(
            ctx.drive_id,
            outcome,
            ctx.tasks.to_vec(),
            ctx.cfg,
            ctx.ctrl_ref(),
        )
        .await?;

    if !pending_downstream.is_empty() {
        dispatch_pending_downstream(coord, pending_downstream).await;
    }
    Ok(reconciled)
}
