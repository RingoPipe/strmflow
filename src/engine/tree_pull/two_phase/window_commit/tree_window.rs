use super::staging::{apply_or_stage_window_fetch_result, WindowCommitState};
use crate::engine::tree_pull::TreeRebuildOutcome;
use crate::engine::SyncCoordinator;
use crate::gdrive::DriveChangeEntry;
use crate::models::DriveRecord;
use anyhow::{anyhow, Result};
use std::time::Instant;

/// Caller MUST hold `coord.lock_for_drive(&drive.drive_id)`.
/// Verifies `start_page_token == token_before` (CAS) before staging or committing window changes
/// fetched outside `drive_locks`, preventing stale window catch-up from regressing a cursor
/// already advanced by a concurrent sync.
pub(in crate::engine::tree_pull) async fn commit_tree_pull_window_locked(
    coord: &SyncCoordinator,
    drive: DriveRecord,
    t0: Instant,
    token_before: String,
    defer_window_token: bool,
    window_fetch_res: Result<(String, Vec<DriveChangeEntry>)>,
) -> Result<TreeRebuildOutcome> {
    let cur_drive = coord
        .db
        .get_drive(&drive.drive_id)
        .await?
        .ok_or_else(|| anyhow!("增量追赶期间网盘 '{}' 已被删除", drive.drive_id))?;

    let state = if cur_drive.start_page_token != token_before {
        coord.emit_log(
            "INFO",
            "TreeSync",
            format!(
                "网盘 '{}' 建树窗口期游标已被并发同步推进 ({} -> {})，跳过重复窗口提交",
                cur_drive.drive_name, token_before, cur_drive.start_page_token
            ),
        );
        WindowCommitState::default()
    } else {
        apply_or_stage_window_fetch_result(
            coord,
            &drive,
            &token_before,
            defer_window_token,
            window_fetch_res,
        )
        .await?
    };

    let updated = coord
        .db
        .get_drive(&drive.drive_id)
        .await?
        .ok_or_else(|| anyhow!("保存后未找到网盘记录"))?;

    coord.emit_log(
        "SUCCESS",
        "TreeSync",
        format!(
            "网盘 '{}' 目录树更新完成：{} 节点，窗口期并发变更 {} 条，耗时 {:.2}s，Token={}",
            updated.drive_name,
            updated.total_nodes,
            state.window_change_count,
            t0.elapsed().as_secs_f64(),
            updated.start_page_token
        ),
    );

    Ok(TreeRebuildOutcome {
        drive: updated,
        token_before,
        window_change_count: state.window_change_count,
        needs_reconcile: false,
        rclone_hints: state.rclone_hints,
        changed_paths: state.changed_paths,
        has_unresolved_delete: state.has_unresolved_delete,
        pending_window_token: state.pending_window_token,
        deferred_window_changes: state.deferred_window_changes,
    })
}
