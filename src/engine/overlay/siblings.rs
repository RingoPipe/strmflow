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
        if parent_id.is_empty() || name.is_empty() || self.deleted_id_set.contains(parent_id) {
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
            if parent_id.is_empty() || name.is_empty() || self.deleted_id_set.contains(parent_id) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::models::CloudNode;

    fn make_file(id: &str, parent_id: &str, name: &str, trashed: bool) -> CloudNode {
        CloudNode {
            id: id.to_string(),
            drive_id: "drv1".to_string(),
            parent_id: parent_id.to_string(),
            name: name.to_string(),
            mime_type: "video/x-matroska".to_string(),
            is_dir: false,
            size: 128,
            md5_checksum: String::new(),
            modified_time: 1,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed,
        }
    }

    #[test]
    fn find_surviving_siblings_batch_handles_empty_duplicates_excluded_and_trashed() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("sib.db")).unwrap();
        let bdb = db.blocking();
        let mut ov = StagedTreeOverlay::default();

        ov.upsert(make_file("alive_1", "p1", "ep1.mkv", false));
        ov.upsert(make_file("trashed_1", "p2", "ep2.mkv", true));
        ov.upsert(make_file("deleted_1", "p3", "ep3.mkv", false));
        ov.mark_deleted_file("deleted_1".to_string());

        let queries = vec![
            (String::new(), "ep1.mkv".to_string(), "x".to_string()),
            ("p1".to_string(), String::new(), "x".to_string()),
            ("p1".to_string(), "ep1.mkv".to_string(), "other".to_string()),
            ("p1".to_string(), "ep1.mkv".to_string(), "other".to_string()),
            (
                "p1".to_string(),
                "ep1.mkv".to_string(),
                "alive_1".to_string(),
            ),
            ("p2".to_string(), "ep2.mkv".to_string(), "other".to_string()),
            ("p3".to_string(), "ep3.mkv".to_string(), "other".to_string()),
        ];

        let res = ov
            .find_surviving_siblings_batch(&bdb, "drv1", &queries)
            .unwrap();
        assert_eq!(
            res.get(&(String::new(), "ep1.mkv".to_string(), "x".to_string())),
            Some(&false)
        );
        assert_eq!(
            res.get(&("p1".to_string(), String::new(), "x".to_string())),
            Some(&false)
        );
        assert_eq!(
            res.get(&("p1".to_string(), "ep1.mkv".to_string(), "other".to_string())),
            Some(&true)
        );
        assert_eq!(
            res.get(&(
                "p1".to_string(),
                "ep1.mkv".to_string(),
                "alive_1".to_string()
            )),
            Some(&false)
        );
        assert_eq!(
            res.get(&("p2".to_string(), "ep2.mkv".to_string(), "other".to_string())),
            Some(&false)
        );
        assert_eq!(
            res.get(&("p3".to_string(), "ep3.mkv".to_string(), "other".to_string())),
            Some(&false)
        );

        // Files staged under a deleted parent directory must not count as surviving siblings.
        ov.upsert(make_file(
            "alive_under_del_parent",
            "p_del",
            "ep4.mkv",
            false,
        ));
        ov.mark_deleted_dir("p_del".to_string());
        assert!(!ov
            .find_surviving_sibling(&bdb, "drv1", "p_del", "ep4.mkv", "other")
            .unwrap());
        let batch_del = ov
            .find_surviving_siblings_batch(
                &bdb,
                "drv1",
                &[(
                    "p_del".to_string(),
                    "ep4.mkv".to_string(),
                    "other".to_string(),
                )],
            )
            .unwrap();
        assert_eq!(
            batch_del.get(&(
                "p_del".to_string(),
                "ep4.mkv".to_string(),
                "other".to_string()
            )),
            Some(&false)
        );
    }
}
