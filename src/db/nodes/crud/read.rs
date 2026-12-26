use super::super::map_cloud_node_row;
use crate::db::BlockingReadDb;
use crate::models::CloudNode;
use anyhow::Result;
use rusqlite::params;

impl BlockingReadDb {
    pub(in crate::db::nodes) fn list_all_drive_nodes_on_conn(
        conn: &rusqlite::Connection,
        drive_id: &str,
    ) -> Result<Vec<CloudNode>> {
        let mut stmt = conn.prepare_cached(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1 AND trashed = 0",
        )?;
        let rows = stmt.query_map(params![drive_id], map_cloud_node_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn list_all_drive_nodes(&self, drive_id: &str) -> Result<Vec<CloudNode>> {
        let conn = self.read_conn()?;
        Self::list_all_drive_nodes_on_conn(&conn, drive_id)
    }

    pub fn list_children(&self, drive_id: &str, parent_id: &str) -> Result<Vec<CloudNode>> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare_cached(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1 AND parent_id = ?2 AND trashed = 0
             ORDER BY is_dir DESC, name ASC",
        )?;
        let rows = stmt.query_map(params![drive_id, parent_id], map_cloud_node_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}
