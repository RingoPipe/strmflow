use super::super::super::locks::lock_mutex_cancellable;
use super::super::super::overlay::StagedTreeOverlay;
use super::super::super::{SyncCoordinator, MAX_CONSECUTIVE_TOKEN_DEFERRALS};
use super::super::{
    commit_deferred_window_changes_cas_locked, stage_window_changes, TreeRebuildOutcome,
};
use super::TreeWindowReconcileContext;
use crate::gdrive::DriveChangeEntry;
use crate::job_control::JobControl;
use anyhow::Result;

pub(super) async fn commit_deferred_window_unlocked(
    coord: &SyncCoordinator,
    drive_id: &str,
    outcome: &TreeRebuildOutcome,
    deferred_window_changes: Vec<DriveChangeEntry>,
    ctrl: Option<&JobControl>,
) -> Result<()> {
    if deferred_window_changes.is_empty() && outcome.pending_window_token.is_none() {
        return Ok(());
    }
    let lock = coord.lock_for_drive(drive_id);
    let _guard = lock_mutex_cancellable(&lock, ctrl).await?;
    let _ = commit_deferred_window_changes_cas_locked(
        coord,
        drive_id,
        &outcome.drive.drive_name,
        &outcome.token_before,
        deferred_window_changes,
        outcome.pending_window_token.as_deref(),
    )
    .await?;
    Ok(())
}

pub(super) async fn build_window_overlay_if_matching(
    coord: &SyncCoordinator,
    lock: &tokio::sync::Mutex<()>,
    ctx: &TreeWindowReconcileContext<'_>,
) -> Result<Option<StagedTreeOverlay>> {
    if !ctx.allow_window_commit || ctx.deferred_window_changes.is_empty() {
        return Ok(None);
    }
    let _guard = lock_mutex_cancellable(lock, ctx.parent_ctrl).await?;
    let cur_token = coord
        .db
        .get_drive(ctx.drive_id)
        .await?
        .map(|d| d.start_page_token)
        .unwrap_or_default();
    if cur_token != ctx.expected_token_before {
        return Ok(None);
    }
    let preview_input = ctx.deferred_window_changes.clone();
    let (overlay, _, _, _) = coord
        .db
        .run_blocking(move |db| stage_window_changes(&db, preview_input))
        .await?;
    Ok(Some(overlay))
}

pub(super) async fn finalize_deferred_window_commit(
    coord: &SyncCoordinator,
    lock: &tokio::sync::Mutex<()>,
    ctx: TreeWindowReconcileContext<'_>,
    reconcile_all_ok: bool,
) -> Result<()> {
    if !ctx.allow_window_commit
        || (ctx.deferred_window_changes.is_empty() && ctx.pending_window_token.is_none())
    {
        return Ok(());
    }
    if reconcile_all_ok {
        let _guard = lock_mutex_cancellable(lock, ctx.parent_ctrl).await?;
        let _ = commit_deferred_window_changes_cas_locked(
            coord,
            ctx.drive_id,
            ctx.drive_name,
            ctx.expected_token_before,
            ctx.deferred_window_changes,
            ctx.pending_window_token,
        )
        .await?;
        coord.clear_token_deferral(ctx.drive_id);
        return Ok(());
    }

    let prev_deferrals =
        coord.consecutive_token_deferral_count(ctx.drive_id, ctx.expected_token_before);
    if prev_deferrals >= MAX_CONSECUTIVE_TOKEN_DEFERRALS {
        let _guard = lock_mutex_cancellable(lock, ctx.parent_ctrl).await?;
        let _ = commit_deferred_window_changes_cas_locked(
            coord,
            ctx.drive_id,
            ctx.drive_name,
            ctx.expected_token_before,
            ctx.deferred_window_changes,
            ctx.pending_window_token,
        )
        .await?;
        coord.clear_token_deferral(ctx.drive_id);
        coord.emit_log(
            "ERROR",
            "TreeRebuildReconcile",
            format!(
                "网盘 '{}' 建树窗口期在游标 {} 已连续暂缓 {} 次仍存在对账错误，达到暂缓上限，本次强制提交窗口变更并推进游标至 {} 以防永久阻塞",
                ctx.drive_name,
                ctx.expected_token_before,
                prev_deferrals,
                ctx.pending_window_token.unwrap_or(ctx.expected_token_before)
            ),
        );
    } else {
        let deferral_count = coord.record_token_deferral(ctx.drive_id, ctx.expected_token_before);
        coord.emit_log(
            "WARN",
            "TreeRebuildReconcile",
            format!(
                "网盘 '{}' 建树窗口期部分任务对账失败，暂缓应用窗口变更与推进游标至 {}，待下轮增量自动补齐（游标 {} 已连续暂缓 {}/{} 次）",
                ctx.drive_name,
                ctx.pending_window_token.unwrap_or(ctx.expected_token_before),
                ctx.expected_token_before,
                deferral_count,
                MAX_CONSECUTIVE_TOKEN_DEFERRALS
            ),
        );
    }
    Ok(())
}
