use super::StagedTreeOverlay;
use crate::db::{BlockingReadDb, Database};
use crate::models::CloudNode;
use anyhow::Result;
use std::collections::{HashMap, HashSet};

impl StagedTreeOverlay {
    pub(crate) fn list_subtrees_files_with_rel_path_batch(
        &self,
        db: &BlockingReadDb,
        drive_id: &str,
        root_folder_ids: &[String],
    ) -> Result<HashMap<String, Vec<(CloudNode, String)>>> {
        if root_folder_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let mut unique_roots: Vec<String> = Vec::with_capacity(root_folder_ids.len());
        let mut seen_roots: HashSet<&str> = HashSet::with_capacity(root_folder_ids.len());
        for root_id in root_folder_ids {
            if seen_roots.insert(root_id.as_str()) {
                unique_roots.push(root_id.clone());
            }
        }

        let mut db_by_parent: HashMap<String, Vec<CloudNode>> = HashMap::new();
        let mut queried_db_dirs: HashSet<String> = HashSet::new();
        let mut seen_db_ids: HashSet<String> = HashSet::new();
        let mut pending_db_query_dirs: Vec<String> = unique_roots.clone();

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
            if !pending_db_query_dirs.is_empty() {
                let mut to_query = Vec::new();
                for dir_id in pending_db_query_dirs.drain(..) {
                    if queried_db_dirs.insert(dir_id.clone()) {
                        to_query.push(dir_id);
                    }
                }
                if !to_query.is_empty() {
                    for desc in db.list_active_descendants_for_dirs(drive_id, &to_query)? {
                        if desc.is_dir {
                            queried_db_dirs.insert(desc.id.clone());
                        }
                        if seen_db_ids.insert(desc.id.clone()) {
                            db_by_parent
                                .entry(desc.parent_id.clone())
                                .or_default()
                                .push(desc);
                        }
                    }
                }
            }

            let mut next_frontier: Vec<(usize, String, String)> = Vec::new();
            for (root_idx, dir_id, prefix) in frontier {
                let mut children: HashMap<String, CloudNode> = HashMap::new();
                if let Some(db_children) = db_by_parent.get(&dir_id) {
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
                    .get(&(drive_id.to_string(), dir_id.clone()))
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

                for child in children.into_values() {
                    let seg = Database::sanitize_drive_segment(&child.name);
                    let rel = if prefix.is_empty() {
                        seg
                    } else {
                        format!("{}/{}", prefix, seg)
                    };
                    if child.is_dir && visited_dirs_per_root[root_idx].insert(child.id.clone()) {
                        if !queried_db_dirs.contains(&child.id) {
                            pending_db_query_dirs.push(child.id.clone());
                        }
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

    pub(crate) fn find_folder_id_by_path(
        &self,
        db: &BlockingReadDb,
        drive_id: &str,
        cloud_path: &str,
    ) -> Result<Option<String>> {
        self.find_folder_id_by_path_with_mode(db, drive_id, cloud_path, cfg!(windows))
    }

    pub(crate) fn find_folder_id_by_path_with_mode(
        &self,
        db: &BlockingReadDb,
        drive_id: &str,
        cloud_path: &str,
        windows_fallback: bool,
    ) -> Result<Option<String>> {
        fn segment_matches(node_name: &str, seg: &str, windows_fallback: bool) -> bool {
            if node_name == seg {
                return true;
            }
            let drive_sanitized = Database::sanitize_drive_segment(node_name);
            if drive_sanitized == seg {
                return true;
            }
            windows_fallback
                && crate::path_utils::sanitize_windows_local_segment(&drive_sanitized) == seg
        }

        let trimmed = cloud_path.trim().trim_matches('/');
        if trimmed.is_empty() {
            return Ok(Some(drive_id.to_string()));
        }
        let segments: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
        let Some(root_node) = self.get_effective_node(db, drive_id)? else {
            return Ok(None);
        };
        let mut idx = 0;
        if !segments.is_empty() && segment_matches(&root_node.name, segments[0], windows_fallback) {
            idx = 1;
        }
        let mut cur_id = drive_id.to_string();
        for seg in &segments[idx..] {
            let mut found: Option<String> = None;
            if let Some(child_ids) = self
                .upserted_by_parent
                .get(&(drive_id.to_string(), cur_id.clone()))
            {
                for child_id in child_ids {
                    if self.deleted_id_set.contains(child_id) {
                        continue;
                    }
                    if let Some(ov) = self.upserted.get(child_id) {
                        if ov.is_dir
                            && !ov.trashed
                            && segment_matches(&ov.name, seg, windows_fallback)
                        {
                            found = Some(ov.id.clone());
                            break;
                        }
                    }
                }
            }
            if found.is_none() {
                for db_child in db.list_direct_children_alive(drive_id, &cur_id)? {
                    if self.deleted_id_set.contains(&db_child.id) {
                        continue;
                    }
                    if let Some(ov) = self.upserted.get(&db_child.id) {
                        if ov.trashed || ov.parent_id != cur_id || !ov.is_dir {
                            continue;
                        }
                        if segment_matches(&ov.name, seg, windows_fallback) {
                            found = Some(ov.id.clone());
                            break;
                        }
                    } else if db_child.is_dir
                        && segment_matches(&db_child.name, seg, windows_fallback)
                    {
                        found = Some(db_child.id);
                        break;
                    }
                }
            }
            match found {
                Some(nid) => cur_id = nid,
                None => return Ok(None),
            }
        }
        Ok(Some(cur_id))
    }
}
