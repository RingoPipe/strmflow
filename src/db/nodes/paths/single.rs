use super::super::map_cloud_node_row;
use crate::db::{BlockingReadDb, Database};
use crate::models::CloudNode;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashSet;
#[cfg(test)]
use std::sync::atomic::Ordering;

impl BlockingReadDb {
    pub fn get_node(&self, id: &str) -> Result<Option<CloudNode>> {
        #[cfg(test)]
        self.inner
            .query_stats
            .get_node_calls
            .fetch_add(1, Ordering::Relaxed);
        let conn = self.read_conn()?;
        Self::get_node_on_conn(&conn, id)
    }

    pub(in crate::db::nodes) fn get_node_on_conn(
        conn: &Connection,
        id: &str,
    ) -> Result<Option<CloudNode>> {
        let mut stmt = conn.prepare_cached(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes WHERE id = ?1",
        )?;
        stmt.query_row(params![id], map_cloud_node_row)
            .optional()
            .map_err(Into::into)
    }

    pub fn resolve_node_path(&self, id: &str) -> Result<Option<String>> {
        let conn = self.read_conn()?;
        Self::resolve_node_path_on_conn(&conn, id)
    }

    pub(in crate::db) fn resolve_node_path_on_conn(
        conn: &Connection,
        id: &str,
    ) -> Result<Option<String>> {
        let mut parts = Vec::new();
        let mut cur = id.to_string();
        let mut visited = HashSet::new();
        while !cur.is_empty() {
            if !visited.insert(cur.clone()) {
                return Ok(None);
            }
            let Some(node) = Self::get_node_on_conn(conn, &cur)? else {
                return Ok(None);
            };
            if node.trashed {
                return Ok(None);
            }
            parts.push(Database::sanitize_drive_segment(&node.name));
            if node.parent_id.is_empty() || node.id == node.drive_id {
                parts.reverse();
                return Ok(Some(format!("/{}", parts.join("/"))));
            }
            cur = node.parent_id;
        }
        Ok(None)
    }
}
