use super::StagedTreeOverlay;
use crate::db::{BlockingReadDb, Database};
use anyhow::Result;
use std::collections::HashSet;

impl StagedTreeOverlay {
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
}
