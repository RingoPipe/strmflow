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
