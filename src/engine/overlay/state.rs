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
    pub(super) resolved_children: HashMap<String, HashSet<String>>,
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
        if self.deleted_id_set.remove(&node.id) {
            self.deleted_file_ids.retain(|x| x != &node.id);
            self.deleted_dir_ids.retain(|x| x != &node.id);
        }
        let id = node.id.clone();
        let is_dir = node.is_dir;
        let prev = self.upserted.remove(&id);
        let prev_was_dir = prev.as_ref().is_some_and(|p| p.is_dir);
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
        if self.deleted_id_set.remove(&node.id) {
            self.deleted_file_ids.retain(|x| x != &node.id);
            self.deleted_dir_ids.retain(|x| x != &node.id);
        }
        let id = node.id.clone();
        let replaced_resolved = self.has_resolved_path(&id);
        if let Some(old) = self.upserted.remove(&id) {
            self.unindex_upserted_node(&old);
        }
        self.index_upserted_node(&node);
        self.upserted.insert(id, node);
        if replaced_resolved {
            self.resolved_paths.clear();
            self.unresolved_path_ids.clear();
            self.resolved_children.clear();
        } else if !self.unresolved_path_ids.is_empty() {
            for unresolved_id in self.unresolved_path_ids.drain() {
                self.resolved_paths.remove(&unresolved_id);
            }
        }
    }

    fn evict_resolved_subtree(&mut self, folder_id: &str) {
        if self.resolved_paths.is_empty() {
            return;
        }
        self.unresolved_path_ids.remove(folder_id);
        if let Some(Some(_)) = self.resolved_paths.remove(folder_id) {
            let mut stack = vec![folder_id.to_string()];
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

    pub(crate) fn mark_deleted_file(&mut self, file_id: String) {
        if let Some(old) = self.upserted.remove(&file_id) {
            self.unindex_upserted_node(&old);
        }
        self.evict_resolved_subtree(&file_id);
        if self.deleted_id_set.insert(file_id.clone()) {
            self.deleted_file_ids.push(file_id);
        }
    }

    pub(crate) fn mark_deleted_dir(&mut self, folder_id: String) {
        if let Some(old) = self.upserted.remove(&folder_id) {
            self.unindex_upserted_node(&old);
        }
        self.evict_resolved_subtree(&folder_id);
        if self.deleted_id_set.insert(folder_id.clone()) {
            self.deleted_dir_ids.push(folder_id);
        } else if self.deleted_file_ids.iter().any(|x| x == &folder_id) {
            self.deleted_file_ids.retain(|x| x != &folder_id);
            if !self.deleted_dir_ids.iter().any(|x| x == &folder_id) {
                self.deleted_dir_ids.push(folder_id);
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;

    fn make_node(id: &str, parent_id: &str, name: &str, is_dir: bool, trashed: bool) -> CloudNode {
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
            size: if is_dir { 0 } else { 64 },
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed,
        }
    }

    #[test]
    fn ordered_upserts_places_directories_before_files() {
        let mut ov = StagedTreeOverlay::default();
        ov.upsert(make_node("f1", "d1", "a.mkv", false, false));
        ov.upsert(make_node("d1", "drv1", "Movies", true, false));
        ov.upsert(make_node("f2", "d1", "b.mkv", false, false));
        ov.upsert(make_node("drv1", "", "Root", true, false));

        let ordered = ov.ordered_upserts();
        let first_file_idx = ordered.iter().position(|n| !n.is_dir).unwrap();
        assert!(ordered[..first_file_idx].iter().all(|n| n.is_dir));
        assert!(ordered[first_file_idx..].iter().all(|n| !n.is_dir));
    }

    #[test]
    fn upsert_and_backfill_invalidation_and_recursive_dir_delete() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("state.db")).unwrap();
        let bdb = db.blocking();
        let mut ov = StagedTreeOverlay::default();

        ov.upsert(make_node("drv1", "", "Root", true, false));
        ov.upsert(make_node("d1", "drv1", "Shows", true, false));
        ov.upsert(make_node("d2", "d1", "S01", true, false));
        ov.upsert(make_node("f1", "d2", "ep1.mkv", false, false));
        ov.upsert(make_node("f_other", "drv1", "other.mkv", false, false));
        ov.upsert(make_node(
            "f_orphan",
            "missing_dir",
            "orphan.mkv",
            false,
            false,
        ));

        assert_eq!(
            ov.resolve_node_path_cached(&bdb, "f1").unwrap(),
            Some("/Root/Shows/S01/ep1.mkv".to_string())
        );
        assert_eq!(
            ov.resolve_node_path_cached(&bdb, "f_other").unwrap(),
            Some("/Root/other.mkv".to_string())
        );
        assert_eq!(ov.resolve_node_path_cached(&bdb, "f_orphan").unwrap(), None);
        assert!(ov.has_resolved_path("f1"));
        assert!(!ov.has_resolved_path("f_orphan"));

        // File upsert only invalidates that file, preserving unrelated resolved paths
        ov.upsert(make_node("f_other", "drv1", "renamed.mkv", false, false));
        assert!(!ov.has_resolved_path("f_other"));
        assert!(ov.has_resolved_path("f1"));

        // Backfilling a missing ancestor clears only unresolved entries, preserving resolved ones
        ov.upsert_backfilled_ancestor(make_node("missing_dir", "drv1", "Backfilled", true, false));
        assert!(ov.has_resolved_path("f1"));
        assert!(ov.unresolved_path_ids.is_empty());
        assert_eq!(
            ov.resolve_node_path_cached(&bdb, "f_orphan").unwrap(),
            Some("/Root/Backfilled/orphan.mkv".to_string())
        );

        // Deleting a directory recursively evicts cached descendants
        ov.mark_deleted_dir("d1".to_string());
        assert!(!ov.has_resolved_path("d1"));
        assert!(!ov.has_resolved_path("d2"));
        assert!(!ov.has_resolved_path("f1"));
        assert!(ov.has_resolved_path("f_orphan"));
        assert!(ov.get_effective_node(&bdb, "d1").unwrap().is_none());

        // Trashed upserted node returns None from get_effective_node
        ov.upsert(make_node("f_trashed", "drv1", "t.mkv", false, true));
        assert!(ov.get_effective_node(&bdb, "f_trashed").unwrap().is_none());

        // Deleting a node previously upserted as a dir via mark_deleted_file still evicts descendants
        ov.upsert(make_node("d_mistyped", "drv1", "Mistyped", true, false));
        ov.upsert(make_node("f_child", "d_mistyped", "c.mkv", false, false));
        assert_eq!(
            ov.resolve_node_path_cached(&bdb, "f_child").unwrap(),
            Some("/Root/Mistyped/c.mkv".to_string())
        );
        ov.mark_deleted_file("d_mistyped".to_string());
        assert!(!ov.has_resolved_path("d_mistyped"));
        assert!(!ov.has_resolved_path("f_child"));
    }

    #[test]
    fn delete_deduplication_upgrade_and_upsert_resurrection_keep_lists_consistent() {
        let mut ov = StagedTreeOverlay::default();

        ov.mark_deleted_file("f1".to_string());
        ov.mark_deleted_file("f1".to_string());
        assert_eq!(ov.deleted_file_ids, vec!["f1".to_string()]);
        assert!(ov.deleted_dir_ids.is_empty());

        // Upgrading a file deletion to a directory deletion moves the ID without duplicates.
        ov.mark_deleted_dir("f1".to_string());
        ov.mark_deleted_dir("f1".to_string());
        assert!(ov.deleted_file_ids.is_empty());
        assert_eq!(ov.deleted_dir_ids, vec!["f1".to_string()]);

        // Upserting a previously deleted node clears it from all deletion tracking structures.
        ov.upsert(make_node("f1", "drv1", "revived.mkv", false, false));
        assert!(!ov.deleted_id_set.contains("f1"));
        assert!(ov.deleted_file_ids.is_empty());
        assert!(ov.deleted_dir_ids.is_empty());

        // Backfilling a previously deleted ancestor also clears deletion lists.
        ov.mark_deleted_dir("d_back".to_string());
        ov.upsert_backfilled_ancestor(make_node("d_back", "drv1", "Back", true, false));
        assert!(!ov.deleted_id_set.contains("d_back"));
        assert!(ov.deleted_dir_ids.is_empty());
    }
}
