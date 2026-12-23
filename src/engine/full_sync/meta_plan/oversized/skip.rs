use super::super::evaluate::StageCloudMetaItemReq;
use super::budget::{should_use_local_mount, MAX_OVERSIZED_META_ITEMS};
use super::format::{
    format_oversized_skip_sample_action, oversized_meta_source_label, resolve_oversized_item_key,
};
use crate::engine::MAX_SAMPLE_ACTIONS;
use crate::models::{OversizedMetaSummary, PendingOversizedMetaItem, SyncExecutionStats};
use std::path::Path;

pub(in super::super) fn record_oversized_meta_skip(
    req: &StageCloudMetaItemReq<'_>,
    dst: &Path,
    stats: &mut SyncExecutionStats,
    pending_oversized_meta: &mut Vec<PendingOversizedMetaItem>,
) {
    let task = req.task;
    let node = req.node;
    let rel_path = req.rel_path;
    let use_local_mount = should_use_local_mount(task);
    if !req.dry_run {
        let source = oversized_meta_source_label(use_local_mount);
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
    if stats.oversized_meta_items.len() < MAX_OVERSIZED_META_ITEMS {
        stats.oversized_meta_items.push(OversizedMetaSummary {
            rel_path: rel_path.to_string(),
            file_size: node.size,
            limit_mb: task.max_meta_size_mb,
        });
    }
    if stats.sample_actions.len() < MAX_SAMPLE_ACTIONS {
        stats
            .sample_actions
            .push(format_oversized_skip_sample_action(
                rel_path,
                node.size,
                task.max_meta_size_mb,
            ));
    }
    if !req.dry_run
        && task.oversized_meta_approval_enabled
        && pending_oversized_meta.len() < MAX_OVERSIZED_META_ITEMS
    {
        pending_oversized_meta.push(PendingOversizedMetaItem {
            item_key: resolve_oversized_item_key(&node.id, rel_path),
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
