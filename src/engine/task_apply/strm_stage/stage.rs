use super::super::super::full_sync::{PendingMetaDl, StageCloudMetaItemReq};
use super::super::super::SyncCoordinator;
use super::super::state::{CandidateEventSlot, TaskApplyEnv, TaskApplyPlan};
use crate::metadata_transfer::MetaUploadItem;
use crate::models::{PendingOversizedMetaItem, SyncExecutionStats};
use crate::strm::{file_ext_lower, is_bdmv_or_dvd_fragment, is_excluded_by_keywords};
use anyhow::Result;
use std::collections::HashSet;
use std::path::PathBuf;

pub(in super::super) async fn stage_create_candidates(
    env: &TaskApplyEnv<'_>,
    stats: &mut SyncExecutionStats,
    plan: &TaskApplyPlan,
    strm_slot_by_cand: &[Option<usize>],
) -> Result<(
    Vec<CandidateEventSlot>,
    Vec<PendingMetaDl>,
    Vec<MetaUploadItem>,
    Vec<PendingOversizedMetaItem>,
)> {
    let mut candidate_events: Vec<CandidateEventSlot> = Vec::new();
    let mut pending_meta_dls: Vec<PendingMetaDl> = Vec::new();
    let mut pending_meta_ups: Vec<MetaUploadItem> = Vec::new();
    let mut pending_oversized_meta: Vec<PendingOversizedMetaItem> = Vec::new();
    let mut staged_meta_dsts: HashSet<PathBuf> = HashSet::new();
    let mut upload_preload_budget = crate::metadata_transfer::UploadPreloadBudget::default_caps();
    let planned_delete_files: Vec<PathBuf> = plan
        .pending_meta_deletes
        .iter()
        .map(|d| d.local_path.clone())
        .collect();
    let planned_delete_folders: Vec<PathBuf> = plan
        .pending_folder_deletes
        .iter()
        .map(|d| d.local_path.clone())
        .collect();
    let planned_delete_strms: Vec<PathBuf> = plan
        .pending_strm_deletes
        .iter()
        .map(|d| d.local_path.clone())
        .collect();

    for (cand, strm_slot) in plan.create_candidates.iter().zip(strm_slot_by_cand.iter()) {
        if let Some(slot_idx) = strm_slot {
            candidate_events.push(CandidateEventSlot::PendingStrm(*slot_idx));
            continue;
        }
        if is_excluded_by_keywords(&cand.rel_path, &env.rules.exclude_kws) {
            continue;
        }
        if cand.scoped_task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&cand.rel_path) {
            continue;
        }
        let ext = file_ext_lower(&cand.node.name);
        if env.rules.strm_exts.contains(&ext) {
            continue;
        }
        if env.rules.meta_exts.contains(&ext) {
            if let Some(dl_idx) = SyncCoordinator::stage_or_upload_cloud_meta_item(
                StageCloudMetaItemReq {
                    task: &cand.scoped_task,
                    node: &cand.node,
                    full_cp: &cand.full_cloud_path,
                    rel_path: &cand.rel_path,
                    strm_root: &cand.mapping_strm_root,
                    upload_exts: &env.rules.upload_exts,
                    planned_delete_files: &planned_delete_files,
                    planned_delete_folders: &planned_delete_folders,
                    planned_delete_strms: &planned_delete_strms,
                    dry_run: env.dry_run,
                },
                stats,
                &mut pending_meta_dls,
                &mut staged_meta_dsts,
                &mut pending_meta_ups,
                &mut pending_oversized_meta,
                &mut upload_preload_budget,
            )
            .await
            {
                candidate_events.push(CandidateEventSlot::PendingMeta(dl_idx));
            }
        }
    }

    Ok((
        candidate_events,
        pending_meta_dls,
        pending_meta_ups,
        pending_oversized_meta,
    ))
}
