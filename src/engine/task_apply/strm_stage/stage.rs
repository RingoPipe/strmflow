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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::task_apply::state::{CreateCandidate, TaskApplyRules};
    use crate::engine::task_apply::test_harness::{
        make_test_drive, make_test_node, make_test_task,
    };
    use tempfile::TempDir;

    #[tokio::test]
    async fn stage_create_candidates_routes_strm_filters_meta_and_queues_oversized() {
        let tmp = TempDir::new().unwrap();
        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(&strm_root).unwrap();

        let drive = make_test_drive("drv_st", "acc_st", "Movies");
        let mut task = make_test_task("t_st", "StageTask", &drive.drive_id, &strm_root);
        task.exclude_keywords = "sample".into();
        task.skip_bdmv_fragments = true;
        task.download_missing_meta = true;
        task.max_meta_size_mb = 1;
        task.oversized_meta_approval_enabled = true;
        let rules = TaskApplyRules::from_task(&task);
        let env = TaskApplyEnv {
            task: &task,
            drive: &drive,
            rules: &rules,
            dry_run: false,
        };

        let mk_cand = |rel: &str, name: &str, size: i64| CreateCandidate {
            node: make_test_node(
                name,
                &drive.drive_id,
                &drive.drive_id,
                name,
                false,
                size,
                "m1",
            ),
            full_cloud_path: format!("/Movies/{rel}"),
            rel_path: rel.into(),
            mapping_strm_root: strm_root.clone(),
            scoped_task: task.clone(),
        };

        let plan = TaskApplyPlan {
            create_candidates: vec![
                mk_cand("Movie.mkv", "Movie.mkv", 1024),
                mk_cand("Sample/skip.nfo", "skip.nfo", 100),
                mk_cand("BDMV/STREAM/00001.nfo", "00001.nfo", 100),
                mk_cand("Filtered.mkv", "Filtered.mkv", 10),
                mk_cand("Normal.nfo", "Normal.nfo", 512),
                mk_cand("Huge.nfo", "Huge.nfo", 5 * 1024 * 1024),
            ],
            ..Default::default()
        };
        let strm_slots = vec![Some(0), None, None, None, None, None];
        let mut stats = SyncExecutionStats::default();

        let (events, dls, ups, oversized) =
            stage_create_candidates(&env, &mut stats, &plan, &strm_slots)
                .await
                .unwrap();

        assert_eq!(events.len(), 2);
        assert!(matches!(events[0], CandidateEventSlot::PendingStrm(0)));
        assert!(matches!(events[1], CandidateEventSlot::PendingMeta(0)));
        assert_eq!(dls.len(), 1);
        assert_eq!(dls[0].rel_path, "Normal.nfo");
        assert!(ups.is_empty());
        assert_eq!(oversized.len(), 1);
        assert_eq!(oversized[0].rel_path, "Huge.nfo");
        assert_eq!(stats.meta_oversize_skipped, 1);
    }
}
