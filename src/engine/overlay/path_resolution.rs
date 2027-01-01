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
                        .insert(nid);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::CloudNode;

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
            size: if is_dir { 0 } else { 100 },
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed,
        }
    }

    #[test]
    fn resolve_node_path_cached_handles_empty_id_cycles_and_batch_none() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("path_res.db")).unwrap();
        let bdb = db.blocking();
        let mut ov = StagedTreeOverlay::default();

        assert_eq!(ov.resolve_node_path_cached(&bdb, "").unwrap(), None);

        // Two-node cycle must terminate cleanly and cache unresolved entries
        ov.upsert(make_node("cyc_a", "cyc_b", "A", true, false));
        ov.upsert(make_node("cyc_b", "cyc_a", "B", true, false));
        assert_eq!(ov.resolve_node_path_cached(&bdb, "cyc_a").unwrap(), None);
        assert!(ov.unresolved_path_ids.contains("cyc_a"));

        // Valid chain + batch resolution with None slot
        ov.upsert(make_node("drv1", "", "Root", true, false));
        ov.upsert(make_node("f1", "drv1", "ep1.mkv", false, false));
        let batch = ov
            .resolve_node_paths_batch_cached(
                &bdb,
                &[None, Some("f1".to_string()), Some("missing".to_string())],
            )
            .unwrap();
        assert_eq!(batch, vec![None, Some("/Root/ep1.mkv".to_string()), None]);
    }

    #[test]
    fn find_first_missing_ancestor_respects_root_hops_failed_cycles_and_trashed() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("anc.db")).unwrap();
        let bdb = db.blocking();
        let mut ov = StagedTreeOverlay::default();
        let empty_failed = HashSet::new();

        // Already at drive root or max_hops == 0
        assert_eq!(
            ov.find_first_missing_ancestor(&bdb, "drv1", "drv1", 10, &empty_failed)
                .unwrap(),
            (None, 0)
        );
        assert_eq!(
            ov.find_first_missing_ancestor(&bdb, "drv1", "missing_parent", 0, &empty_failed)
                .unwrap(),
            (None, 0)
        );

        // Failed parent stops immediately
        let mut failed = HashSet::new();
        failed.insert("missing_parent".to_string());
        assert_eq!(
            ov.find_first_missing_ancestor(&bdb, "drv1", "missing_parent", 10, &failed)
                .unwrap(),
            (None, 0)
        );

        // Trashed ancestor in overlay is NOT backfilled
        ov.upsert(make_node("trashed_dir", "missing_parent", "T", true, true));
        assert_eq!(
            ov.find_first_missing_ancestor(&bdb, "drv1", "trashed_dir", 10, &empty_failed)
                .unwrap(),
            (None, 0)
        );

        // Cycle stops cleanly without requesting backfill
        ov.upsert(make_node("c1", "c2", "C1", true, false));
        ov.upsert(make_node("c2", "c1", "C2", true, false));
        assert_eq!(
            ov.find_first_missing_ancestor(&bdb, "drv1", "c1", 10, &empty_failed)
                .unwrap(),
            (None, 2)
        );

        // Alive child pointing to missing parent returns that missing parent with hop count 1
        ov.upsert(make_node(
            "d_alive",
            "missing_grandparent",
            "D",
            true,
            false,
        ));
        assert_eq!(
            ov.find_first_missing_ancestor(&bdb, "drv1", "d_alive", 10, &empty_failed)
                .unwrap(),
            (Some("missing_grandparent".to_string()), 1)
        );
    }
}
