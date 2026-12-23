use super::super::meta_stage::is_doomed_by_paired_strm_gc;
use crate::engine::SyncCoordinator;
use crate::metadata::{
    evaluate_alive_metadata, evaluate_cloud_alive_metadata, is_stream_tech_cache,
    AliveMetaDecision, AliveMetaInput, CloudAliveMetaInput,
};
use crate::metadata_transfer::UploadPreloadBudget;
use crate::models::{CloudNode, SyncExecutionStats, SyncTask};
use crate::strm::file_ext_lower;
use anyhow::Result;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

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

pub(super) struct EvaluatedCloudMetaItem {
    pub(super) dst: PathBuf,
    pub(super) decision: AliveMetaDecision,
    pub(super) preloaded_upload_bytes: Option<Vec<u8>>,
}

pub(super) async fn evaluate_cloud_meta_item(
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
