use super::super::locks::lock_mutex_owned_cancellable;
use super::super::SyncCoordinator;
use super::snapshot::{
    IncrementalRunCtx, IncrementalSyncOutcome, IncrementalSyncStatus, IncrementalWindowOutcome,
};
use super::{apply_commit, downstream, fetch_stage};
use crate::job_control::JobControl;
use anyhow::{bail, Result};
use std::time::Instant;

fn is_cancelled_error(err: &anyhow::Error) -> bool {
    let msg = err.to_string();
    msg.contains("任务已取消") || msg.contains("已手动停止")
}

pub(super) async fn run_drive_incremental_sync_with_outcome(
    coord: &SyncCoordinator,
    drive_id: &str,
    trigger_source: &str,
    dry_run: bool,
    existing_job_id: Option<&str>,
    parent_ctrl: Option<&JobControl>,
) -> Result<IncrementalSyncOutcome> {
    let t0 = Instant::now();
    tracing::debug!(drive_id, trigger_source, dry_run, "开始执行增量同步编排");
    let result = run_drive_incremental_sync_with_job_inner(
        coord,
        drive_id,
        trigger_source,
        dry_run,
        existing_job_id,
        parent_ctrl,
    )
    .await;

    let elapsed_ms = t0.elapsed().as_millis();
    match &result {
        Ok(sync_out) => {
            tracing::debug!(
                drive_id,
                trigger_source,
                dry_run,
                status = ?sync_out.status,
                reports = sync_out.reports.len(),
                latency_ms = %elapsed_ms,
                "增量同步编排结束"
            );
        }
        Err(err) => {
            tracing::debug!(
                drive_id,
                trigger_source,
                dry_run,
                latency_ms = %elapsed_ms,
                error = %err,
                "增量同步编排返回错误"
            );
        }
    }

    if !dry_run {
        let outcome = match &result {
            Ok(sync_out) => {
                if sync_out.reports.iter().any(|r| !r.errors.is_empty()) {
                    "error"
                } else {
                    "success"
                }
            }
            Err(err) => {
                if parent_ctrl.is_some_and(JobControl::is_cancelled) || is_cancelled_error(err) {
                    "cancelled"
                } else {
                    "error"
                }
            }
        };
        crate::metrics::record_sync_run("incremental", outcome, t0.elapsed().as_secs_f64());
    }

    result
}

async fn run_drive_incremental_sync_with_job_inner(
    coord: &SyncCoordinator,
    drive_id: &str,
    trigger_source: &str,
    dry_run: bool,
    existing_job_id: Option<&str>,
    parent_ctrl: Option<&JobControl>,
) -> Result<IncrementalSyncOutcome> {
    if coord.is_shutting_down() || parent_ctrl.is_some_and(JobControl::is_cancelled) {
        bail!("任务已取消");
    }
    let (initial_drive, tasks, cfg) =
        fetch_stage::load_initial_incremental_context(coord, drive_id).await?;
    if !initial_drive
        .provider_type
        .capabilities()
        .supports_incremental_cursor
    {
        bail!("当前网盘源类型不支持增量游标同步，请使用全量目录树同步");
    }
    if !dry_run {
        if let Some(mount_errs) = fetch_stage::check_incremental_mount_health(
            coord,
            &initial_drive,
            &tasks,
            &cfg,
            trigger_source,
        )
        .await
        {
            return Ok(IncrementalSyncOutcome {
                reports: mount_errs,
                status: IncrementalSyncStatus::MountHealthAborted,
            });
        }
    }
    let (_inc_job, _sd_guard, inc_job_id, effective_ctrl) = fetch_stage::setup_incremental_job(
        coord,
        &initial_drive,
        trigger_source,
        dry_run,
        existing_job_id,
        parent_ctrl,
    );
    let effective_ctrl_ref = effective_ctrl.as_deref();

    // Dry runs never mutate local files or SQLite state and must not acquire exclusive locks.
    let mut inc_guard = if !dry_run {
        let inc_lock = coord.incremental_lock_for_drive(drive_id);
        Some(lock_mutex_owned_cancellable(inc_lock, effective_ctrl_ref).await?)
    } else {
        None
    };
    let lock = coord.lock_for_drive(drive_id);

    let run_ctx = IncrementalRunCtx {
        drive_id,
        tasks: &tasks,
        cfg: &cfg,
        trigger_source,
        dry_run,
        inc_job_id: inc_job_id.as_deref(),
        effective_ctrl: effective_ctrl.as_ref(),
    };

    const MAX_CAS_ATTEMPTS: usize = 3;
    for _attempt in 0..MAX_CAS_ATTEMPTS {
        if effective_ctrl_ref.is_some_and(JobControl::is_cancelled) {
            bail!("任务已取消");
        }
        let window =
            match fetch_stage::fetch_and_stage_incremental_window(coord, &run_ctx, &lock).await? {
                IncrementalWindowOutcome::Retry => continue,
                IncrementalWindowOutcome::Done(reports) => {
                    return Ok(IncrementalSyncOutcome {
                        reports,
                        status: IncrementalSyncStatus::EmptyChanges,
                    });
                }
                IncrementalWindowOutcome::Overflow { drive_name, err } => {
                    // Release `drive_incremental_locks` BEFORE two-phase lockless full-tree pull.
                    drop(inc_guard.take());
                    let reports = downstream::handle_incremental_backlog_overflow(
                        coord,
                        &run_ctx,
                        &drive_name,
                        &err,
                    )
                    .await?;
                    return Ok(IncrementalSyncOutcome {
                        reports,
                        status: IncrementalSyncStatus::Committed,
                    });
                }
                IncrementalWindowOutcome::Ready(w) => *w,
            };

        if let Some(outcome) = apply_commit::execute_incremental_cas_attempt(
            coord,
            &run_ctx,
            &lock,
            &mut inc_guard,
            window,
        )
        .await?
        {
            return Ok(outcome);
        }
    }

    drop(inc_guard.take());
    coord.emit_log(
        "WARN",
        trigger_source,
        format!(
            "网盘 '{}' 增量同步因并发游标更新连续重试 {} 次仍未提交，本次暂缓退出，待下轮同步自动追平",
            initial_drive.drive_name, MAX_CAS_ATTEMPTS
        ),
    );
    Ok(IncrementalSyncOutcome {
        reports: Vec::new(),
        status: IncrementalSyncStatus::CasExhausted,
    })
}
