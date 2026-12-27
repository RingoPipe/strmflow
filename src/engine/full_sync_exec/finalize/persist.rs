use super::super::state::FullSyncRunCtx;
use crate::engine::locks::lock_mutex_owned_cancellable;
use crate::engine::SyncCoordinator;
use crate::models::{SyncExecutionStats, SyncTask};
use anyhow::Result;
use chrono::Utc;
use std::time::Duration;

pub(super) fn has_effective_activity(stats: &SyncExecutionStats) -> bool {
    stats.strm_created > 0
        || stats.strm_updated > 0
        || stats.strm_deleted > 0
        || stats.folders_fast_deleted > 0
        || stats.meta_downloaded > 0
        || stats.meta_uploaded > 0
        || stats.meta_deleted_or_gc > 0
        || stats.meta_oversize_skipped > 0
        || stats.duplicate_conflicts_skipped > 0
        || stats.circuit_breaker_triggered
        || !stats.errors.is_empty()
}

fn format_last_status(mode_label: &str, was_cancelled: bool, stats: &SyncExecutionStats) -> String {
    if was_cancelled {
        format!(
            "{} (已手动停止): +{} / -{} STRM ({}ms)",
            mode_label, stats.strm_created, stats.strm_deleted, stats.duration_ms
        )
    } else if stats.duplicate_conflicts_skipped > 0 {
        format!(
            "{}: +{} / -{} STRM, 跳过重名冲突 {} ({}ms)",
            mode_label,
            stats.strm_created,
            stats.strm_deleted,
            stats.duplicate_conflicts_skipped,
            stats.duration_ms
        )
    } else {
        format!(
            "{}: +{} / -{} STRM ({}ms)",
            mode_label, stats.strm_created, stats.strm_deleted, stats.duration_ms
        )
    }
}

pub(super) async fn persist_full_sync_status_and_events(
    coord: &SyncCoordinator,
    task: &mut SyncTask,
    ctx: &FullSyncRunCtx<'_>,
    was_cancelled: bool,
    stats: &SyncExecutionStats,
) -> Result<()> {
    task.last_run_at = Some(Utc::now());
    task.last_status = format_last_status(ctx.mode_label, was_cancelled, stats);
    {
        let _commit_guard = if !task.drive_id.is_empty() && !ctx.drive_lock_held {
            let lock = coord.lock_for_drive(&task.drive_id);
            if was_cancelled {
                tokio::time::timeout(Duration::from_millis(250), lock.lock_owned())
                    .await
                    .ok()
            } else {
                Some(lock_mutex_owned_cancellable(lock, Some(ctx.task_ctrl)).await?)
            }
        } else {
            None
        };
        let task_id = task.id.clone();
        let last_run_at = task.last_run_at;
        let last_status = task.last_status.clone();
        let stats_to_save = stats.clone();
        let _ = coord
            .db
            .run_blocking_write(move |db| {
                let _ = db.update_task_run_status(&task_id, last_run_at, &last_status);
                let _ = db.append_history(&stats_to_save);
                Ok(())
            })
            .await;
    }

    coord.emit_log(
        "SUCCESS",
        "TaskSync",
        format!(
            "任务 '{}' 「{}」完成：+{} / -{} STRM，元数据 +{}/-{}，耗时 {}ms",
            task.name,
            ctx.friendly_action,
            stats.strm_created,
            stats.strm_deleted,
            stats.meta_downloaded,
            stats.meta_deleted_or_gc,
            stats.duration_ms
        ),
    );
    let drive_opt = if task.drive_id.is_empty() {
        None
    } else {
        Some(task.drive_id.clone())
    };
    coord.emit_internal_event(
        "task_completed",
        drive_opt.clone(),
        Some(task.id.clone()),
        serde_json::json!({
            "task_id": task.id,
            "task_name": task.name,
            "mode": ctx.mode_label,
            "strm_created": stats.strm_created,
            "strm_deleted": stats.strm_deleted,
        }),
    );
    if stats.circuit_breaker_triggered {
        coord.emit_internal_event(
            "circuit_breaker_triggered",
            drive_opt,
            Some(task.id.clone()),
            serde_json::json!({
                "task_id": task.id,
                "task_name": task.name,
            }),
        );
    }
    Ok(())
}
