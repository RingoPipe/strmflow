use super::super::lifecycle::ActiveJobGuard;
use super::super::locks::lock_mutex_cancellable;
use super::super::SyncCoordinator;
use super::{
    downstream, resolve_pass, IncrementalRunCtx, IncrementalWindowOutcome, Pass3ResolvedBatch,
    StagedIncrementalWindow,
};
use crate::gdrive::DriveChangeEntry;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::{anyhow, bail, Result};
use std::sync::Arc;

async fn fetch_changes_cancellable(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    watch_acc: &GoogleAccount,
    base_token: &str,
    ctx: &IncrementalRunCtx<'_>,
) -> Result<(String, Vec<DriveChangeEntry>)> {
    let fetch_fut = fetch_drive_incremental_changes(
        coord,
        drive,
        watch_acc,
        base_token,
        ctx.dry_run,
        ctx.trigger_source,
        ctx.inc_job_id,
    );
    if let Some(c) = ctx.ctrl_ref() {
        if c.is_cancelled() {
            bail!("任务已取消");
        }
        tokio::select! {
            biased;
            _ = c.cancelled() => bail!("任务已取消"),
            res = fetch_fut => res,
        }
    } else {
        fetch_fut.await
    }
}

async fn handle_empty_incremental_window(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    lock: &tokio::sync::Mutex<()>,
    drive_name: &str,
    base_token: &str,
    new_token: &str,
) -> Result<IncrementalWindowOutcome> {
    if !ctx.dry_run && new_token != base_token {
        let _drive_guard = lock_mutex_cancellable(lock, ctx.ctrl_ref()).await?;
        if !advance_empty_incremental_token_cas(coord, ctx.drive_id, base_token, new_token).await? {
            return Ok(IncrementalWindowOutcome::Retry);
        }
    }
    coord.emit_log(
        "INFO",
        ctx.trigger_source,
        format!("网盘 '{}' 无新增变更 (Token={})", drive_name, new_token),
    );
    Ok(IncrementalWindowOutcome::Done(Vec::new()))
}

fn log_pass3_resolution_summary(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    drive_name: &str,
    counts: (usize, usize),
    pass3: &Pass3ResolvedBatch,
    tokens: (&str, &str),
) {
    let (raw_len, coalesced_len) = counts;
    let (base_token, new_token) = tokens;
    coord.emit_log(
        "DEBUG",
        ctx.trigger_source,
        format!(
            "网盘 '{}' 增量解析完成：原始 {} -> 合并 {} -> 生效 {}（孤立 {}，游标 {} -> {}）",
            drive_name,
            raw_len,
            coalesced_len,
            pass3.resolved_changes.len(),
            pass3.orphan_alive_count,
            base_token,
            new_token
        ),
    );
    if pass3.orphan_alive_count > 0 && !ctx.dry_run {
        coord.emit_log(
            "WARN",
            "TreeHealth",
            format!(
                "网盘 '{}' 增量更新在父链回查后仍有 {} 个无法解析的孤儿节点，已暂缓推进 start_page_token 防永久漏同步，建议执行一次「全量拉取目录树」校准",
                drive_name, pass3.orphan_alive_count
            ),
        );
    }
}

pub(super) async fn fetch_and_stage_incremental_window(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    lock: &tokio::sync::Mutex<()>,
) -> Result<IncrementalWindowOutcome> {
    let ctrl = ctx.ctrl_ref();
    let (drive, acc, watch_acc) = {
        let _drive_guard = lock_mutex_cancellable(lock, ctrl).await?;
        load_drive_and_watch_accounts(coord, ctx.drive_id).await?
    };
    let base_token = drive.start_page_token.clone();

    let (new_token, raw_changes) =
        match fetch_changes_cancellable(coord, &drive, &watch_acc, &base_token, ctx).await {
            Ok(pair) => pair,
            Err(e) if e.to_string().contains("INCREMENTAL_BACKLOG_OVERFLOW") => {
                crate::metrics::record_sync_incremental_overflow();
                if ctx.trigger_source == "PreTreeSyncCatchup" {
                    return Err(e);
                }
                return Ok(IncrementalWindowOutcome::Overflow {
                    drive_name: drive.drive_name,
                    err: e,
                });
            }
            Err(e) => return Err(e),
        };

    if raw_changes.is_empty() {
        return handle_empty_incremental_window(
            coord,
            ctx,
            lock,
            &drive.drive_name,
            &base_token,
            &new_token,
        )
        .await;
    }

    let raw_len = raw_changes.len();
    let Some(pass1) = ({
        let _drive_guard = lock_mutex_cancellable(lock, ctrl).await?;
        resolve_pass::stage_incremental_pass1(coord, ctx.drive_id, &base_token, raw_changes).await?
    }) else {
        return Ok(IncrementalWindowOutcome::Retry);
    };
    resolve_pass::report_pass1_progress(
        coord,
        &drive.drive_name,
        ctx.trigger_source,
        ctx.inc_job_id,
        raw_len,
        pass1.coalesced_len,
    );

    let (mut overlay, initial_node_ids) = resolve_pass::backfill_missing_ancestors(
        coord,
        &drive,
        &watch_acc,
        &pass1.staged_alive,
        ctx.dry_run,
        ctrl,
    )
    .await?;
    let Some(pass3) = ({
        let _drive_guard = lock_mutex_cancellable(lock, ctrl).await?;
        resolve_pass::resolve_staged_changes_pass3(
            coord,
            ctx.drive_id,
            &base_token,
            &mut overlay,
            pass1.staged_alive,
            pass1.staged_deleted,
            &initial_node_ids,
        )
        .await?
    }) else {
        return Ok(IncrementalWindowOutcome::Retry);
    };

    let defer_token_advance = pass3.orphan_alive_count > 0;
    log_pass3_resolution_summary(
        coord,
        ctx,
        &drive.drive_name,
        (raw_len, pass1.coalesced_len),
        &pass3,
        (&base_token, &new_token),
    );
    let (rclone_hints, alist_refresh_paths) =
        downstream::collect_refresh_hints(&pass3.resolved_changes);
    let Some(deferred_rclone_alist) = downstream::maybe_run_sync_rclone_barrier(
        coord,
        ctx,
        &base_token,
        &rclone_hints,
        &alist_refresh_paths,
    )
    .await?
    else {
        return Ok(IncrementalWindowOutcome::Retry);
    };

    Ok(IncrementalWindowOutcome::Ready(Box::new(
        StagedIncrementalWindow {
            drive,
            acc,
            base_token,
            new_token,
            overlay,
            resolved_changes: pass3.resolved_changes,
            defer_token_advance,
            rclone_hints,
            alist_refresh_paths,
            deferred_rclone_alist,
        },
    )))
}

