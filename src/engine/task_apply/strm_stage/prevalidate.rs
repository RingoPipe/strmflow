use super::super::state::{
    CreateCandidate, PendingFolderDelete, PendingStrmDelete, PrevalidatedStrmCreates,
    TaskApplyRules,
};
use crate::strm::{
    file_ext_lower, is_bdmv_or_dvd_fragment, is_excluded_by_keywords,
    validate_target_strm_paths_batch_async,
};
use anyhow::{anyhow, Result};
use std::collections::HashSet;
use std::path::PathBuf;

fn is_eligible_strm_create_candidate(cand: &CreateCandidate, rules: &TaskApplyRules) -> bool {
    if cand.node.is_dir {
        return false;
    }
    if is_excluded_by_keywords(&cand.rel_path, &rules.exclude_kws)
        || (cand.scoped_task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&cand.rel_path))
    {
        return false;
    }
    let ext = file_ext_lower(&cand.node.name);
    rules.strm_exts.contains(&ext) && !(cand.node.size > 0 && cand.node.size < rules.min_bytes)
}

pub(in super::super) async fn prevalidate_strm_create_candidates(
    candidates: &[CreateCandidate],
    rules: &TaskApplyRules,
    pending_strm_deletes: &[PendingStrmDelete],
    pending_folder_deletes: &[PendingFolderDelete],
) -> Result<PrevalidatedStrmCreates> {
    let mut strm_batch_inputs: Vec<(PathBuf, String)> = Vec::new();
    let mut strm_slot_by_cand: Vec<Option<usize>> = Vec::with_capacity(candidates.len());

    for cand in candidates {
        if is_eligible_strm_create_candidate(cand, rules) {
            let slot = strm_batch_inputs.len();
            strm_batch_inputs.push((cand.mapping_strm_root.clone(), cand.rel_path.clone()));
            strm_slot_by_cand.push(Some(slot));
        } else {
            strm_slot_by_cand.push(None);
        }
    }

    if strm_batch_inputs.is_empty() {
        return Ok(PrevalidatedStrmCreates {
            verified_planned_creates: 0,
            strm_slot_by_cand,
            validated_strm_paths: Vec::new(),
        });
    }

    let raw_results = validate_target_strm_paths_batch_async(strm_batch_inputs).await?;
    let mut seen_paths: HashSet<PathBuf> = HashSet::new();
    let mut unique_valid_paths: Vec<PathBuf> = Vec::new();
    for path in raw_results.iter().flatten() {
        if seen_paths.insert(path.clone()) {
            unique_valid_paths.push(path.clone());
        }
    }

    let planned_strm_delete_paths: Vec<PathBuf> = pending_strm_deletes
        .iter()
        .map(|d| d.local_path.clone())
        .collect();
    let planned_folder_delete_paths: Vec<PathBuf> = pending_folder_deletes
        .iter()
        .map(|d| d.local_path.clone())
        .collect();

    let verified_planned_creates = if unique_valid_paths.is_empty() {
        0
    } else {
        tokio::task::spawn_blocking(move || {
            unique_valid_paths
                .into_iter()
                .filter(|p| {
                    !p.exists()
                        || planned_strm_delete_paths
                            .iter()
                            .any(|d| crate::path_utils::path_eq(p, d))
                        || planned_folder_delete_paths
                            .iter()
                            .any(|f| crate::path_utils::path_eq_or_starts_with(p, f))
                })
                .count()
        })
        .await
        .map_err(|e| anyhow!("校验待新建 STRM 目标状态任务异常: {}", e))?
    };

    Ok(PrevalidatedStrmCreates {
        verified_planned_creates,
        strm_slot_by_cand,
        validated_strm_paths: raw_results.into_iter().map(Some).collect(),
    })
}
