use super::super::meta_transfer::PendingMetaDl;
use super::evaluate::{evaluate_cloud_meta_item, StageCloudMetaItemReq};
use super::oversized::record_oversized_meta_skip;
use crate::engine::MAX_SAMPLE_ACTIONS;
use crate::metadata::AliveMetaDecision;
use crate::metadata_transfer::{MetaUploadItem, UploadPreloadBudget};
use crate::models::{MetaDownloadSource, PendingOversizedMetaItem, SyncExecutionStats};
use std::collections::HashSet;
use std::path::PathBuf;

pub(in super::super) async fn stage_or_upload_cloud_meta_item(
    req: StageCloudMetaItemReq<'_>,
    stats: &mut SyncExecutionStats,
    pending_meta_dls: &mut Vec<PendingMetaDl>,
    staged_meta_dsts: &mut HashSet<PathBuf>,
    pending_meta_ups: &mut Vec<MetaUploadItem>,
    pending_oversized_meta: &mut Vec<PendingOversizedMetaItem>,
    upload_preload_budget: &mut UploadPreloadBudget,
) -> Option<usize> {
    let evaluated = evaluate_cloud_meta_item(&req, upload_preload_budget, stats).await?;
    let task = req.task;
    let node = req.node;

    match evaluated.decision {
        AliveMetaDecision::DownloadFromCloud | AliveMetaDecision::OverwriteLocalFromCloud => {
            if !staged_meta_dsts.insert(evaluated.dst.clone()) {
                return None;
            }
            if task.max_meta_size_mb > 0 {
                let max_bytes = i64::try_from(task.max_meta_size_mb)
                    .unwrap_or(i64::MAX)
                    .saturating_mul(1024 * 1024);
                if node.size > max_bytes {
                    record_oversized_meta_skip(&req, &evaluated.dst, stats, pending_oversized_meta);
                    return None;
                }
            }
            if req.dry_run {
                stats.meta_downloaded += 1;
                if stats.sample_actions.len() < MAX_SAMPLE_ACTIONS {
                    stats
                        .sample_actions
                        .push(format!("[+元数据] {}", req.rel_path));
                }
                return None;
            }
            let use_local_mount = task.meta_download_source == MetaDownloadSource::LocalMount
                && !task.local_mount_root.trim().is_empty();
            let idx = pending_meta_dls.len();
            pending_meta_dls.push(PendingMetaDl {
                node: node.clone(),
                full_cp: req.full_cp.to_string(),
                rel_path: req.rel_path.to_string(),
                dst: evaluated.dst,
                local_mount_root: task.local_mount_root.clone(),
                use_local_mount,
                is_overwrite: evaluated.decision == AliveMetaDecision::OverwriteLocalFromCloud,
                require_existing_parent: false,
            });
            Some(idx)
        }
        AliveMetaDecision::UploadOverwriteToCloud => {
            if req.dry_run {
                stats.meta_uploaded += 1;
                return None;
            }
            pending_meta_ups.push(MetaUploadItem {
                drive_id: node.drive_id.clone(),
                parent_id: node.parent_id.clone(),
                existing_file_id: Some(node.id.clone()),
                file_name: node.name.clone(),
                rel_path: req.rel_path.to_string(),
                src: evaluated.dst,
                preloaded_bytes: evaluated.preloaded_upload_bytes,
            });
            None
        }
        _ => None,
    }
}
