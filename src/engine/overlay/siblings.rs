use super::StagedTreeOverlay;
use crate::db::BlockingReadDb;
use anyhow::Result;
use std::collections::HashMap;

impl StagedTreeOverlay {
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
}
