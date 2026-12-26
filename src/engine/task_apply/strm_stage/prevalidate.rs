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
use std::path::{Path, PathBuf};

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
    let mut seen_paths: HashSet<&Path> = HashSet::new();
    let mut unique_valid_paths: Vec<PathBuf> = Vec::new();
    for path in raw_results.iter().flatten() {
        if seen_paths.insert(path.as_path()) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::task_apply::test_harness::{make_test_node, make_test_task};
    use tempfile::TempDir;

    fn mk_cand(
        strm_root: &Path,
        task: &crate::models::SyncTask,
        rel_path: &str,
        name: &str,
        is_dir: bool,
        size: i64,
    ) -> CreateCandidate {
        CreateCandidate {
            node: make_test_node("n1", "drv1", "p1", name, is_dir, size, ""),
            full_cloud_path: format!("/Movies/{rel_path}"),
            rel_path: rel_path.into(),
            mapping_strm_root: strm_root.to_path_buf(),
            scoped_task: task.clone(),
        }
    }

    #[test]
    fn eligibility_filters_dirs_keywords_bdmv_ext_and_min_size() {
        let tmp = TempDir::new().unwrap();
        let mut task = make_test_task("t1", "T1", "drv1", tmp.path());
        task.exclude_keywords = "sample".into();
        task.min_video_size_mb = 10;
        task.skip_bdmv_fragments = true;
        let rules = TaskApplyRules::from_task(&task);

        assert!(!is_eligible_strm_create_candidate(
            &mk_cand(tmp.path(), &task, "Dir", "Dir", true, 0),
            &rules
        ));
        assert!(!is_eligible_strm_create_candidate(
            &mk_cand(
                tmp.path(),
                &task,
                "Sample/a.mkv",
                "a.mkv",
                false,
                20 * 1024 * 1024
            ),
            &rules
        ));
        assert!(!is_eligible_strm_create_candidate(
            &mk_cand(
                tmp.path(),
                &task,
                "BDMV/STREAM/00001.mkv",
                "00001.mkv",
                false,
                20 * 1024 * 1024
            ),
            &rules
        ));
        assert!(!is_eligible_strm_create_candidate(
            &mk_cand(tmp.path(), &task, "a.nfo", "a.nfo", false, 20 * 1024 * 1024),
            &rules
        ));
        assert!(!is_eligible_strm_create_candidate(
            &mk_cand(tmp.path(), &task, "small.mkv", "small.mkv", false, 1024),
            &rules
        ));
        // Zero-size unknown-length video is still eligible.
        assert!(is_eligible_strm_create_candidate(
            &mk_cand(tmp.path(), &task, "unknown.mkv", "unknown.mkv", false, 0),
            &rules
        ));
        assert!(is_eligible_strm_create_candidate(
            &mk_cand(
                tmp.path(),
                &task,
                "ok.mkv",
                "ok.mkv",
                false,
                15 * 1024 * 1024
            ),
            &rules
        ));
    }

    #[tokio::test]
    async fn prevalidate_counts_new_and_delete_overlapped_and_deduplicates_paths() {
        let tmp = TempDir::new().unwrap();
        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(strm_root.join("DelDir")).unwrap();
        let existing_keep = strm_root.join("ExistingKeep.strm");
        let existing_del_strm = strm_root.join("ExistingDelStrm.strm");
        let existing_del_folder = strm_root.join("DelDir").join("InFolder.strm");
        std::fs::write(&existing_keep, "x").unwrap();
        std::fs::write(&existing_del_strm, "x").unwrap();
        std::fs::write(&existing_del_folder, "x").unwrap();

        let task = make_test_task("t1", "T1", "drv1", &strm_root);
        let rules = TaskApplyRules::from_task(&task);

        // Empty eligible set fast-returns.
        let empty = prevalidate_strm_create_candidates(
            &[mk_cand(&strm_root, &task, "a.nfo", "a.nfo", false, 100)],
            &rules,
            &[],
            &[],
        )
        .await
        .unwrap();
        assert_eq!(empty.verified_planned_creates, 0);
        assert_eq!(empty.strm_slot_by_cand, vec![None]);
        assert!(empty.validated_strm_paths.is_empty());

        let cands = vec![
            mk_cand(&strm_root, &task, "BrandNew.mkv", "BrandNew.mkv", false, 0),
            // Duplicate target path should not double-count.
            mk_cand(&strm_root, &task, "BrandNew.mkv", "BrandNew.mkv", false, 0),
            // Already exists and not scheduled for deletion -> excluded from verified_planned_creates.
            mk_cand(
                &strm_root,
                &task,
                "ExistingKeep.mkv",
                "ExistingKeep.mkv",
                false,
                0,
            ),
            // Exists but covered by pending_strm_deletes -> counted.
            mk_cand(
                &strm_root,
                &task,
                "ExistingDelStrm.mkv",
                "ExistingDelStrm.mkv",
                false,
                0,
            ),
            // Exists but covered by pending_folder_deletes -> counted.
            mk_cand(
                &strm_root,
                &task,
                "DelDir/InFolder.mkv",
                "InFolder.mkv",
                false,
                0,
            ),
            // Unsafe traversal path -> error stored in validated_strm_paths, not counted.
            mk_cand(&strm_root, &task, "../escape.mkv", "escape.mkv", false, 0),
        ];

        let pending_strm_deletes = vec![PendingStrmDelete {
            local_path: existing_del_strm,
            rel_label: "ExistingDelStrm.mkv".into(),
            mapping_strm_root: strm_root.clone(),
            cloud_full_path: "/Movies/ExistingDelStrm.mkv".into(),
        }];
        let pending_folder_deletes = vec![PendingFolderDelete {
            local_path: strm_root.join("DelDir"),
            rel_label: "DelDir".into(),
            est_strm_count: 1,
            mapping_strm_root: strm_root.clone(),
            cloud_full_path: "/Movies/DelDir".into(),
        }];

        let res = prevalidate_strm_create_candidates(
            &cands,
            &rules,
            &pending_strm_deletes,
            &pending_folder_deletes,
        )
        .await
        .unwrap();

        // BrandNew (deduped) + ExistingDelStrm + DelDir/InFolder = 3.
        assert_eq!(res.verified_planned_creates, 3);
        assert_eq!(res.strm_slot_by_cand.len(), cands.len());
        assert!(res.validated_strm_paths[5]
            .as_ref()
            .expect("unsafe slot present")
            .is_err());
    }
}
