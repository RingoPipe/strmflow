use super::super::map_cloud_node_row;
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
                let placeholders = (3..=chunk.len() + 2)
                    .map(|i| format!("?{}", i))
                    .collect::<Vec<_>>()
                    .join(", ");
                let sql = format!(
                    "SELECT id, name
                     FROM gd_nodes
                     WHERE drive_id = ?1 AND parent_id = ?2 AND name IN ({}) AND trashed = 0",
                    placeholders
                );
                let mut stmt = conn.prepare_cached(&sql)?;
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
        conn.query_row(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1 AND parent_id = ?2 AND name = ?3 AND id != ?4 AND trashed = 0
             LIMIT 1",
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
        let mut stmt = conn.prepare(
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
