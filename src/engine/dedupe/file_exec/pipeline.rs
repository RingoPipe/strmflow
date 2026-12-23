use super::super::state::{
    is_dedupe_cancelled, DedupeExecutionContext, DedupeGraphState, DedupeRunCtx,
};
use super::super::{dir_merge, file_plan, prune};
use super::dry_run::execute_dedupe_dry_run;
use super::ops::execute_planned_file_ops;
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::DriveDedupeReport;
use anyhow::Result;
use std::sync::Arc;
use std::time::Instant;

pub(in crate::engine::dedupe) async fn execute_dedupe_on_nodes(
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
