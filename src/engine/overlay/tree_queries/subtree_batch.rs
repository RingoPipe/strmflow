use super::super::StagedTreeOverlay;
use crate::db::{BlockingReadDb, Database};
use crate::models::CloudNode;
use anyhow::Result;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct DbSubtreeCache {
    by_parent: HashMap<String, Vec<CloudNode>>,
    queried_dirs: HashSet<String>,
    seen_ids: HashSet<String>,
    pending_query_dirs: Vec<String>,
}

impl DbSubtreeCache {
    fn new(initial_dirs: Vec<String>) -> Self {
        Self {
            pending_query_dirs: initial_dirs,
            ..Self::default()
        }
    }

    fn fetch_pending(&mut self, db: &BlockingReadDb, drive_id: &str) -> Result<()> {
        if self.pending_query_dirs.is_empty() {
            return Ok(());
        }
        let mut to_query = Vec::new();
        for dir_id in self.pending_query_dirs.drain(..) {
            if self.queried_dirs.insert(dir_id.clone()) {
                to_query.push(dir_id);
            }
        }
        if !to_query.is_empty() {
            for desc in db.list_active_descendants_for_dirs(drive_id, &to_query)? {
                if desc.is_dir {
                    self.queried_dirs.insert(desc.id.clone());
                }
                if self.seen_ids.insert(desc.id.clone()) {
                    self.by_parent
                        .entry(desc.parent_id.clone())
                        .or_default()
                        .push(desc);
                }
            }
        }
        Ok(())
    }

    fn queue_if_unqueried(&mut self, dir_id: &str) {
        if !self.queried_dirs.contains(dir_id) {
            self.pending_query_dirs.push(dir_id.to_string());
        }
    }

    fn children_for(&self, dir_id: &str) -> Option<&[CloudNode]> {
        self.by_parent.get(dir_id).map(Vec::as_slice)
    }
}

fn dedup_root_ids(root_folder_ids: &[String]) -> Vec<String> {
    let mut unique_roots: Vec<String> = Vec::with_capacity(root_folder_ids.len());
    let mut seen_roots: HashSet<&str> = HashSet::with_capacity(root_folder_ids.len());
    for root_id in root_folder_ids {
        if seen_roots.insert(root_id.as_str()) {
            unique_roots.push(root_id.clone());
        }
    }
    unique_roots
}

fn join_rel_path(prefix: &str, seg: String) -> String {
    if prefix.is_empty() {
        seg
    } else {
        format!("{}/{}", prefix, seg)
    }
}

impl StagedTreeOverlay {
    fn merged_children_for_dir(
        &self,
        drive_id: &str,
        dir_id: &str,
        db_children: Option<&[CloudNode]>,
    ) -> HashMap<String, CloudNode> {
        let mut children: HashMap<String, CloudNode> = HashMap::new();
        if let Some(db_children) = db_children {
            for db_child in db_children {
                if self.deleted_id_set.contains(&db_child.id) {
                    continue;
                }
                if let Some(ov) = self.upserted.get(&db_child.id) {
                    if !ov.trashed && ov.parent_id == dir_id {
                        children.insert(ov.id.clone(), ov.clone());
                    }
                } else {
                    children.insert(db_child.id.clone(), db_child.clone());
                }
            }
        }
        if let Some(ov_ids) = self
            .upserted_by_parent
            .get(&(drive_id.to_string(), dir_id.to_string()))
        {
            for ov_id in ov_ids {
                if self.deleted_id_set.contains(ov_id) {
                    continue;
                }
                if let Some(ov) = self.upserted.get(ov_id) {
                    if !ov.trashed {
                        children.insert(ov.id.clone(), ov.clone());
                    }
                }
            }
        }
        children
    }

    pub(crate) fn list_subtrees_files_with_rel_path_batch(
        &self,
        db: &BlockingReadDb,
        drive_id: &str,
        root_folder_ids: &[String],
    ) -> Result<HashMap<String, Vec<(CloudNode, String)>>> {
        if root_folder_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let unique_roots = dedup_root_ids(root_folder_ids);
        let mut db_cache = DbSubtreeCache::new(unique_roots.clone());
        let mut outs: Vec<Vec<(CloudNode, String)>> = vec![Vec::new(); unique_roots.len()];
        let mut visited_dirs_per_root: Vec<HashSet<String>> = unique_roots
            .iter()
            .map(|root_id| {
                let mut s = HashSet::new();
                s.insert(root_id.clone());
                s
            })
            .collect();
        let mut frontier: Vec<(usize, String, String)> = unique_roots
            .iter()
            .enumerate()
            .map(|(idx, root_id)| (idx, root_id.clone(), String::new()))
            .collect();

        while !frontier.is_empty() {
            db_cache.fetch_pending(db, drive_id)?;

            let mut next_frontier: Vec<(usize, String, String)> = Vec::new();
            for (root_idx, dir_id, prefix) in frontier {
                let children =
                    self.merged_children_for_dir(drive_id, &dir_id, db_cache.children_for(&dir_id));
                for child in children.into_values() {
                    let seg = Database::sanitize_drive_segment(&child.name);
                    let rel = join_rel_path(&prefix, seg);
                    if child.is_dir && visited_dirs_per_root[root_idx].insert(child.id.clone()) {
                        db_cache.queue_if_unqueried(&child.id);
                        next_frontier.push((root_idx, child.id.clone(), rel.clone()));
                    }
                    outs[root_idx].push((child, rel));
                }
            }
            frontier = next_frontier;
        }

        let mut result = HashMap::with_capacity(unique_roots.len());
        for (root_id, entries) in unique_roots.into_iter().zip(outs) {
            result.insert(root_id, entries);
        }
        Ok(result)
    }

    pub(crate) fn list_subtree_files_with_rel_path(
        &self,
        db: &BlockingReadDb,
        drive_id: &str,
        root_folder_id: &str,
    ) -> Result<Vec<(CloudNode, String)>> {
        let mut batched = self.list_subtrees_files_with_rel_path_batch(
            db,
            drive_id,
            &[root_folder_id.to_string()],
        )?;
        Ok(batched.remove(root_folder_id).unwrap_or_default())
    }
}
