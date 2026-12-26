use super::model::{
    DedupeGraphState, DirMergeTarget, DirMergeWork, FileOpCounter, MovedChild, PlannedFileOp,
};
use crate::integrations::RcloneRefreshHint;
use std::collections::{BTreeMap, BTreeSet, HashSet};

impl DedupeGraphState {
    pub(in crate::engine::dedupe) fn finalize_merged_secondary_dir(
        &mut self,
        target: &DirMergeTarget<'_>,
        sec_id: String,
        work: &mut DirMergeWork,
    ) {
        self.nodes_map.remove(&sec_id);
        self.path_cache.remove(&sec_id);
        self.children_by_parent.remove(&sec_id);
        if let Some(parent_children) = self.children_by_parent.get_mut(target.pid) {
            parent_children.remove(&sec_id);
        }
        if let Some(g) = work
            .dir_groups
            .get_mut(&(target.pid.to_string(), target.name.to_string()))
        {
            g.remove(&sec_id);
        }
        self.report.duplicate_dirs_trashed += 1;
        self.push_action(
            "trash_dup_dir",
            target.group_path.to_string(),
            sec_id,
            format!("已合并进主目录 {} 并移入回收站", target.primary_id),
        );
    }

    /// Shared in-memory graph update for a moved child during directory merge.
    pub(in crate::engine::dedupe) fn apply_moved_child(
        &mut self,
        child: MovedChild,
        sec_id: &str,
        primary_id: &str,
        work: &mut DirMergeWork,
    ) {
        if let Some(entry) = self.nodes_map.get_mut(&child.id) {
            entry.parent_id = primary_id.to_string();
        }
        if let Some(sec_set) = self.children_by_parent.get_mut(sec_id) {
            sec_set.remove(&child.id);
        }
        self.children_by_parent
            .entry(primary_id.to_string())
            .or_default()
            .insert(child.id.clone());

        if child.is_dir && !self.failed_dirs.contains(&child.id) {
            let old_key = (sec_id.to_string(), child.name.clone());
            if let Some(old_group) = work.dir_groups.get_mut(&old_key) {
                old_group.remove(&child.id);
                if old_group.is_empty() {
                    work.dir_groups.remove(&old_key);
                }
            }
            let new_key = (primary_id.to_string(), child.name.clone());
            let new_group = work.dir_groups.entry(new_key).or_default();
            new_group.insert(child.id.clone());
            if new_group.len() > 1 {
                let (prim_path, prim_depth) = self.resolve_path(primary_id);
                let sub_group_path = format!("{}/{}", prim_path.trim_end_matches('/'), child.name);
                if self.in_scope(&sub_group_path) {
                    work.worklist.insert((
                        prim_depth,
                        prim_path,
                        child.name,
                        primary_id.to_string(),
                    ));
                }
            }
        }

        self.report.children_moved += 1;
        self.push_action(
            "move_child",
            child.path,
            child.id,
            format!("从重复目录 {} 移入主目录 {}", sec_id, primary_id),
        );
    }

    /// Shared in-memory graph update for a trashed or renamed file.
    pub(in crate::engine::dedupe) fn apply_file_op_success(&mut self, op: PlannedFileOp) {
        match op {
            PlannedFileOp::Trash {
                node_id,
                fpath,
                hint_path,
                hint_is_dir,
                hint_is_deleted,
                action_kind,
                detail,
                counter,
                ..
            } => {
                if let Some(removed_node) = self.nodes_map.remove(&node_id) {
                    if let Some(siblings) = self.children_by_parent.get_mut(&removed_node.parent_id)
                    {
                        siblings.remove(&node_id);
                    }
                }
                self.path_cache.remove(&node_id);
                match counter {
                    FileOpCounter::ZeroByte => self.report.zero_byte_files_trashed += 1,
                    FileOpCounter::Identical => self.report.identical_files_trashed += 1,
                    FileOpCounter::MismatchTrash => self.report.mismatch_files_trashed += 1,
                }
                self.rclone_hints.push(RcloneRefreshHint {
                    path: hint_path,
                    is_dir: hint_is_dir,
                    is_deleted: hint_is_deleted,
                });
                self.push_action(action_kind, fpath, node_id, detail);
            }
            PlannedFileOp::Rename {
                node_id,
                fpath,
                ppath,
                new_name,
                detail,
            } => {
                if let Some(entry) = self.nodes_map.get_mut(&node_id) {
                    entry.name = new_name;
                }
                self.path_cache.remove(&node_id);
                self.report.mismatch_files_renamed += 1;
                self.rclone_hints.push(RcloneRefreshHint {
                    path: ppath,
                    is_dir: true,
                    is_deleted: false,
                });
                self.push_action("rename_conflict_file", fpath, node_id, detail);
            }
        }
    }