pub(super) async fn load_initial_incremental_context(
    coord: &SyncCoordinator,
    drive_id: &str,
) -> Result<(DriveRecord, Vec<SyncTask>, AppConfig)> {
    let drive_id_owned = drive_id.to_string();
    let (initial_drive, tasks) = coord
        .db
        .run_blocking(move |db| {
            let initial_drive = db
                .get_drive(&drive_id_owned)?
                .ok_or_else(|| anyhow!("网盘 '{}' 不存在", drive_id_owned))?;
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

pub(super) async fn check_incremental_mount_health(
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

pub(super) fn setup_incremental_job(
    coord: &SyncCoordinator,
    initial_drive: &DriveRecord,
    trigger_source: &str,
    dry_run: bool,
    existing_job_id: Option<&str>,
    parent_ctrl: Option<&JobControl>,
) -> (
    Option<ActiveJobGuard>,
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
        .map(|s| s.to_string())
        .or_else(|| inc_job.as_ref().map(|g| g.id().to_string()));
    let effective_ctrl: Option<Arc<JobControl>> = if let Some(ref g) = inc_job {
        Some(g.control())
    } else if let Some(ctrl) = existing_job_id.and_then(|jid| coord.get_job_control(jid)) {
        if let Some(p) = parent_ctrl {
            p.link_child(&ctrl);
        }
        Some(ctrl)
    } else if let Some(p) = parent_ctrl {
        let child = Arc::new(JobControl::new());
        p.link_child(&child);
        Some(child)
    } else {
        None
    };
    if let Some(ref jid) = inc_job_id {
        coord.update_job_progress(jid, "正在拉取云端增量变更...".to_string(), 0, None);
    }
    (inc_job, inc_job_id, effective_ctrl)
}

async fn load_drive_and_watch_accounts(
    coord: &SyncCoordinator,
    drive_id: &str,
) -> Result<(DriveRecord, GoogleAccount, GoogleAccount)> {
    let drive_id_owned = drive_id.to_string();
    coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_owned)?
                .ok_or_else(|| anyhow!("网盘 '{}' 不存在", drive_id_owned))?;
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

async fn fetch_drive_incremental_changes(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    watch_acc: &GoogleAccount,
    base_token: &str,
    dry_run: bool,
    trigger_source: &str,
    inc_job_id: Option<&str>,
) -> Result<(String, Vec<DriveChangeEntry>)> {
    // Guard against massive single-threaded `changes.list` backlogs (e.g. >20,000 changes after bulk dedupe/move)
    let max_inc_pages = if !dry_run && drive.is_team_drive {
        Some(20usize)
    } else {
        None
    };
    coord
        .gdrive
        .drive()
        .fetch_incremental_changes_with_progress(
            watch_acc,
            &drive.drive_id,
            drive.is_team_drive,
            base_token,
            max_inc_pages,
            |pages, cnt| {
                report_incremental_fetch_progress(
                    coord,
                    &drive.drive_name,
                    trigger_source,
                    inc_job_id,
                    pages,
                    cnt,
                );
            },
        )
        .await
}

fn report_incremental_fetch_progress(
    coord: &SyncCoordinator,
    drive_name: &str,
    trigger_source: &str,
    inc_job_id: Option<&str>,
    pages: usize,
    cnt: usize,
) {
    if let Some(jid) = inc_job_id {
        coord.update_job_progress(
            jid,
            format!(
                "正在拉取云端增量变更：第 {} 页（累计 {} 条）...",
                pages, cnt
            ),
            cnt,
            None,
        );
    } else if pages == 3 || pages.is_multiple_of(5) {
        coord.emit_log(
            "INFO",
            trigger_source,
            format!(
                "网盘 '{}' 正在追平大量云端变更：已拉取第 {} 页（累计 {} 条）...",
                drive_name, pages, cnt
            ),
        );
    }
}

async fn advance_empty_incremental_token_cas(
    coord: &SyncCoordinator,
    drive_id: &str,
    base_token: &str,
    new_token: &str,
) -> Result<bool> {
    let cur_token = coord
        .db
        .get_drive(drive_id)
        .await?
        .map(|d| d.start_page_token)
        .unwrap_or_default();
    if cur_token != base_token {
        return Ok(false);
    }
    coord
        .db
        .refresh_drive_stats_and_token(drive_id, new_token)
        .await?;
    Ok(true)
}
