use super::meta_stage::is_doomed_by_paired_strm_gc;
use super::meta_transfer::PendingMetaDl;
use crate::engine::locks::lock_mutex_cancellable;
use crate::engine::{SyncCoordinator, MAX_SAMPLE_ACTIONS};
use crate::job_control::JobControl;
use crate::metadata::{
    evaluate_alive_metadata, evaluate_cloud_alive_metadata, is_stream_tech_cache,
    AliveMetaDecision, AliveMetaInput, CloudAliveMetaInput,
};
use crate::metadata_transfer::{MetaUploadItem, UploadPreloadBudget};
use crate::models::{
    format_oversized_meta_reason, ApprovalBatchKind, CloudNode, MetaDownloadSource,
    OversizedMetaSummary, PendingApprovalBatch, PendingOversizedMetaItem, SyncExecutionStats,
    SyncTask,
};
use crate::strm::file_ext_lower;
use anyhow::Result;
use chrono::Utc;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

pub(in crate::engine) struct StageCloudMetaItemReq<'a> {
    pub(in crate::engine) task: &'a SyncTask,
    pub(in crate::engine) node: &'a CloudNode,
    pub(in crate::engine) full_cp: &'a str,
    pub(in crate::engine) rel_path: &'a str,
    pub(in crate::engine) strm_root: &'a Path,
    pub(in crate::engine) upload_exts: &'a HashSet<String>,
    pub(in crate::engine) planned_delete_files: &'a [PathBuf],
    pub(in crate::engine) planned_delete_folders: &'a [PathBuf],
    pub(in crate::engine) planned_delete_strms: &'a [PathBuf],
    pub(in crate::engine) dry_run: bool,
}

pub(super) async fn build_oversized_meta_approval_batch(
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
    })
}

pub(super) async fn enqueue_oversized_meta_approval_if_needed(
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

struct EvaluatedCloudMetaItem {
    dst: PathBuf,
    decision: AliveMetaDecision,
    preloaded_upload_bytes: Option<Vec<u8>>,
}

async fn evaluate_cloud_meta_item(
    req: &StageCloudMetaItemReq<'_>,
    upload_preload_budget: &mut UploadPreloadBudget,
    stats: &mut SyncExecutionStats,
) -> Option<EvaluatedCloudMetaItem> {
    let strm_root_owned = req.strm_root.to_path_buf();
    let rel_path_owned = req.rel_path.to_string();
    let task_owned = req.task.clone();
    let expected_md5 = req.node.md5_checksum.clone();
    let expected_size = req.node.size;
    let cloud_mtime = req.node.modified_time;
    let ext = file_ext_lower(&req.node.name);
    let can_upload = req.upload_exts.contains(&ext) && !is_stream_tech_cache(&req.node.name);
    let planned_delete_files = req.planned_delete_files.to_vec();
    let planned_delete_folders = req.planned_delete_folders.to_vec();
    let planned_delete_strms = req.planned_delete_strms.to_vec();
    let dry_run = req.dry_run;
    let mut preload_budget = *upload_preload_budget;

    let res = tokio::task::spawn_blocking(
        move || -> Result<(PathBuf, AliveMetaDecision, Option<Vec<u8>>, UploadPreloadBudget)> {
            let dst = SyncCoordinator::join_rel(&strm_root_owned, &rel_path_owned)?;
            let doomed = planned_delete_files
                .iter()
                .any(|d| crate::path_utils::path_eq(&dst, d))
                || planned_delete_folders
                    .iter()
                    .any(|f| crate::path_utils::path_eq_or_starts_with(&dst, f))
                || (task_owned.enable_paired_orphan_gc
                    && is_doomed_by_paired_strm_gc(
                        &dst,
                        &planned_delete_strms,
                        task_owned.protect_subtitles_on_delete,
                    ));
            let dec = if doomed {
                evaluate_alive_metadata(
                    &task_owned,
                    AliveMetaInput {
                        cloud_exists: true,
                        local_exists: false,
                        same_content: false,
                        cloud_mtime,
                        local_mtime: 0,
                        cloud_explicitly_deleted_event: false,
                        allowed_for_upload: can_upload,
                    },
                )
            } else {
                evaluate_cloud_alive_metadata(
                    &task_owned,
                    CloudAliveMetaInput {
                        local_path: &dst,
                        cloud_size: expected_size,
                        cloud_md5: &expected_md5,
                        cloud_mtime,
                        allowed_for_upload: can_upload,
                    },
                )
            };
            let preloaded_bytes = if !dry_run && dec == AliveMetaDecision::UploadOverwriteToCloud {
                preload_budget.try_preload_file(&dst)
            } else {
                None
            };
            Ok((dst, dec, preloaded_bytes, preload_budget))
        },
    )
    .await;

    match res {
        Ok(Ok((dst, decision, preloaded_upload_bytes, updated_budget))) => {
            *upload_preload_budget = updated_budget;
            Some(EvaluatedCloudMetaItem {
                dst,
                decision,
                preloaded_upload_bytes,
            })
        }
        Ok(Err(e)) => {
            tracing::warn!(
                rel = %req.rel_path,
                error = %e,
                "Skipping unsafe metadata path in incremental sync"
            );
            stats.errors.push(format!("{}: {}", req.rel_path, e));
            None
        }
        Err(e) => {
            stats.errors.push(format!("{}: {}", req.rel_path, e));
            None
        }
    }
}

fn record_oversized_meta_skip(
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

pub(super) async fn stage_or_upload_cloud_meta_item(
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
                let max_bytes = (task.max_meta_size_mb as i64).saturating_mul(1024 * 1024);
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
