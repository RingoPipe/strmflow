use super::super::state::{FullSyncRunCtx, FullSyncRunState};
use crate::engine::SyncCoordinator;
use crate::models::SyncTask;
use anyhow::Result;

pub(super) async fn handle_post_sync_guards_and_approvals(
    coord: &SyncCoordinator,
    task: &SyncTask,
    ctx: &FullSyncRunCtx<'_>,
    state: &mut FullSyncRunState,
) -> Result<()> {
    if !ctx.dry_run && !state.was_cancelled && !state.pending_oversized_meta.is_empty() {
        let pending_items = std::mem::take(&mut state.pending_oversized_meta);
        if let Some(batch_id) = coord
            .enqueue_oversized_meta_approval_if_needed(
                task,
                pending_items,
                ctx.dry_run,
                ctx.drive_lock_held,
                Some(ctx.task_ctrl),
            )
            .await?
        {
            if state.stats.pending_approval_id.is_none() {
                state.stats.pending_approval_id = Some(batch_id);
            }
        }
    }

    if !ctx.dry_run
        && state.stats.meta_oversize_skipped > 0
        && !task.oversized_meta_approval_enabled
    {
        crate::metrics::record_oversized_meta_action("silent_ignored");
        tracing::info!(
            task_id = %task.id,
            skipped = state.stats.meta_oversize_skipped,
            limit_mb = task.max_meta_size_mb,
            "Silently ignored oversized metadata files because approval reminders are disabled"
        );
        coord.emit_log(
            "INFO",
            "OversizedMetaGuard",
            format!(
                "任务 '{}' 跳过了 {} 个超过 {} MB 上限的元数据文件（已关闭待办提醒，自动静默忽略）",
                task.name, state.stats.meta_oversize_skipped, task.max_meta_size_mb
            ),
        );
    }

    if !ctx.dry_run && state.stats.duplicate_conflicts_skipped > 0 {
        coord.emit_log(
            "WARN",
            "DuplicateGuard",
            format!(
                "任务 '{}' 树同步检测到 {} 个 STRM 位于云端重名目录/重名文件下，已自动跳过生成（请前往「网盘与目录树 → 重名检测与整合」合并后再同步，或按需强制生成）",
                task.name, state.stats.duplicate_conflicts_skipped
            ),
        );
    }

    Ok(())
}
