use super::super::state::{DedupeGraphState, DedupeRunCtx, PlannedFileOp};
use super::permit::acquire_permit_cancellable;
use crate::engine::SyncCoordinator;
use crate::gdrive::PoolCallCtx;
use anyhow::Result;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

pub(super) async fn execute_planned_file_ops(
    coord: &SyncCoordinator,
    ctx: &DedupeRunCtx<'_>,
    planned_file_ops: Vec<PlannedFileOp>,
    state: &mut DedupeGraphState,
) -> Result<()> {
    let total_ops = planned_file_ops.len();
    if total_ops == 0 {
        return Ok(());
    }
    let batch_conc = ctx.pool.eff_conc.min(total_ops).max(1);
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
                state
                    .report
                    .errors
                    .push(format!("同名/空文件处理工作线程异常: {}", join_err));
                crate::metrics::record_join_error("dedupe_worker", join_err, Some(coord));
                return;
            }
        };
        match res {
            Ok(()) => state.apply_file_op_success(op),
            Err(e) => record_file_op_error(op, &e, state),
        }
    };

    let w_pk_shared: Arc<str> = Arc::from(ctx.pool.write_pkey.as_str());
    let did_shared: Arc<str> = Arc::from(ctx.drive.drive_id.as_str());
    let jid_shared: Option<Arc<str>> = ctx.job_id.map(Arc::from);

    for op in planned_file_ops {
        while let Some(res) = join_set.try_join_next() {
            apply_result(res, state);
        }
        let Some(permit) = acquire_permit_cancellable(&sem, ctx.control).await? else {
            break;
        };
        let hub = coord.gdrive.clone();
        let w_accts = ctx.pool.write_accts.clone();
        let w_pk = Arc::clone(&w_pk_shared);
        let w_strat = ctx.pool.write_strat;
        let w_cd = ctx.pool.write_cd;
        let did = Arc::clone(&did_shared);
        let coord_clone = coord.clone();
        let jid_owned = jid_shared.clone();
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
