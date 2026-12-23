use super::super::super::full_sync::PendingMetaDl;
use super::super::super::SyncCoordinator;
use super::super::state::{FullTreeReconcileOutcome, TreeReconcileCtx};
use crate::metadata::{
    evaluate_cloud_alive_metadata, is_stream_tech_cache, AliveMetaDecision, CloudAliveMetaInput,
};
use crate::metadata_transfer::MetaUploadItem;
use crate::models::{
    CloudNode, MetaDownloadSource, OversizedMetaSummary, PendingOversizedMetaItem,
};
use std::path::Path;

pub(super) fn reconcile_full_tree_meta_item(
    ctx: &TreeReconcileCtx,
    node: CloudNode,
    full_cp: String,
    rel_path: String,
    ext: &str,
    out: &mut FullTreeReconcileOutcome,
) {
    let dst_meta = match SyncCoordinator::join_rel(&ctx.m_strm_root, &rel_path) {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(rel = %rel_path, error = %e, "Skipping unsafe metadata path in cloud full sync");
            out.errors.push(format!("{}: {}", rel_path, e));
            return;
        }
    };
    if !out.expected_meta_paths.insert(&dst_meta) {
        return;
    }
    let can_upload = ctx.rules.upload_exts.contains(ext) && !is_stream_tech_cache(&node.name);
    let dec = evaluate_cloud_alive_metadata(
        &ctx.scoped_task,
        CloudAliveMetaInput {
            local_path: &dst_meta,
            cloud_size: node.size,
            cloud_md5: &node.md5_checksum,
            cloud_mtime: node.modified_time,
            allowed_for_upload: can_upload,
        },
    );
    match dec {
        AliveMetaDecision::DownloadFromCloud | AliveMetaDecision::OverwriteLocalFromCloud => {
            if let Some(max_bytes) = ctx.rules.max_meta_bytes {
                if node.size > max_bytes {
                    record_oversized_tree_meta(ctx, &node, full_cp, rel_path, &dst_meta, out);
                    return;
                }
            }
            if ctx.dry_run {
                out.meta_downloaded += 1;
                if out.sample_actions.len() < ctx.sample_room {
                    out.sample_actions.push(format!("[+元数据] {}", rel_path));
                }
            } else {
                let use_local_mount = ctx.scoped_task.meta_download_source
                    == MetaDownloadSource::LocalMount
                    && !ctx.scoped_task.local_mount_root.trim().is_empty();
                out.pending_meta_dls.push(PendingMetaDl {
                    node,
                    full_cp,
                    rel_path,
                    dst: dst_meta,
                    local_mount_root: ctx.scoped_task.local_mount_root.clone(),
                    use_local_mount,
                    is_overwrite: dec == AliveMetaDecision::OverwriteLocalFromCloud,
                    require_existing_parent: false,
                });
            }
        }
        AliveMetaDecision::UploadOverwriteToCloud => {
            if ctx.dry_run {
                out.meta_uploaded += 1;
            } else {
                let preloaded_bytes = out.upload_preload_budget.try_preload_file(&dst_meta);
                out.pending_meta_ups.push(MetaUploadItem {
                    drive_id: node.drive_id.clone(),
                    parent_id: node.parent_id.clone(),
                    existing_file_id: Some(node.id.clone()),
                    file_name: node.name.clone(),
                    rel_path,
                    src: dst_meta,
                    preloaded_bytes,
                });
            }
        }
        _ => {}
    }
}

fn record_oversized_tree_meta(
    ctx: &TreeReconcileCtx,
    node: &CloudNode,
    full_cp: String,
    rel_path: String,
    dst_meta: &Path,
    out: &mut FullTreeReconcileOutcome,
) {
    let use_local_mount = ctx.scoped_task.meta_download_source == MetaDownloadSource::LocalMount
        && !ctx.scoped_task.local_mount_root.trim().is_empty();
    if !ctx.dry_run {
        let source = if use_local_mount {
            "local_mount"
        } else {
            "cloud"
        };
        crate::metrics::record_oversized_meta_skipped("full", source);
        tracing::warn!(
            task_id = %ctx.scoped_task.id,
            rel_path = %rel_path,
            file_id = %node.id,
            file_size = node.size,
            limit_mb = ctx.scoped_task.max_meta_size_mb,
            mode = "full",
            source = source,
            "Skipped oversized metadata file"
        );
    }
    out.meta_oversize_skipped += 1;
    if out.oversized_meta_items.len() < 200 {
        out.oversized_meta_items.push(OversizedMetaSummary {
            rel_path: rel_path.clone(),
            file_size: node.size,
            limit_mb: ctx.scoped_task.max_meta_size_mb,
        });
    }
    if out.sample_actions.len() < ctx.sample_room {
        let size_mb = node.size as f64 / (1024.0 * 1024.0);
        out.sample_actions.push(format!(
            "[跳过超大元数据] {} ({:.1} MB > {} MB)",
            rel_path, size_mb, ctx.scoped_task.max_meta_size_mb
        ));
    }
    if !ctx.dry_run
        && ctx.scoped_task.oversized_meta_approval_enabled
        && out.pending_oversized_meta.len() < 200
    {
        out.pending_oversized_meta.push(PendingOversizedMetaItem {
            item_key: if !node.id.is_empty() {
                node.id.clone()
            } else {
                rel_path.clone()
            },
            drive_id: node.drive_id.clone(),
            file_id: node.id.clone(),
            rel_path,
            full_cloud_path: full_cp,
            dst_path: dst_meta.to_string_lossy().to_string(),
            local_mount_root: ctx.scoped_task.local_mount_root.clone(),
            use_local_mount,
            file_size: node.size,
            limit_mb: ctx.scoped_task.max_meta_size_mb,
        });
    }
}
