use super::super::state::{FullSyncRunCtx, FullSyncRunState};
use crate::engine::incremental::PendingBroadcast;
use crate::engine::locks::lock_mutex_cancellable;
use crate::engine::{CircuitBreakerReason, SyncCoordinator, INCREMENTAL_DELETE_WINDOW_MINS};
use crate::models::{ApprovalBatchKind, PendingApprovalBatch, SyncTask};
use anyhow::Result;
use chrono::Utc;
use std::path::PathBuf;
use uuid::Uuid;

pub(super) async fn evaluate_orphan_delete_guard(
    coord: &SyncCoordinator,
    task: &SyncTask,
    dry_run: bool,
    expected_strm_count: usize,
    stale_strms: &[(PathBuf, PathBuf)],
    state: &mut FullSyncRunState,
) -> Result<Option<(PendingApprovalBatch, CircuitBreakerReason)>> {
    let current_net_deletes = stale_strms.len().saturating_sub(state.stats.strm_created);
    let cb_reason = if dry_run || state.was_cancelled || current_net_deletes == 0 {
        None
    } else {
        let recent_net_deletes = coord.recent_task_delete_count(&task.id).await?;
        let total_existing =
            (expected_strm_count + stale_strms.len()).saturating_add(recent_net_deletes);
        SyncCoordinator::evaluate_circuit_breaker_with_window(
            task.circuit_breaker_enabled,
            task.max_delete_count,
            task.max_delete_ratio,
            current_net_deletes,
            recent_net_deletes,
            INCREMENTAL_DELETE_WINDOW_MINS,
            total_existing,
        )
    };

    let Some(trigger) = cb_reason else {
        return Ok(None);
    };

    let batch = PendingApprovalBatch {
        id: Uuid::new_v4().to_string(),
        kind: ApprovalBatchKind::DeleteCircuitBreaker,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: trigger.message,
        breaker_meta: Some(trigger.meta),
        delete_strm_paths: stale_strms
            .iter()
            .map(|(p, _)| p.to_string_lossy().to_string())
            .collect(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: Vec::new(),
        media_migration_items: Vec::new(),
    };
    state.stats.circuit_breaker_triggered = true;
    state.stats.pending_approval_id = Some(batch.id.clone());
    Ok(Some((batch, trigger.reason)))
}

pub(in crate::engine::full_sync_exec) async fn persist_full_sync_pending_approval(
    coord: &SyncCoordinator,
    task: &SyncTask,
    ctx: &FullSyncRunCtx<'_>,
    batch: PendingApprovalBatch,
    trigger_reason: CircuitBreakerReason,
    state: &mut FullSyncRunState,
) -> Result<()> {
    if !task.drive_id.is_empty() && !ctx.drive_lock_held {
        let lock = coord.lock_for_drive(&task.drive_id);
        let _guard = lock_mutex_cancellable(&lock, Some(ctx.task_ctrl)).await?;
        coord.db.save_pending_approval(&batch).await?;
    } else {
        coord.db.save_pending_approval(&batch).await?;
    }
    crate::metrics::record_circuit_breaker_trigger("full_sync", trigger_reason.as_str());
    state.stats.pending_approval_id = Some(batch.id);
    coord.emit_log("WARN", "DeleteGuard", &batch.reason);
    state.extra_broadcasts.push(PendingBroadcast {
        event_kind: "circuit_breaker".into(),
        title: "StrmFlow 全量同步删除阈值告警".into(),
        body: batch.reason.clone(),
    });
    Ok(())
}
