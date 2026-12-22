use crate::db::BlockingReadDb;
use crate::models::CloudNode;
use anyhow::Result;
use std::collections::{HashMap, HashSet};

/// Pre-snapshotted SQLite/overlay data captured under `drive_locks` before `apply_changes_to_task_with_pool`
/// runs unlocked disk/metadata I/O, preventing races against concurrent `replace_drive_tree` commits.
#[derive(Default)]
pub(in crate::engine) struct IncrementalApplySnapshot {
    pub(in crate::engine) dir_subtrees: HashMap<String, Vec<(CloudNode, String)>>,
    pub(in crate::engine) surviving_siblings: HashMap<(String, String, String), bool>,
}

#[derive(Debug, Clone)]
pub(crate) struct ResolvedCloudChange {
    pub(crate) file_id: String,
    pub(crate) is_dir: bool,
    pub(crate) old_path: Option<String>,
    pub(crate) new_path: Option<String>,
    pub(crate) old_parent_id: String,
    pub(crate) old_name: String,
    pub(crate) old_md5: String,
    pub(crate) old_size: i64,
    pub(crate) new_node: Option<CloudNode>,
    #[allow(dead_code)]
    pub(crate) deleted_subtree_files: usize,
}

/// In-memory view of staged incremental mutations applied on top of SQLite `gd_nodes`.
/// Allows path resolution, subtree listing, and surviving-sibling checks to run identically
/// for both `dry_run` and real runs BEFORE committing to SQLite atomically with `start_page_token`.
#[derive(Debug, Default, Clone)]
pub(crate) struct StagedTreeOverlay {
    pub(crate) upserted: HashMap<String, CloudNode>,
    pub(in crate::engine) upserted_by_parent: HashMap<(String, String), HashSet<String>>,
    pub(super) upserted_by_parent_name: HashMap<(String, String, String), HashSet<String>>,
    pub(in crate::engine) resolved_paths: HashMap<String, Option<String>>,
    pub(in crate::engine) unresolved_path_ids: HashSet<String>,
    pub(super) resolved_children: HashMap<String, Vec<String>>,
    pub(crate) deleted_dir_ids: Vec<String>,
    pub(crate) deleted_file_ids: Vec<String>,
    pub(crate) deleted_id_set: HashSet<String>,
}

impl StagedTreeOverlay {
    pub(super) fn index_upserted_node(&mut self, node: &CloudNode) {
        if node.trashed || node.parent_id.is_empty() {
            return;
        }
        self.upserted_by_parent
            .entry((node.drive_id.clone(), node.parent_id.clone()))
            .or_default()
            .insert(node.id.clone());
        if !node.name.is_empty() {
            self.upserted_by_parent_name
                .entry((
                    node.drive_id.clone(),
                    node.parent_id.clone(),
                    node.name.clone(),
                ))
                .or_default()
                .insert(node.id.clone());
        }
    }

    pub(super) fn unindex_upserted_node(&mut self, node: &CloudNode) {
        if node.parent_id.is_empty() {
            return;
        }
        let parent_key = (node.drive_id.clone(), node.parent_id.clone());
        if let Some(bucket) = self.upserted_by_parent.get_mut(&parent_key) {
            bucket.remove(&node.id);
            if bucket.is_empty() {
                self.upserted_by_parent.remove(&parent_key);
            }
        }
        if !node.name.is_empty() {
            let key = (
                node.drive_id.clone(),
                node.parent_id.clone(),
                node.name.clone(),
            );
            if let Some(bucket) = self.upserted_by_parent_name.get_mut(&key) {
                bucket.remove(&node.id);
                if bucket.is_empty() {
                    self.upserted_by_parent_name.remove(&key);
                }
            }
        }
    }

    pub(crate) fn upsert(&mut self, node: CloudNode) {
        self.deleted_id_set.remove(&node.id);
        let id = node.id.clone();
        let is_dir = node.is_dir;
        let prev = self.upserted.remove(&id);
        let prev_was_dir = prev.as_ref().map(|p| p.is_dir).unwrap_or(false);
        if let Some(old) = prev {
            self.unindex_upserted_node(&old);
        }
        self.index_upserted_node(&node);
        self.upserted.insert(id.clone(), node);
        if !self.resolved_paths.is_empty() {
            if is_dir || prev_was_dir {
                self.resolved_paths.clear();
                self.unresolved_path_ids.clear();
                self.resolved_children.clear();
            } else {
                self.resolved_paths.remove(&id);
                self.unresolved_path_ids.remove(&id);
            }
        }
    }

    /// Inserts a missing ancestor directory fetched during Pass 2 orphan backfill.
    /// Because the ancestor was previously absent from both SQLite and the overlay, no
    /// already-resolved `Some(...)` path can depend on it; only `None` (unresolved orphan)
    /// cache entries need to be invalidated.
    pub(crate) fn upsert_backfilled_ancestor(&mut self, node: CloudNode) {
        self.deleted_id_set.remove(&node.id);
        let id = node.id.clone();
        if let Some(old) = self.upserted.remove(&id) {
            self.unindex_upserted_node(&old);
        }
        self.index_upserted_node(&node);
        self.upserted.insert(id, node);
        if !self.unresolved_path_ids.is_empty() {
            for unresolved_id in self.unresolved_path_ids.drain() {
                self.resolved_paths.remove(&unresolved_id);
            }
        }
    }

    pub(crate) fn mark_deleted_file(&mut self, file_id: String) {
        if let Some(old) = self.upserted.remove(&file_id) {
            self.unindex_upserted_node(&old);
        }
        self.resolved_paths.remove(&file_id);
        self.unresolved_path_ids.remove(&file_id);
        self.deleted_id_set.insert(file_id.clone());
        self.deleted_file_ids.push(file_id);
    }

    pub(crate) fn mark_deleted_dir(&mut self, folder_id: String) {
        if let Some(old) = self.upserted.remove(&folder_id) {
            self.unindex_upserted_node(&old);
        }
        if !self.resolved_paths.is_empty() {
            self.unresolved_path_ids.remove(&folder_id);
            if let Some(Some(_)) = self.resolved_paths.remove(&folder_id) {
                let mut stack = vec![folder_id.clone()];
                while let Some(cur) = stack.pop() {
                    if let Some(children) = self.resolved_children.remove(&cur) {
                        for child_id in children {
                            self.unresolved_path_ids.remove(&child_id);
                            if self.resolved_paths.remove(&child_id).is_some() {
                                stack.push(child_id);
                            }
                        }
                    }
                }
            }
        }
        self.deleted_id_set.insert(folder_id.clone());
        self.deleted_dir_ids.push(folder_id);
    }

    pub(crate) fn has_resolved_path(&self, id: &str) -> bool {
        matches!(self.resolved_paths.get(id), Some(Some(_)))
    }

    pub(in crate::engine) fn get_effective_node(
        &self,
        db: &BlockingReadDb,
        id: &str,
    ) -> Result<Option<CloudNode>> {
        if self.deleted_id_set.contains(id) {
            return Ok(None);
        }
        if let Some(n) = self.upserted.get(id) {
            return Ok(if n.trashed { None } else { Some(n.clone()) });
        }
        match db.get_node(id)? {
            Some(n) if !n.trashed => Ok(Some(n)),
            _ => Ok(None),
        }
    }

    pub(crate) fn ordered_upserts(&self) -> Vec<CloudNode> {
        let mut v: Vec<CloudNode> = self.upserted.values().cloned().collect();
        // Directories first so parent rows exist before children
        v.sort_by_key(|n| !n.is_dir);
        v
    }
}
