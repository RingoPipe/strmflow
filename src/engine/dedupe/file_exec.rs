use super::super::SyncCoordinator;
use super::state::{
    is_dedupe_cancelled, DedupeExecutionContext, DedupeGraphState, DedupeRunCtx, PlannedFileOp,
};
use super::{dir_merge, file_plan, prune};
use crate::gdrive::PoolCallCtx;
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::Result;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

/// Acquires an owned semaphore permit while honoring pause/cancel controls.
/// Parks permit-free while paused, races cancellation against permit acquisition,
/// and drops the permit to re-park if a pause arrives during acquisition.
pub(in crate::engine) async fn acquire_permit_cancellable(
    sem: &Arc<Semaphore>,
    control: Option<&JobControl>,
) -> Result<Option<tokio::sync::OwnedSemaphorePermit>> {
    let Some(ctrl) = control else {
        return Ok(Some(sem.clone().acquire_owned().await?));
    };
    loop {
        if ctrl.wait_if_paused_or_cancelled().await {
            return Ok(None);
        }
        let permit = tokio::select! {
            biased;
            _ = ctrl.cancelled() => return Ok(None),
            res = sem.clone().acquire_owned() => res?,
        };
        if ctrl.is_cancelled() {
            drop(permit);
            return Ok(None);
        }
        if ctrl.is_paused() {
            drop(permit);
            continue;
        }
        return Ok(Some(permit));
    }
}

pub(super) async fn execute_dedupe_on_nodes(
    coord: &SyncCoordinator,
    ctx: DedupeExecutionContext<'_>,
) -> Result<(DriveDedupeReport, Vec<RcloneRefreshHint>)> {
    let t0 = Instant::now();
    let DedupeExecutionContext {
        drive,
        mut pool,
        nodes_vec,
        opts,
        control,
        job_id,
    } = ctx;
    pool.eff_conc = pool.eff_conc.max(1);

    if opts.dry_run {
        let drive_bg = drive.clone();
        let opts_bg = opts.clone();
        let dry_ctrl = control.map(|c| {
            let child = Arc::new(JobControl::new());
            c.link_child(&child);
            child
        });
        let (mut report, rclone_hints) = tokio::task::spawn_blocking(move || {
            execute_dedupe_dry_run(&drive_bg, nodes_vec, &opts_bg, dry_ctrl.as_deref())
        })
        .await
        .map_err(|e| anyhow::anyhow!("执行去重预览异常: {}", e))?;
        report.duration_ms = t0.elapsed().as_millis();
        return Ok((report, rclone_hints));
    }

    let drive_bg = drive.clone();
    let opts_bg = opts.clone();
    let mut state =
        tokio::task::spawn_blocking(move || DedupeGraphState::new(&drive_bg, nodes_vec, &opts_bg))
            .await
            .map_err(|e| anyhow::anyhow!("构建去重目录树状态异常: {}", e))?;

    let run_ctx = DedupeRunCtx {
        drive,
        pool: &pool,
        control,
        job_id,
    };

    if opts.merge_duplicate_dirs {
        state = dir_merge::run_dedupe_merge_dirs(coord, &run_ctx, state).await?;
    }

    let opts_bg = opts.clone();
    let plan_ctrl = control.map(|c| {
        let child = Arc::new(JobControl::new());
        c.link_child(&child);
        child
    });
    let (mut state, planned_file_ops) = tokio::task::spawn_blocking(move || {
        let ctrl_ref = plan_ctrl.as_deref();
        let (mut planned_file_ops, planned_removed_ids) =
            file_plan::plan_duplicate_file_ops(&opts_bg, ctrl_ref, &mut state);
        if opts_bg.clean_zero_byte_files && !is_dedupe_cancelled(ctrl_ref) {
            file_plan::plan_standalone_zero_byte_ops(
                &planned_removed_ids,
                &mut planned_file_ops,
                &mut state,
            );
        }
        (state, planned_file_ops)
    })
    .await
    .map_err(|e| anyhow::anyhow!("规划去重文件操作异常: {}", e))?;

    if !planned_file_ops.is_empty() && !is_dedupe_cancelled(control) {
        execute_planned_file_ops(coord, &run_ctx, planned_file_ops, &mut state).await?;
    }

    if opts.clean_empty_dirs {
        state = prune::run_dedupe_prune_empty_dirs(coord, drive, &pool, control, state).await?;
    }

    if is_dedupe_cancelled(control) {
        state.push_action(
            "cancelled",
            drive.drive_name.clone(),
            String::new(),
            "整合任务已手动停止，已完成的操作已保留并同步刷新 Rclone".to_string(),
        );
    }

    let (mut state, remaining_duplicate_groups) = tokio::task::spawn_blocking(move || {
        let count = state.count_remaining_duplicate_groups();
        (state, count)
    })
    .await
    .map_err(|e| anyhow::anyhow!("统计剩余重复分组异常: {}", e))?;
    state.report.remaining_duplicate_groups = remaining_duplicate_groups;
    state.report.duration_ms = t0.elapsed().as_millis();
    Ok((state.report, state.rclone_hints))
}

