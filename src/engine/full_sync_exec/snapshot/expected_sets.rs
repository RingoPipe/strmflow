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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::CloudNode;
    use std::collections::HashSet;

    fn node(id: &str, name: &str, is_dir: bool, size: i64) -> CloudNode {
        CloudNode {
            id: id.to_string(),
            drive_id: "d1".to_string(),
            parent_id: "root".to_string(),
            name: name.to_string(),
            mime_type: String::new(),
            is_dir,
            size,
            md5_checksum: String::new(),
            modified_time: 0,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }
    }

    fn rules() -> FullSyncRules {
        FullSyncRules {
            strm_exts: [".mkv".to_string(), ".m2ts".to_string()]
                .into_iter()
                .collect(),
            meta_exts: [".nfo".to_string()].into_iter().collect(),
            upload_exts: HashSet::new(),
            exclude_kws: vec!["trailer".to_string()],
            min_bytes: 10 * 1024 * 1024,
            max_meta_bytes: None,
        }
    }

    #[test]
    fn rebuild_expected_sets_applies_filters_and_populates_folder_cache() {
        let tmp = tempfile::tempdir().unwrap();
        let mapping = TaskFolderMapping {
            cloud_path: "/Drive/Movies".to_string(),
            cloud_folder_id: "root-id".to_string(),
            strm_sub_dir: "Movies".to_string(),
            local_mount_path: String::new(),
        };
        let subtree = PreloadedSubtree {
            root_folder_id: "root-id".to_string(),
            items: vec![
                (node("dir1", "Film", true, 0), "Film".to_string()),
                (
                    node("v1", "film.mkv", false, 20 * 1024 * 1024),
                    "Film/film.mkv".to_string(),
                ),
                (
                    node("v2", "zero.mkv", false, 0),
                    "Film/zero.mkv".to_string(),
                ),
                (
                    node("v3", "small.mkv", false, 512),
                    "Film/small.mkv".to_string(),
                ),
                (
                    node("v4", "trailer.mkv", false, 20 * 1024 * 1024),
                    "Film/trailer.mkv".to_string(),
                ),
                (
                    node("v5", "00001.m2ts", false, 20 * 1024 * 1024),
                    "BDMV/STREAM/00001.m2ts".to_string(),
                ),
                (
                    node("m1", "film.nfo", false, 100),
                    "Film/film.nfo".to_string(),
                ),
            ],
        };
        let ctrl = JobControl::new();
        let rebuilt = rebuild_expected_sets_blocking(
            tmp.path(),
            &[mapping],
            &[subtree],
            &rules(),
            true,
            &ctrl,
        )
        .unwrap();

        assert!(!rebuilt.cancelled);
        assert!(rebuilt
            .expected_strm_paths
            .contains(tmp.path().join("Movies/Film/film.strm")));
        assert!(rebuilt
            .expected_strm_paths
            .contains(tmp.path().join("Movies/Film/zero.strm")));
        assert!(!rebuilt
            .expected_strm_paths
            .contains(tmp.path().join("Movies/Film/small.strm")));
        assert!(!rebuilt
            .expected_strm_paths
            .contains(tmp.path().join("Movies/Film/trailer.strm")));
        assert!(!rebuilt
            .expected_strm_paths
            .contains(tmp.path().join("Movies/BDMV/STREAM/00001.strm")));
        assert!(rebuilt
            .expected_meta_paths
            .contains(tmp.path().join("Movies/Film/film.nfo")));
        assert_eq!(
            rebuilt.folder_id_entries.get("/Drive/Movies/Film"),
            Some(&Some("dir1".to_string()))
        );
    }

    #[test]
    fn rebuild_expected_sets_stops_when_cancelled() {
        let tmp = tempfile::tempdir().unwrap();
        let mapping = TaskFolderMapping {
            cloud_path: "/Drive/Movies".to_string(),
            cloud_folder_id: "root-id".to_string(),
            strm_sub_dir: String::new(),
            local_mount_path: String::new(),
        };
        let subtree = PreloadedSubtree {
            root_folder_id: "root-id".to_string(),
            items: vec![(
                node("v1", "film.mkv", false, 20 * 1024 * 1024),
                "film.mkv".to_string(),
            )],
        };
        let ctrl = JobControl::new();
        ctrl.cancel();
        let rebuilt = rebuild_expected_sets_blocking(
            tmp.path(),
            &[mapping],
            &[subtree],
            &rules(),
            true,
            &ctrl,
        )
        .unwrap();
        assert!(rebuilt.cancelled);
        assert!(rebuilt.expected_strm_paths.is_empty());
    }
}
