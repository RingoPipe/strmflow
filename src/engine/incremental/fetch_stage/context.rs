use crate::engine::lifecycle::{ActiveJobGuard, ShutdownControlGuard};
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::{anyhow, Result};
use std::sync::Arc;

pub(in crate::engine::incremental) async fn load_initial_incremental_context(
    coord: &SyncCoordinator,
    drive_id: &str,
) -> Result<(DriveRecord, Vec<SyncTask>, AppConfig)> {
    let drive_id_owned = drive_id.to_string();
    let (initial_drive, tasks) = coord
        .db
        .run_blocking(move |db| {
            let initial_drive = db
                .get_drive(&drive_id_owned)?
                .ok_or_else(|| anyhow!("网盘 '{drive_id_owned}' 不存在"))?;
            let tasks: Vec<SyncTask> = db
                .list_tasks()?
                .into_iter()
                .filter(|t| t.enabled && t.drive_id == drive_id_owned)
                .collect();
            Ok((initial_drive, tasks))
        })
        .await?;
    let cfg = coord.db.load_config()?;
    Ok((initial_drive, tasks, cfg))
}

pub(in crate::engine::incremental) async fn check_incremental_mount_health(
    coord: &SyncCoordinator,
    initial_drive: &DriveRecord,
    tasks: &[SyncTask],
    cfg: &AppConfig,
    trigger_source: &str,
) -> Option<Vec<SyncExecutionStats>> {
    let mut mount_err_reports = Vec::new();
    for task in tasks {
        if let Err(e) = coord.ensure_task_mount_healthy(task, cfg).await {
            let mut err_rep = SyncExecutionStats {
                task_id: task.id.clone(),
                task_name: task.name.clone(),
                mode: trigger_source.to_string(),
                dry_run: false,
                ..Default::default()
            };
            err_rep.errors.push(e.to_string());
            mount_err_reports.push(err_rep);
        }
    }
    if mount_err_reports.is_empty() {
        return None;
    }
    coord.emit_log(
        "WARN",
        "MountGuard",
        format!(
            "网盘 '{}' 存在掉盘拦截任务，本次暂不推进游标，待挂载恢复后自动重放",
            initial_drive.drive_name
        ),
    );
    Some(mount_err_reports)
}

pub(in crate::engine::incremental) fn setup_incremental_job(
    coord: &SyncCoordinator,
    initial_drive: &DriveRecord,
    trigger_source: &str,
    dry_run: bool,
    existing_job_id: Option<&str>,
    parent_ctrl: Option<&JobControl>,
) -> (
    Option<ActiveJobGuard>,
    Option<ShutdownControlGuard>,
    Option<String>,
    Option<Arc<JobControl>>,
) {
    // Only surface manual/workflow/task incremental runs in active_jobs (or reuse caller's job_id)
    // so silent sub-second RealtimeWebhook / IntervalPoll updates do not flash the UI banner.
    let show_inc_job = existing_job_id.is_none()
        && matches!(
            trigger_source,
            "ManualIncremental" | "WorkflowIncremental" | "TaskIncremental"
        );
    let inc_job = if show_inc_job {
        let g = coord.begin_job(
            "drive_inc",
            &initial_drive.drive_id,
            &initial_drive.drive_name,
            if dry_run {
                "增量演练"
            } else {
                "增量同步"
            },
            "正在拉取云端增量变更...",
        );
        if let Some(p) = parent_ctrl {
            p.link_child(&g.control());
        }
        Some(g)
    } else {
        None
    };
    let inc_job_id: Option<String> = existing_job_id
        .map(ToString::to_string)
        .or_else(|| inc_job.as_ref().map(|g| g.id().to_string()));
    let mut sd_guard: Option<ShutdownControlGuard> = None;
    let effective_ctrl: Option<Arc<JobControl>> = if let Some(ref g) = inc_job {
        Some(g.control())
    } else if let Some(ctrl) = existing_job_id.and_then(|jid| coord.get_job_control(jid)) {
        if let Some(p) = parent_ctrl {
            p.link_child(&ctrl);
        }
        Some(ctrl)
    } else {
        let guard = coord.shutdown_linked_control();
        let ctrl = guard.control_arc();
        if let Some(p) = parent_ctrl {
            p.link_child(&ctrl);
        }
        sd_guard = Some(guard);
        Some(ctrl)
    };
    if let Some(ref jid) = inc_job_id {
        coord.update_job_progress(jid, "正在拉取云端增量变更...".to_string(), 0, None);
    }
    (inc_job, sd_guard, inc_job_id, effective_ctrl)
}

pub(super) async fn load_drive_and_watch_accounts(
    coord: &SyncCoordinator,
    drive_id: &str,
) -> Result<(DriveRecord, GoogleAccount, GoogleAccount)> {
    let drive_id_owned = drive_id.to_string();
    coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_owned)?
                .ok_or_else(|| anyhow!("网盘 '{drive_id_owned}' 不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("Google 账号 '{}' 不存在", drive.account_id))?;
            let watch_acc = if drive.effective_watch_account_id() != drive.account_id {
                db.get_account(drive.effective_watch_account_id())?
                    .unwrap_or_else(|| acc.clone())
            } else {
                acc.clone()
            };
            Ok((drive, acc, watch_acc))
        })
        .await
}
