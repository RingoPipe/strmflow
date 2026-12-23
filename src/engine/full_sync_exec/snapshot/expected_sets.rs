use super::super::state::{FullSyncRules, PreloadedSubtree, RebuiltExpectedSets};
use super::folders::populate_folder_id_cache;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::TaskFolderMapping;
use crate::path_utils::PathLookupSet;
use crate::strm::{
    file_ext_lower, is_bdmv_or_dvd_fragment, is_excluded_by_keywords, ScopedRootValidator,
};
use anyhow::Result;
use std::collections::HashMap;
use std::path::Path;

pub(super) fn rebuild_expected_sets_blocking(
    base_strm_root: &Path,
    mappings: &[TaskFolderMapping],
    subtrees: &[PreloadedSubtree],
    rules: &FullSyncRules,
    skip_bdmv_fragments: bool,
    ctrl: &JobControl,
) -> Result<RebuiltExpectedSets> {
    let mut expected_strm_paths = PathLookupSet::new();
    let mut expected_meta_paths = PathLookupSet::new();
    let mut folder_id_entries: HashMap<String, Option<String>> = HashMap::new();
    let mut cancelled = false;

    for (m, preloaded) in mappings.iter().zip(subtrees.iter()) {
        if ctrl.is_cancelled() {
            cancelled = true;
            break;
        }
        let m_strm_root =
            SyncCoordinator::resolve_mapping_strm_root(base_strm_root, &m.strm_sub_dir);
        let mut strm_validator = ScopedRootValidator::new(&m_strm_root)?;
        populate_folder_id_cache(&mut folder_id_entries, &m.cloud_path, preloaded);

        for (node, rel_path) in &preloaded.items {
            if ctrl.is_cancelled() {
                cancelled = true;
                break;
            }
            if node.is_dir
                || is_excluded_by_keywords(rel_path, &rules.exclude_kws)
                || (skip_bdmv_fragments && is_bdmv_or_dvd_fragment(rel_path))
            {
                continue;
            }
            let ext = file_ext_lower(&node.name);
            if rules.strm_exts.contains(&ext) {
                if node.size > 0 && node.size < rules.min_bytes {
                    continue;
                }
                if let Ok(sp) = strm_validator.target_strm_path(rel_path) {
                    expected_strm_paths.insert(sp);
                }
            } else if rules.meta_exts.contains(&ext) {
                if let Ok(dst_meta) = SyncCoordinator::join_rel(&m_strm_root, rel_path) {
                    expected_meta_paths.insert(dst_meta);
                }
            }
        }
        if cancelled {
            break;
        }
    }

    Ok(RebuiltExpectedSets {
        expected_strm_paths,
        expected_meta_paths,
        folder_id_entries,
        cancelled,
    })
}