fn execute_dedupe_dry_run(
    drive: &DriveRecord,
    nodes_vec: Vec<CloudNode>,
    opts: &DriveDedupeOptions,
    control: Option<&JobControl>,
) -> (DriveDedupeReport, Vec<RcloneRefreshHint>) {
    let mut state = DedupeGraphState::new(drive, nodes_vec, opts);

    if opts.merge_duplicate_dirs && !is_dedupe_cancelled(control) {
        dir_merge::run_dedupe_merge_dirs_dry_run(control, &mut state);
    }

    if !is_dedupe_cancelled(control) {
        let (mut planned_file_ops, planned_removed_ids) =
            file_plan::plan_duplicate_file_ops(opts, control, &mut state);
        if opts.clean_zero_byte_files && !is_dedupe_cancelled(control) {
            file_plan::plan_standalone_zero_byte_ops(
                &planned_removed_ids,
                &mut planned_file_ops,
                &mut state,
            );
        }
        for op in planned_file_ops {
            if is_dedupe_cancelled(control) {
                break;
            }
            state.apply_file_op_success(op);
        }
    }

    if opts.clean_empty_dirs && !is_dedupe_cancelled(control) {
        prune::run_dedupe_prune_empty_dirs_dry_run(control, &mut state);
    }

    if is_dedupe_cancelled(control) {
        state.push_action(
            "cancelled",
            drive.drive_name.clone(),
            String::new(),
            "整合任务已手动停止，已完成的操作已保留并同步刷新 Rclone".to_string(),
        );
    }

    state.report.remaining_duplicate_groups = state.count_remaining_duplicate_groups();
    (state.report, state.rclone_hints)
}

async fn execute_planned_file_ops(
    coord: &SyncCoordinator,
    ctx: &DedupeRunCtx<'_>,
    planned_file_ops: Vec<PlannedFileOp>,
    state: &mut DedupeGraphState,
) -> Result<()> {
    let total_ops = planned_file_ops.len();
    let batch_conc = ctx.pool.eff_conc.min(total_ops);
    let w_count = ctx.pool.write_accts.len();
    if let Some(jid) = ctx.job_id {
        coord.update_job_progress(
            jid,
            format!(
                "正在并发处理同名/空文件 0/{}（{} 并发 · {} 可写号）",
                total_ops, batch_conc, w_count
            ),
            0,
            Some(total_ops),
        );
    }

    let sem = Arc::new(Semaphore::new(batch_conc));
    let done_cnt = Arc::new(AtomicUsize::new(0));
    let mut join_set = JoinSet::new();
    let apply_result = |res: Result<(PlannedFileOp, Result<()>), tokio::task::JoinError>,
                        state: &mut DedupeGraphState| {
        let (op, res) = match res {
            Ok(val) => val,
            Err(join_err) => {
                crate::metrics::record_join_error("dedupe_worker", join_err, Some(coord));
                return;
            }
        };
        match res {
            Ok(()) => state.apply_file_op_success(op),
            Err(e) => record_file_op_error(op, &e, state),
        }
    };

    for op in planned_file_ops {
        while let Some(res) = join_set.try_join_next() {
            apply_result(res, state);
        }
        let Some(permit) = acquire_permit_cancellable(&sem, ctx.control).await? else {
            break;
        };
        let hub = coord.gdrive.clone();
        let w_accts = ctx.pool.write_accts.clone();
        let w_pk = ctx.pool.write_pkey.clone();
        let w_strat = ctx.pool.write_strat;
        let w_cd = ctx.pool.write_cd;
        let did = ctx.drive.drive_id.clone();
        let coord_clone = coord.clone();
        let jid_owned = ctx.job_id.map(str::to_string);
        let dc = done_cnt.clone();

        join_set.spawn(async move {
            let _permit = permit;
            let res = match &op {
                PlannedFileOp::Trash { node_id, .. } => {
                    hub.pool()
                        .trash_file_pooled(&w_accts, &w_pk, w_strat, w_cd, &did, node_id)
                        .await
                }
                PlannedFileOp::Rename {
                    node_id, new_name, ..
                } => {
                    hub.pool()
                        .rename_file_pooled(
                            PoolCallCtx {
                                candidates: &w_accts,
                                pool_key: &w_pk,
                                strategy: w_strat,
                                cooldown_base_secs: w_cd,
                            },
                            &did,
                            node_id,
                            new_name,
                        )
                        .await
                }
            };
            let done = dc.fetch_add(1, Ordering::Relaxed) + 1;
            if let Some(ref jid) = jid_owned {
                if done.is_multiple_of(5) || done == total_ops {
                    let msg = format!(
                        "正在并发处理同名/空文件 {}/{}（{} 并发 · {} 可写号）",
                        done, total_ops, batch_conc, w_count
                    );
                    coord_clone.update_job_progress(jid, msg, done, Some(total_ops));
                }
            }
            (op, res)
        });
    }

    while let Some(res) = join_set.join_next().await {
        apply_result(res, state);
    }
    Ok(())
}

fn record_file_op_error(op: PlannedFileOp, err: &anyhow::Error, state: &mut DedupeGraphState) {
    match op {
        PlannedFileOp::Trash {
            node_id,
            fpath,
            err_prefix,
            ..
        } => {
            state.report.errors.push(format!(
                "{} '{}' ({}) 失败: {}",
                err_prefix, fpath, node_id, err
            ));
        }
        PlannedFileOp::Rename {
            node_id,
            fpath,
            new_name,
            ..
        } => {
            state.report.errors.push(format!(
                "重命名冲突文件 '{}' ({}) 为 '{}' 失败: {}",
                fpath, node_id, new_name, err
            ));
        }
    }
}
