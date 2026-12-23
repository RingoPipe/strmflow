use crate::engine::helpers::count_retryable_apply_errors;
use crate::engine::incremental::{IncrementalRunCtx, StagedIncrementalWindow, TaskApplyAggregate};
use crate::engine::{SyncCoordinator, MAX_CONSECUTIVE_TOKEN_DEFERRALS};
use crate::models::SyncExecutionStats;

pub(super) struct DeferralDecision {
    pub(super) force_advance_on_cap: bool,
    pub(super) prev_deferrals: usize,
    pub(super) retryable_apply_errors: usize,
    pub(super) suppress_deferred_retry_side_effects: bool,
}

pub(super) fn strip_unpersisted_deferred_approvals(agg: &mut TaskApplyAggregate) {
    // Pending approval batches are discarded when deferring cursor advance; strip
    // unpersisted approval IDs and alert broadcasts so history and notifications stay
    // consistent with SQLite `pending_approvals`.
    for rep in &mut agg.all_reports {
        rep.pending_approval_id = None;
    }
    for (_, rep) in &mut agg.task_updates {
        rep.pending_approval_id = None;
    }
    for pd in &mut agg.pending_downstream {
        pd.extra_broadcasts.clear();
        pd.stats.pending_approval_id = None;
    }
    agg.pending_downstream
        .retain(|pd| !pd.downstream_events.is_empty());
}

pub(super) fn log_and_record_deferral_outcome(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    window: &StagedIncrementalWindow,
    force_advance_on_cap: bool,
    prev_deferrals: usize,
    retryable_apply_errors: usize,
) {
    if force_advance_on_cap {
        coord.clear_token_deferral(ctx.drive_id);
        coord.emit_log(
            "ERROR",
            ctx.trigger_source,
            format!(
                "网盘 '{}' 在游标 {} 已连续暂缓 {} 次仍存在 {} 项错误或未解析孤儿节点，达到暂缓上限，本次强制提交目录树变更并推进游标至 {} 以防永久阻塞（请排查失败文件并按需执行全量对账）",
                window.drive.drive_name,
                window.base_token,
                prev_deferrals,
                retryable_apply_errors,
                window.new_token
            ),
        );
    } else if window.defer_token_advance {
        let deferral_count = coord.record_token_deferral(ctx.drive_id, &window.base_token);
        let repeat_note = if deferral_count >= 2 {
            format!(
                "（同一游标 {} 已连续暂缓 {} 次，上限 {} 次）",
                window.base_token, deferral_count, MAX_CONSECUTIVE_TOKEN_DEFERRALS
            )
        } else {
            String::new()
        };
        coord.emit_log(
            "WARN",
            ctx.trigger_source,
            format!(
                "网盘 '{}' 本轮增量同步存在 {} 项可重试错误或未解析孤儿节点，已暂缓推进游标与提交目录树变更，保持在 {} 等待下轮重试{}",
                window.drive.drive_name,
                retryable_apply_errors,
                window.base_token,
                repeat_note
            ),
        );
    } else {
        coord.clear_token_deferral(ctx.drive_id);
    }
}

pub(super) fn evaluate_post_apply_deferral(
    dry_run: bool,
    window: &mut StagedIncrementalWindow,
    pre_commit_retryable_errors: usize,
    prev_deferrals: usize,
    mut force_advance_on_cap: bool,
    reports: &[SyncExecutionStats],
) -> DeferralDecision {
    let post_apply_retryable_errors: usize = reports.iter().map(count_retryable_apply_errors).sum();
    let new_post_apply_retryable_errors =
        post_apply_retryable_errors.saturating_sub(pre_commit_retryable_errors);
    if !dry_run && new_post_apply_retryable_errors > 0 && !force_advance_on_cap {
        if prev_deferrals >= MAX_CONSECUTIVE_TOKEN_DEFERRALS {
            force_advance_on_cap = true;
            window.defer_token_advance = false;
        } else {
            window.defer_token_advance = true;
        }
    }
    let suppress_deferred_retry_side_effects =
        !dry_run && window.defer_token_advance && prev_deferrals >= 1;
    DeferralDecision {
        force_advance_on_cap,
        prev_deferrals,
        retryable_apply_errors: post_apply_retryable_errors,
        suppress_deferred_retry_side_effects,
    }
}
