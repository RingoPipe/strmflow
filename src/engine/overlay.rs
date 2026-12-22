use crate::db::{BlockingReadDb, Database};
use crate::models::*;
use anyhow::Result;
use std::collections::{HashMap, HashSet};

/// Pre-snapshotted SQLite/overlay data captured under `drive_locks` before `apply_changes_to_task_with_pool`
/// runs unlocked disk/metadata I/O, preventing races against concurrent `replace_drive_tree` commits.
#[derive(Default)]
pub(super) struct IncrementalApplySnapshot {
    pub(super) dir_subtrees: HashMap<String, Vec<(CloudNode, String)>>,
    pub(super) surviving_siblings: HashMap<(String, String, String), bool>,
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
    pub(super) upserted_by_parent: HashMap<(String, String), HashSet<String>>,
    upserted_by_parent_name: HashMap<(String, String, String), HashSet<String>>,
    pub(super) resolved_paths: HashMap<String, Option<String>>,
    pub(super) unresolved_path_ids: HashSet<String>,
    resolved_children: HashMap<String, Vec<String>>,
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

    pub(super) fn get_effective_node(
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

    #[cfg(test)]
    pub(crate) fn resolve_node_path(
        &self,
        db: &BlockingReadDb,
        id: &str,
    ) -> Result<Option<String>> {
        if let Some(cached) = self.resolved_paths.get(id) {
            return Ok(cached.clone());
        }
        let mut parts = Vec::new();
        let mut cur = id.to_string();
        let mut visited = HashSet::new();
        while !cur.is_empty() {
            if let Some(cached) = self.resolved_paths.get(&cur) {
                return Ok(cached.as_ref().map(|base| {
                    if parts.is_empty() {
                        base.clone()
                    } else {
                        parts.reverse();
                        format!("{}/{}", base, parts.join("/"))
                    }
                }));
            }
            if !visited.insert(cur.clone()) {
                return Ok(None);
            }
            let Some(node) = self.get_effective_node(db, &cur)? else {
                return Ok(None);
            };
            parts.push(Database::sanitize_drive_segment(&node.name));
            if node.parent_id.is_empty() || node.id == node.drive_id {
                parts.reverse();
                return Ok(Some(format!("/{}", parts.join("/"))));
            }
            cur = node.parent_id;
        }
        Ok(None)
    }

    pub(crate) fn resolve_node_path_cached(
        &mut self,
        db: &BlockingReadDb,
        id: &str,
    ) -> Result<Option<String>> {
        if id.is_empty() {
            return Ok(None);
        }
        if let Some(cached) = self.resolved_paths.get(id) {
            return Ok(cached.clone());
        }
        let mut chain: Vec<(String, String, String)> = Vec::new();
        let mut cur = id.to_string();
        let mut visited = HashSet::new();
        let base_path: Option<String> = loop {
            if let Some(cached) = self.resolved_paths.get(&cur) {
                break cached.clone();
            }
            if !visited.insert(cur.clone()) {
                break None;
            }
            let Some(node) = self.get_effective_node(db, &cur)? else {
                self.resolved_paths.insert(cur.clone(), None);
                self.unresolved_path_ids.insert(cur);
                break None;
            };
            let seg = Database::sanitize_drive_segment(&node.name);
            if node.parent_id.is_empty() || node.id == node.drive_id {
                let root_path = format!("/{}", seg);
                self.resolved_paths
                    .insert(node.id.clone(), Some(root_path.clone()));
                self.unresolved_path_ids.remove(&node.id);
                break Some(root_path);
            }
            let parent_id = node.parent_id;
            chain.push((node.id, parent_id.clone(), seg));
            cur = parent_id;
        };

        match base_path {
            Some(mut acc) => {
                for (nid, parent_id, seg) in chain.into_iter().rev() {
                    acc = format!("{}/{}", acc, seg);
                    self.resolved_paths.insert(nid.clone(), Some(acc.clone()));
                    self.unresolved_path_ids.remove(&nid);
                    self.resolved_children
                        .entry(parent_id)
                        .or_default()
                        .push(nid);
                }
                Ok(Some(acc))
            }
            None => {
                for (nid, _, _) in chain {
                    self.resolved_paths.insert(nid.clone(), None);
                    self.unresolved_path_ids.insert(nid);
                }
                Ok(None)
            }
        }
    }

    pub(crate) fn resolve_node_paths_batch_cached(
        &mut self,
        db: &BlockingReadDb,
        ids: &[Option<String>],
    ) -> Result<Vec<Option<String>>> {
        let mut out = Vec::with_capacity(ids.len());
        for maybe_id in ids {
            let path = match maybe_id {
                Some(id) => self.resolve_node_path_cached(db, id)?,
                None => None,
            };
            out.push(path);
        }
        Ok(out)
    }

    /// Walks ancestors from `start_parent_id` inside a single blocking DB session and returns the
    /// first missing ancestor ID that needs to be fetched from Google Drive, or `None` if the
    /// chain reaches the drive root / a cycle / a previously failed parent / `max_hops`.
    pub(crate) fn find_first_missing_ancestor(
        &self,
        db: &BlockingReadDb,
        drive_id: &str,
        start_parent_id: &str,
        max_hops: usize,
        failed_parent_ids: &HashSet<String>,
    ) -> Result<(Option<String>, usize)> {
        let mut cur_pid = start_parent_id.to_string();
        let mut hops = 0usize;
        let mut visited = HashSet::new();
        while !cur_pid.is_empty() && cur_pid != drive_id && hops < max_hops {
            if !visited.insert(cur_pid.clone()) || failed_parent_ids.contains(&cur_pid) {
                return Ok((None, hops));
            }
            if self.has_resolved_path(&cur_pid) {
                return Ok((None, hops));
            }
            if let Some(existing) = self.get_effective_node(db, &cur_pid)? {
                cur_pid = existing.parent_id;
                hops += 1;
                continue;
            }
            if self.upserted.contains_key(&cur_pid) || db.get_node(&cur_pid)?.is_some() {
                // Present in overlay or DB as trashed/deleted: do not backfill.
                return Ok((None, hops));
            }
            return Ok((Some(cur_pid), hops));
        }
        Ok((None, hops))
    }

    #[cfg(test)]
    pub(crate) fn find_surviving_sibling(
        &self,
        db: &BlockingReadDb,
        drive_id: &str,
        parent_id: &str,
        name: &str,
        excluded_id: &str,
    ) -> Result<bool> {
        if parent_id.is_empty() || name.is_empty() {
            return Ok(false);
        }
        // Check newly upserted/moved-in alive siblings first via O(1) secondary index
        let key = (
            drive_id.to_string(),
            parent_id.to_string(),
            name.to_string(),
        );
        if let Some(candidates) = self.upserted_by_parent_name.get(&key) {
            for id in candidates {
                if id != excluded_id && !self.deleted_id_set.contains(id) {
                    if let Some(n) = self.upserted.get(id) {
                        if !n.trashed {
                            return Ok(true);
                        }
                    }
                }
            }
        }
        // Check existing DB siblings that were NOT deleted or moved/renamed away in this batch
        for n in db.list_siblings_by_name(drive_id, parent_id, name)? {
            if n.id == excluded_id || self.deleted_id_set.contains(&n.id) {
                continue;
            }
            if let Some(updated) = self.upserted.get(&n.id) {
                if updated.trashed || updated.parent_id != parent_id || updated.name != name {
                    continue;
                }
            }
            // Ensure ancestor wasn't deleted as a whole folder in this batch
            if self.resolve_node_path(db, &n.id)?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn find_surviving_siblings_batch(
        &mut self,
        db: &BlockingReadDb,
        drive_id: &str,
        queries: &[(String, String, String)],
    ) -> Result<HashMap<(String, String, String), bool>> {
        let mut out: HashMap<(String, String, String), bool> =
            HashMap::with_capacity(queries.len());
        let mut pending_db_queries: Vec<(String, String, String)> = Vec::new();
        let mut db_lookup_pairs: Vec<(String, String)> = Vec::new();

        for (parent_id, name, excluded_id) in queries {
            let result_key = (parent_id.clone(), name.clone(), excluded_id.clone());
            if out.contains_key(&result_key) {
                continue;
            }
            if parent_id.is_empty() || name.is_empty() {
                out.insert(result_key, false);
                continue;
            }

            let ov_key = (drive_id.to_string(), parent_id.clone(), name.clone());
            let mut found_in_overlay = false;
            if let Some(candidates) = self.upserted_by_parent_name.get(&ov_key) {
                for id in candidates {
                    if id != excluded_id && !self.deleted_id_set.contains(id) {
                        if let Some(n) = self.upserted.get(id) {
                            if !n.trashed {
                                found_in_overlay = true;
                                break;
                            }
                        }
                    }
                }
            }
            if found_in_overlay {
                out.insert(result_key, true);
                continue;
            }

            db_lookup_pairs.push((parent_id.clone(), name.clone()));
            pending_db_queries.push(result_key);
        }

        if !pending_db_queries.is_empty() {
            let db_candidates =
                db.list_sibling_ids_by_parent_and_names(drive_id, &db_lookup_pairs)?;
            for (parent_id, name, excluded_id) in pending_db_queries {
                let mut found = false;
                if let Some(cand_ids) = db_candidates.get(&(parent_id.clone(), name.clone())) {
                    for cand_id in cand_ids {
                        if cand_id == &excluded_id || self.deleted_id_set.contains(cand_id) {
                            continue;
                        }
                        if let Some(updated) = self.upserted.get(cand_id) {
                            if updated.trashed
                                || updated.parent_id != parent_id
                                || updated.name != name
                            {
                                continue;
                            }
                        }
                        if self.resolve_node_path_cached(db, cand_id)?.is_some() {
                            found = true;
                            break;
                        }
                    }
                }
                out.insert((parent_id, name, excluded_id), found);
            }
        }

        Ok(out)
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

    pub(crate) fn ordered_upserts(&self) -> Vec<CloudNode> {
        let mut v: Vec<CloudNode> = self.upserted.values().cloned().collect();
        // Directories first so parent rows exist before children
        v.sort_by_key(|n| !n.is_dir);
        v
    }
}
