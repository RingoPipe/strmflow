use super::super::{build_in_placeholders, map_cloud_node_row};
use crate::db::{BlockingReadDb, SQLITE_IN_CHUNK_SIZE};
use crate::models::CloudNode;
use anyhow::Result;
use rusqlite::{params, OptionalExtension};
use std::collections::{HashMap, HashSet};

impl BlockingReadDb {
    pub fn list_siblings_by_name(
        &self,
        drive_id: &str,
        parent_id: &str,
        name: &str,
    ) -> Result<Vec<CloudNode>> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare_cached(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1 AND parent_id = ?2 AND name = ?3 AND trashed = 0",
        )?;
        let rows = stmt.query_map(params![drive_id, parent_id, name], map_cloud_node_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn list_sibling_ids_by_parent_and_names(
        &self,
        drive_id: &str,
        parent_name_pairs: &[(String, String)],
    ) -> Result<HashMap<(String, String), Vec<String>>> {
        let mut out: HashMap<(String, String), Vec<String>> = HashMap::new();
        if parent_name_pairs.is_empty() {
            return Ok(out);
        }

        let mut names_by_parent: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut seen_by_parent: HashMap<&str, HashSet<&str>> = HashMap::new();
        for (parent_id, name) in parent_name_pairs {
            if parent_id.is_empty() || name.is_empty() {
                continue;
            }
            if seen_by_parent
                .entry(parent_id.as_str())
                .or_default()
                .insert(name.as_str())
            {
                names_by_parent
                    .entry(parent_id.as_str())
                    .or_default()
                    .push(name.as_str());
            }
        }
        if names_by_parent.is_empty() {
            return Ok(out);
        }

        let conn = self.read_conn()?;
        for (parent_id, names) in names_by_parent {
            for chunk in names.chunks(SQLITE_IN_CHUNK_SIZE) {
                if let [single_name] = chunk {
                    let mut stmt = conn.prepare_cached(
                        "SELECT id, name
                         FROM gd_nodes
                         WHERE drive_id = ?1 AND parent_id = ?2 AND name = ?3 AND trashed = 0",
                    )?;
                    let rows = stmt.query_map(params![drive_id, parent_id, single_name], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                    })?;
                    for r in rows {
                        let (id, name) = r?;
                        out.entry((parent_id.to_string(), name))
                            .or_default()
                            .push(id);
                    }
                    continue;
                }
                let placeholders = build_in_placeholders(3, chunk.len());
                let sql = format!(
                    "SELECT id, name
                     FROM gd_nodes
                     WHERE drive_id = ?1 AND parent_id = ?2 AND name IN ({}) AND trashed = 0",
                    placeholders
                );
                let mut stmt = conn.prepare(&sql)?;
                let params_iter = [drive_id, parent_id]
                    .into_iter()
                    .chain(chunk.iter().copied());
                let rows = stmt.query_map(rusqlite::params_from_iter(params_iter), |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?;
                for r in rows {
                    let (id, name) = r?;
                    out.entry((parent_id.to_string(), name))
                        .or_default()
                        .push(id);
                }
            }
        }
        Ok(out)
    }

    pub fn list_direct_children_alive(
        &self,
        drive_id: &str,
        parent_id: &str,
    ) -> Result<Vec<CloudNode>> {
        #[cfg(test)]
        self.inner
            .query_stats
            .list_direct_children_alive_calls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare_cached(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1 AND parent_id = ?2 AND trashed = 0",
        )?;
        let rows = stmt.query_map(params![drive_id, parent_id], map_cloud_node_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    #[allow(dead_code)]
    pub fn find_surviving_sibling(
        &self,
        drive_id: &str,
        parent_id: &str,
        name: &str,
        excluded_id: &str,
    ) -> Result<Option<CloudNode>> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare_cached(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1 AND parent_id = ?2 AND name = ?3 AND id != ?4 AND trashed = 0
             LIMIT 1",
        )?;
        stmt.query_row(
            params![drive_id, parent_id, name, excluded_id],
            map_cloud_node_row,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn browse_children(&self, drive_id: &str, parent_id: &str) -> Result<Vec<CloudNode>> {
        let pid = if parent_id.is_empty() {
            drive_id
        } else {
            parent_id
        };
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare_cached(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes INDEXED BY idx_nodes_drive_parent_dir_name
             WHERE drive_id = ?1 AND parent_id = ?2 AND id != ?1 AND trashed = 0
             ORDER BY is_dir DESC, name ASC
             LIMIT 1000",
        )?;
        let rows = stmt.query_map(params![drive_id, pid], map_cloud_node_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use crate::db::test_helpers::{sample_drive, sample_node};
    use crate::db::Database;
    use tempfile::TempDir;

    #[test]
    fn list_sibling_ids_by_parent_and_names_handles_empty_single_and_multi_name() {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("siblings_batch.db")).expect("open db");
        let drive = sample_drive("drv_sib", "SibDrive");
        db.blocking().upsert_drive(&drive).expect("upsert drive");
        db.blocking()
            .replace_drive_tree(
                &drive,
                &[
                    sample_node("d1", "drv_sib", "drv_sib", "P1", true),
                    sample_node("d2", "drv_sib", "drv_sib", "P2", true),
                    sample_node("f1a", "drv_sib", "d1", "dup.mkv", false),
                    sample_node("f1b", "drv_sib", "d1", "dup.mkv", false),
                    sample_node("f1c", "drv_sib", "d1", "other.mkv", false),
                    sample_node("f2a", "drv_sib", "d2", "single.mkv", false),
                ],
            )
            .expect("replace drive tree");

        let read = db.blocking();
        assert!(read
            .list_sibling_ids_by_parent_and_names("drv_sib", &[])
            .expect("empty pairs")
            .is_empty());
        assert!(read
            .list_sibling_ids_by_parent_and_names(
                "drv_sib",
                &[
                    (String::new(), "dup.mkv".to_string()),
                    ("d1".to_string(), String::new()),
                ],
            )
            .expect("blank pairs")
            .is_empty());

        let grouped = read
            .list_sibling_ids_by_parent_and_names(
                "drv_sib",
                &[
                    ("d1".to_string(), "dup.mkv".to_string()),
                    ("d1".to_string(), "dup.mkv".to_string()),
                    ("d1".to_string(), "other.mkv".to_string()),
                    ("d2".to_string(), "single.mkv".to_string()),
                ],
            )
            .expect("batch lookup");
        assert_eq!(grouped[&("d1".to_string(), "dup.mkv".to_string())].len(), 2);
        assert_eq!(
            grouped[&("d1".to_string(), "other.mkv".to_string())],
            vec!["f1c".to_string()]
        );
        assert_eq!(
            grouped[&("d2".to_string(), "single.mkv".to_string())],
            vec!["f2a".to_string()]
        );
    }
}
