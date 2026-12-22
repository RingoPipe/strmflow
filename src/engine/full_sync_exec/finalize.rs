use super::super::incremental::{PendingBroadcast, PendingTaskDownstream};
use super::super::locks::lock_mutex_owned_cancellable;
use super::super::SyncCoordinator;
use super::state::{FullSyncRunCtx, FullSyncRunState};
use crate::models::*;
use crate::path_utils::norm_slash_path;
use anyhow::Result;
use chrono::Utc;
use std::path::PathBuf;
use std::time::Duration;

pub(super) async fn finalize_full_sync_run(
    coord: &SyncCoordinator,
    task: &mut SyncTask,
    cfg: AppConfig,
    ctx: &FullSyncRunCtx<'_>,
    mut state: FullSyncRunState,
) -> Result<(SyncExecutionStats, Option<PendingTaskDownstream>)> {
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
    let stats = state.stats;
    if !ctx.dry_run && stats.meta_oversize_skipped > 0 && !task.oversized_meta_approval_enabled {
        crate::metrics::record_oversized_meta_action("silent_ignored");
        tracing::info!(
            task_id = %task.id,
            skipped = stats.meta_oversize_skipped,
            limit_mb = task.max_meta_size_mb,
            "Silently ignored oversized metadata files because approval reminders are disabled"
        );
        coord.emit_log(
            "INFO",
            "OversizedMetaGuard",
            format!(
                "任务 '{}' 跳过了 {} 个超过 {} MB 上限的元数据文件（已关闭待办提醒，自动静默忽略）",
                task.name, stats.meta_oversize_skipped, task.max_meta_size_mb
            ),
        );
    }
    if !ctx.dry_run && stats.duplicate_conflicts_skipped > 0 {
        coord.emit_log(
            "WARN",
            "DuplicateGuard",
            format!(
                "任务 '{}' 树同步检测到 {} 个 STRM 位于云端重名目录/重名文件下，已自动跳过生成（请前往「网盘与目录树 → 重名检测与整合」合并后再同步，或按需强制生成）",
                task.name, stats.duplicate_conflicts_skipped
            ),
        );
    }

    if ctx.dry_run {
        return Ok((stats, None));
    }

    let has_effective_activity = stats.strm_created > 0
        || stats.strm_updated > 0
        || stats.strm_deleted > 0
        || stats.folders_fast_deleted > 0
        || stats.meta_downloaded > 0
        || stats.meta_uploaded > 0
        || stats.meta_deleted_or_gc > 0
        || stats.meta_oversize_skipped > 0
        || stats.duplicate_conflicts_skipped > 0
        || stats.circuit_breaker_triggered
        || !stats.errors.is_empty();

    if !ctx.skip_empty_history || has_effective_activity {
        persist_full_sync_status_and_events(coord, task, ctx, state.was_cancelled, &stats).await?;
    }

    let pending_downstream = build_full_sync_downstream(
        coord,
        task,
        cfg,
        &stats,
        state.scanned_roots,
        state.downstream_events,
        state.extra_broadcasts,
    )
    .await;
    Ok((stats, pending_downstream))
}

async fn persist_full_sync_status_and_events(
    coord: &SyncCoordinator,
    task: &mut SyncTask,
    ctx: &FullSyncRunCtx<'_>,
    was_cancelled: bool,
    stats: &SyncExecutionStats,
) -> Result<()> {
    task.last_run_at = Some(Utc::now());
    task.last_status = if was_cancelled {
        format!(
            "{} (已手动停止): +{} / -0 STRM ({}ms)",
            ctx.mode_label, stats.strm_created, stats.duration_ms
        )
    } else if stats.duplicate_conflicts_skipped > 0 {
        format!(
            "{}: +{} / -{} STRM, 跳过重名冲突 {} ({}ms)",
            ctx.mode_label,
            stats.strm_created,
            stats.strm_deleted,
            stats.duplicate_conflicts_skipped,
            stats.duration_ms
        )
    } else {
        format!(
            "{}: +{} / -{} STRM ({}ms)",
            ctx.mode_label, stats.strm_created, stats.strm_deleted, stats.duration_ms
        )
    };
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

async fn build_full_sync_downstream(
    coord: &SyncCoordinator,
    task: &SyncTask,
    cfg: AppConfig,
    stats: &SyncExecutionStats,
    scanned_roots: Vec<(PathBuf, String)>,
    downstream_events: Vec<DownstreamChangeEvent>,
    extra_broadcasts: Vec<PendingBroadcast>,
) -> Option<PendingTaskDownstream> {
    if downstream_events.is_empty() && extra_broadcasts.is_empty() {
        return None;
    }
    let protected_roots: Vec<String> = scanned_roots
        .iter()
        .flat_map(|(r, cp)| [norm_slash_path(&r.to_string_lossy()), norm_slash_path(cp)])
        .collect();
    if !downstream_events.is_empty() {
        coord
            .record_downstream_media_activities(task, &downstream_events, stats.meta_deleted_or_gc)
            .await;
    }
    Some(PendingTaskDownstream {
        cfg,
        task_name: task.name.clone(),
        drive_id: task.drive_id.clone(),
        protected_roots,
        downstream_events,
        broadcast_event: "sync_task".into(),
        broadcast_title: "StrmFlow 同步任务完成".into(),
        stats: stats.clone(),
        extra_broadcasts,
    })
}
