use super::file_exec;
use super::prune;
use super::setup::{
    init_dedupe_job_control, load_drive_and_account, load_scoped_dedupe_nodes,
    resolve_dedupe_pools_and_validate,
};
use super::DedupeExecutionContext;
use crate::engine::locks::lock_mutex_cancellable;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::{DriveDedupeOptions, DriveDedupeReport};
use anyhow::{bail, Result};
use std::sync::Arc;

fn total_dedupe_ops(report: &DriveDedupeReport) -> usize {
    report.dirs_merged
        + report.children_moved
        + report.duplicate_dirs_trashed
        + report.identical_files_trashed
        + report.mismatch_files_trashed
        + report.mismatch_files_renamed
        + report.zero_byte_files_trashed
        + report.empty_dirs_trashed
}

fn log_dedupe_summary(coord: &SyncCoordinator, drive_name: &str, report: &DriveDedupeReport) {
    coord.emit_log(
        if report.errors.is_empty() {
            "SUCCESS"
        } else {
            "WARN"
        },
        "Dedupe",
        format!(
            "网盘 '{}' 批量整合完成：合并目录 {}（移动子项 {}，回收空壳 {}），去重一致文件 {}，冲突处理(回收 {}/改名 {}/跳过 {})，回收0B文件 {}，回收空目录 {}，错误 {}，耗时 {}ms",
            drive_name,
            report.dirs_merged,
            report.children_moved,
            report.duplicate_dirs_trashed,
            report.identical_files_trashed,
            report.mismatch_files_trashed,
            report.mismatch_files_renamed,
            report.mismatch_groups_skipped,
            report.zero_byte_files_trashed,
            report.empty_dirs_trashed,
            report.errors.len(),
            report.duration_ms
        ),
    );
}

pub(in crate::engine) async fn reconcile_drive_duplicates_with_job(
    coord: &SyncCoordinator,
    drive_id: &str,
    opts: &DriveDedupeOptions,
    existing_job: Option<(String, Arc<JobControl>)>,
    parent_ctrl: Option<&JobControl>,
) -> Result<DriveDedupeReport> {
    let existing_job = existing_job.map(|(jid, ctrl)| {
        if let Some(p) = parent_ctrl {
            p.link_child(&ctrl);
        }
        (jid, ctrl)
    });
    let pre_lock_ctrl = existing_job
        .as_ref()
        .map(|(_, ctrl)| ctrl.as_ref())
        .or(parent_ctrl);

    let maint_lock = coord.maintenance_lock_for_drive(drive_id);
    let _maint_guard = lock_mutex_cancellable(&maint_lock, pre_lock_ctrl).await?;

    let (drive, acc) = load_drive_and_account(coord, drive_id).await?;
    let pool = resolve_dedupe_pools_and_validate(coord, &drive, &acc, opts).await?;
    let (_owned_dedupe_job, dedupe_job_id, dedupe_ctrl) =
        init_dedupe_job_control(coord, &drive, opts, &pool, existing_job, parent_ctrl);

    if dedupe_ctrl.as_deref().is_some_and(|c| c.is_cancelled()) {
        bail!("任务已取消");
    }

    let nodes_vec = load_scoped_dedupe_nodes(coord, &drive, opts).await?;
    let (mut report, rclone_hints) = file_exec::execute_dedupe_on_nodes(
        coord,
        DedupeExecutionContext {
            drive: &drive,
            pool,
            nodes_vec,
            opts,
            control: dedupe_ctrl.as_deref(),
            job_id: dedupe_job_id.as_deref(),
        },
    )
    .await?;

    if !opts.dry_run {
        let total_ops = total_dedupe_ops(&report);
        log_dedupe_summary(coord, &drive.drive_name, &report);

        let dedupe_cancelled = dedupe_ctrl.as_deref().is_some_and(|c| c.is_cancelled());
        let did_bulk_tree_refresh = total_ops >= 500 && drive.is_team_drive && !dedupe_cancelled;
        let bulk_pending_downstream = if did_bulk_tree_refresh {
            if let Some(ref jid) = dedupe_job_id {
                coord.update_job_progress(
                    jid,
                    format!(
                        "整合完成（{} 项），正在并发刷新目录树并推进增量游标...",
                        total_ops
                    ),
                    total_ops,
                    Some(total_ops),
                );
            }
            coord.emit_log(
                "INFO",
                "Dedupe",
                format!(
                    "网盘 '{}' 本次整合产生 {} 项云端变更，自动并发刷新目录树并对账本地任务后再推进游标...",
                    drive.drive_name, total_ops
                ),
            );
            let stopped_msg = format!(
                "网盘 '{}' 整合后自动刷新游标已手动停止（可手动点一次拉取目录树）",
                drive.drive_name
            );
            let err_prefix = format!(
                "网盘 '{}' 整合后自动刷新游标未完成（可手动点一次拉取目录树）",
                drive.drive_name
            );
            prune::refresh_tree_and_reconcile_after_dedupe(
                coord,
                &drive,
                dedupe_job_id.as_deref(),
                true,
                dedupe_ctrl.as_deref(),
                &stopped_msg,
                &err_prefix,
            )
            .await?
        } else {
            Vec::new()
        };

        drop(_maint_guard);
        if !bulk_pending_downstream.is_empty() {
            coord
                .dispatch_pending_downstream(bulk_pending_downstream)
                .await;
        }
        if !did_bulk_tree_refresh && total_ops > 0 && !coord.is_shutting_down() {
            prune::run_small_dedupe_catchup(coord, &drive).await?;
        }
        if total_ops > 0 {
            prune::notify_dedupe_rclone_hints(coord, &drive.drive_name, &rclone_hints, &mut report)
                .await;
        }
    }

    Ok(report)
}
