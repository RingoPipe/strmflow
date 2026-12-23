use super::budget::{filter_and_cap_approval_items, summarize_approval_budget};
use crate::engine::locks::lock_mutex_cancellable;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::{
    format_oversized_meta_reason, ApprovalBatchKind, PendingApprovalBatch,
    PendingOversizedMetaItem, SyncTask,
};
use anyhow::Result;
use chrono::Utc;
use std::sync::Arc;
use uuid::Uuid;

pub(in super::super::super) async fn build_oversized_meta_approval_batch(
    coord: &SyncCoordinator,
    task: &SyncTask,
    items: Vec<PendingOversizedMetaItem>,
    dry_run: bool,
) -> Option<PendingApprovalBatch> {
    if dry_run || !task.oversized_meta_approval_enabled || items.is_empty() {
        return None;
    }
    let ignored = coord
        .db
        .list_ignored_oversized_meta(&task.id)
        .await
        .unwrap_or_default();
    let filtered = filter_and_cap_approval_items(items, &ignored);
    if filtered.is_empty() {
        return None;
    }
    let (total_bytes, limit_mb) = summarize_approval_budget(&filtered, task.max_meta_size_mb);
    Some(PendingApprovalBatch {
        id: Uuid::new_v4().to_string(),
        kind: ApprovalBatchKind::OversizedMeta,
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        created_at: Utc::now(),
        reason: format_oversized_meta_reason(filtered.len(), total_bytes, limit_mb),
        breaker_meta: None,
        delete_strm_paths: Vec::new(),
        delete_folder_paths: Vec::new(),
        delete_meta_paths: Vec::new(),
        oversized_meta_items: filtered,
        media_migration_items: Vec::new(),
    })
}

pub(in super::super::super) async fn enqueue_oversized_meta_approval_if_needed(
    coord: &SyncCoordinator,
    task: &SyncTask,
    items: Vec<PendingOversizedMetaItem>,
    dry_run: bool,
    drive_lock_held: bool,
    task_ctrl: Option<&Arc<JobControl>>,
) -> Result<Option<String>> {
    let Some(batch) = build_oversized_meta_approval_batch(coord, task, items, dry_run).await else {
        return Ok(None);
    };
    if !task.drive_id.is_empty() && !drive_lock_held {
        let lock = coord.lock_for_drive(&task.drive_id);
        let _guard = lock_mutex_cancellable(&lock, task_ctrl.map(|v| &**v)).await?;
        coord.db.save_pending_approval(&batch).await?;
    } else {
        coord.db.save_pending_approval(&batch).await?;
    }
    crate::metrics::record_oversized_meta_action("enqueued");
    tracing::warn!(
        task_id = %task.id,
        batch_id = %batch.id,
        item_count = batch.oversized_meta_items.len(),
        limit_mb = task.max_meta_size_mb,
        "Enqueued oversized metadata approval batch"
    );
    coord.emit_log("WARN", "OversizedMetaGuard", &batch.reason);
    Ok(Some(batch.id))
}
