use super::evaluate::StageCloudMetaItemReq;
use crate::engine::locks::lock_mutex_cancellable;
use crate::engine::{SyncCoordinator, MAX_SAMPLE_ACTIONS};
use crate::job_control::JobControl;
use crate::models::{
    format_oversized_meta_reason, ApprovalBatchKind, MetaDownloadSource, OversizedMetaSummary,
    PendingApprovalBatch, PendingOversizedMetaItem, SyncExecutionStats, SyncTask,
};
use anyhow::Result;
use chrono::Utc;
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

pub(in super::super) async fn build_oversized_meta_approval_batch(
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
    let mut filtered: Vec<PendingOversizedMetaItem> = items
        .into_iter()
        .filter(|item| ignored.get(&item.item_key).copied() != Some(item.file_size))
        .collect();
    if filtered.is_empty() {
        return None;
    }
    filtered.sort_by(|a, b| {
        b.file_size
            .cmp(&a.file_size)
            .then_with(|| a.rel_path.cmp(&b.rel_path))
    });
    filtered.truncate(200);
    let total_bytes: i64 = filtered.iter().map(|i| i.file_size.max(0)).sum();
    let limit_mb = filtered
        .first()
        .map(|i| i.limit_mb)
        .unwrap_or(task.max_meta_size_mb);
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

pub(in super::super) async fn enqueue_oversized_meta_approval_if_needed(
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

pub(super) fn record_oversized_meta_skip(
    req: &StageCloudMetaItemReq<'_>,
    dst: &Path,
    stats: &mut SyncExecutionStats,
    pending_oversized_meta: &mut Vec<PendingOversizedMetaItem>,
) {
    let task = req.task;
    let node = req.node;
    let rel_path = req.rel_path;
    let use_local_mount = task.meta_download_source == MetaDownloadSource::LocalMount
        && !task.local_mount_root.trim().is_empty();
    if !req.dry_run {
        let source = if use_local_mount {
            "local_mount"
        } else {
            "cloud"
        };
        crate::metrics::record_oversized_meta_skipped("incremental", source);
        tracing::warn!(
            task_id = %task.id,
            rel_path = %rel_path,
            file_id = %node.id,
            file_size = node.size,
            limit_mb = task.max_meta_size_mb,
            mode = "incremental",
            source = source,
            "Skipped oversized metadata file"
        );
    }
    stats.meta_oversize_skipped += 1;
    if stats.oversized_meta_items.len() < 200 {
        stats.oversized_meta_items.push(OversizedMetaSummary {
            rel_path: rel_path.to_string(),
            file_size: node.size,
            limit_mb: task.max_meta_size_mb,
        });
    }
    if stats.sample_actions.len() < MAX_SAMPLE_ACTIONS {
        let size_mb = node.size as f64 / (1024.0 * 1024.0);
        stats.sample_actions.push(format!(
            "[跳过超大元数据] {} ({:.1} MB > {} MB)",
            rel_path, size_mb, task.max_meta_size_mb
        ));
    }
    if !req.dry_run && task.oversized_meta_approval_enabled && pending_oversized_meta.len() < 200 {
        pending_oversized_meta.push(PendingOversizedMetaItem {
            item_key: if !node.id.is_empty() {
                node.id.clone()
            } else {
                rel_path.to_string()
            },
            drive_id: node.drive_id.clone(),
            file_id: node.id.clone(),
            rel_path: rel_path.to_string(),
            full_cloud_path: req.full_cp.to_string(),
            dst_path: dst.to_string_lossy().to_string(),
            local_mount_root: task.local_mount_root.clone(),
            use_local_mount,
            file_size: node.size,
            limit_mb: task.max_meta_size_mb,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::record_oversized_meta_skip;
    use crate::engine::full_sync::meta_plan::StageCloudMetaItemReq;
    use crate::models::{CloudNode, MetaDownloadSource, SyncExecutionStats, SyncTask};
    use std::collections::HashSet;
    use std::path::Path;

    fn sample_node(id: &str, size: i64) -> CloudNode {
        CloudNode {
            id: id.to_string(),
            drive_id: "drv-1".to_string(),
            parent_id: "parent-1".to_string(),
            name: "poster.jpg".to_string(),
            mime_type: "image/jpeg".to_string(),
            is_dir: false,
            size,
            md5_checksum: "abc".to_string(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }
    }

    #[test]
    fn record_oversized_meta_skip_enqueues_approval_item_and_uses_rel_path_fallback_key() {
        let task = SyncTask {
            id: "task-1".to_string(),
            max_meta_size_mb: 10,
            oversized_meta_approval_enabled: true,
            meta_download_source: MetaDownloadSource::LocalMount,
            local_mount_root: "/mnt/cloud".to_string(),
            ..Default::default()
        };

        let node = sample_node("", 12 * 1024 * 1024);
        let upload_exts = HashSet::new();
        let req = StageCloudMetaItemReq {
            task: &task,
            node: &node,
            full_cp: "/Movies/poster.jpg",
            rel_path: "Movies/poster.jpg",
            strm_root: Path::new("/strm"),
            upload_exts: &upload_exts,
            planned_delete_files: &[],
            planned_delete_folders: &[],
            planned_delete_strms: &[],
            dry_run: false,
        };
        let mut stats = SyncExecutionStats::default();
        let mut pending = Vec::new();

        record_oversized_meta_skip(
            &req,
            Path::new("/strm/Movies/poster.jpg"),
            &mut stats,
            &mut pending,
        );

        assert_eq!(stats.meta_oversize_skipped, 1);
        assert_eq!(stats.oversized_meta_items.len(), 1);
        assert_eq!(stats.sample_actions.len(), 1);
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].item_key, "Movies/poster.jpg");
        assert!(pending[0].use_local_mount);
    }

    #[test]
    fn record_oversized_meta_skip_skips_pending_queue_on_dry_run() {
        let task = SyncTask {
            id: "task-2".to_string(),
            max_meta_size_mb: 5,
            oversized_meta_approval_enabled: true,
            ..Default::default()
        };

        let node = sample_node("file-123", 8 * 1024 * 1024);
        let upload_exts = HashSet::new();
        let req = StageCloudMetaItemReq {
            task: &task,
            node: &node,
            full_cp: "/Shows/fanart.jpg",
            rel_path: "Shows/fanart.jpg",
            strm_root: Path::new("/strm"),
            upload_exts: &upload_exts,
            planned_delete_files: &[],
            planned_delete_folders: &[],
            planned_delete_strms: &[],
            dry_run: true,
        };
        let mut stats = SyncExecutionStats::default();
        let mut pending = Vec::new();

        record_oversized_meta_skip(
            &req,
            Path::new("/strm/Shows/fanart.jpg"),
            &mut stats,
            &mut pending,
        );

        assert_eq!(stats.meta_oversize_skipped, 1);
        assert_eq!(stats.oversized_meta_items.len(), 1);
        assert!(pending.is_empty());
    }
}