    /// Shared in-memory graph update for a pruned empty directory.
    pub(in crate::engine::dedupe) fn apply_pruned_empty_dir(
        &mut self,
        did: String,
        dpath: String,
        empty_by_depth: &mut BTreeMap<usize, BTreeSet<(String, String)>>,
    ) {
        if let Some(removed_node) = self.nodes_map.remove(&did) {
            self.path_cache.remove(&did);
            self.children_by_parent.remove(&did);
            let pid = removed_node.parent_id;
            if let Some(parent_children) = self.children_by_parent.get_mut(&pid) {
                parent_children.remove(&did);
            }
            let parent_now_empty = self.children_by_parent.get(&pid).map_or(0, HashSet::len) == 0;
            let parent_is_prunable = parent_now_empty
                && self.nodes_map.get(&pid).is_some_and(|p| {
                    p.is_dir && p.id != self.drive_id && !self.failed_dirs.contains(&p.id)
                });
            if parent_is_prunable {
                let (ppath, pdepth) = self.resolve_path(&pid);
                if self.strictly_under_scope(&ppath) {
                    empty_by_depth
                        .entry(pdepth)
                        .or_default()
                        .insert((ppath, pid));
                }
            }
        }
        self.report.empty_dirs_trashed += 1;
        self.rclone_hints.push(RcloneRefreshHint {
            path: dpath.clone(),
            is_dir: true,
            is_deleted: true,
        });
        self.push_action(
            "trash_empty_dir",
            dpath,
            did,
            "空目录移入回收站".to_string(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::model::{is_dedupe_cancelled, path_in_scope};
    use super::*;
    use crate::job_control::JobControl;
    use crate::models::{CloudNode, DriveDedupeOptions, DriveRecord};

    fn make_drive() -> DriveRecord {
        DriveRecord {
            drive_id: "drv1".to_string(),
            account_id: "a1".to_string(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".to_string(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Media".to_string(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        }
    }

    fn make_node(
        id: &str,
        parent_id: &str,
        name: &str,
        is_dir: bool,
        modified_time: i64,
    ) -> CloudNode {
        CloudNode {
            id: id.to_string(),
            drive_id: "drv1".to_string(),
            parent_id: parent_id.to_string(),
            name: name.to_string(),
            mime_type: if is_dir {
                "application/vnd.google-apps.folder".to_string()
            } else {
                "video/x-matroska".to_string()
            },
            is_dir,
            size: if is_dir { 0 } else { 100 },
            md5_checksum: String::new(),
            modified_time,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }
    }

    #[test]
    fn scope_cancellation_and_action_cap_behave_as_expected() {
        assert!(path_in_scope("/Media/TV", "/Media/TV/", "/Media/TV"));
        assert!(path_in_scope(
            "/Media/TV",
            "/Media/TV/",
            "/Media/TV/Show/E01.mkv"
        ));
        assert!(!path_in_scope("/Media/TV", "/Media/TV/", "/Media/TV2/Show"));

        assert!(!is_dedupe_cancelled(None));
        let ctrl = JobControl::new();
        assert!(!is_dedupe_cancelled(Some(&ctrl)));
        ctrl.cancel();
        assert!(is_dedupe_cancelled(Some(&ctrl)));

        let mut state =
            DedupeGraphState::new(&make_drive(), vec![], &DriveDedupeOptions::default());
        for i in 0..350 {
            state.push_action("test", format!("/Media/{i}"), format!("id_{i}"), "d".into());
        }
        assert_eq!(state.report.actions.len(), 300);
    }

    #[test]
    fn sort_dir_merge_candidates_breaks_ties_by_children_mtime_then_id() {
        let nodes = vec![
            make_node("drv1", "", "Media", true, 1),
            make_node("d_a", "drv1", "Dup", true, 100),
            make_node("d_b", "drv1", "Dup", true, 200),
            make_node("d_c", "drv1", "Dup", true, 200),
            make_node("d_most", "drv1", "Dup", true, 50),
            make_node("child1", "d_most", "f1.mkv", false, 1),
            make_node("child2", "d_most", "f2.mkv", false, 1),
        ];
        let state = DedupeGraphState::new(&make_drive(), nodes, &DriveDedupeOptions::default());
        let mut ids = vec![
            "d_a".to_string(),
            "d_c".to_string(),
            "d_b".to_string(),
            "d_most".to_string(),
        ];
        state.sort_dir_merge_candidates(&mut ids);
        assert_eq!(ids, vec!["d_most", "d_b", "d_c", "d_a"]);
    }

    #[test]
    fn apply_pruned_empty_dir_cascades_only_to_prunable_scoped_parents() {
        let opts = DriveDedupeOptions {
            path_prefix: "/Media/Scope".to_string(),
            ..Default::default()
        };
        let nodes = vec![
            make_node("drv1", "", "Media", true, 1),
            make_node("d_scope", "drv1", "Scope", true, 1),
            make_node("d_parent", "d_scope", "Parent", true, 1),
            make_node("d_leaf", "d_parent", "Leaf", true, 1),
        ];
        let mut state = DedupeGraphState::new(&make_drive(), nodes, &opts);
        let mut empty_by_depth = BTreeMap::new();

        // Pruning d_leaf makes d_parent empty and strictly under scope -> enqueued
        state.apply_pruned_empty_dir(
            "d_leaf".to_string(),
            "/Media/Scope/Parent/Leaf".to_string(),
            &mut empty_by_depth,
        );
        assert_eq!(state.report.empty_dirs_trashed, 1);
        assert_eq!(
            empty_by_depth
                .get(&3)
                .map(|s| s.contains(&("/Media/Scope/Parent".to_string(), "d_parent".to_string()))),
            Some(true)
        );

        // Pruning d_parent makes d_scope empty, but d_scope == scope_prefix (not strictly under) -> NOT enqueued
        empty_by_depth.clear();
        state.apply_pruned_empty_dir(
            "d_parent".to_string(),
            "/Media/Scope/Parent".to_string(),
            &mut empty_by_depth,
        );
        assert!(empty_by_depth.is_empty());
    }

    #[test]
    fn count_remaining_duplicate_groups_respects_scope_and_file_vs_dir() {
        let opts = DriveDedupeOptions {
            path_prefix: "/Media/In".to_string(),
            ..Default::default()
        };
        let nodes = vec![
            make_node("drv1", "", "Media", true, 1),
            make_node("d_in", "drv1", "In", true, 1),
            make_node("d_out", "drv1", "Out", true, 1),
            // Duplicate files in scope -> 1 group
            make_node("f1", "d_in", "dup.mkv", false, 1),
            make_node("f2", "d_in", "dup.mkv", false, 2),
            // File + dir with same name in scope -> NOT a duplicate group
            make_node("f_same", "d_in", "Same", false, 1),
            make_node("d_same", "d_in", "Same", true, 1),
            // Duplicate files out of scope -> ignored
            make_node("o1", "d_out", "dup.mkv", false, 1),
            make_node("o2", "d_out", "dup.mkv", false, 2),
        ];
        let mut state = DedupeGraphState::new(&make_drive(), nodes, &opts);
        assert_eq!(state.count_remaining_duplicate_groups(), 1);
    }
}
