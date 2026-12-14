use super::{map_cloud_node_row, UPSERT_GD_NODE_SQL};
use crate::db::{BlockingReadDb, BlockingWriteDb};
use crate::models::CloudNode;
use anyhow::Result;
use chrono::Utc;
use rusqlite::{params, TransactionBehavior};
use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::sync::atomic::Ordering;

#[derive(Debug, Default, Clone)]
pub struct CloudTransferDbBatch {
    pub upserts: Vec<CloudNode>,
    pub parent_updates: Vec<(String, String)>,
    pub deleted_dir_ids: Vec<String>,
    pub deleted_file_ids: Vec<String>,
    pub refresh_drive_ids: Vec<String>,
    pub resolve_path_ids: Vec<String>,
}

impl CloudTransferDbBatch {
    pub fn is_empty(&self) -> bool {
        self.upserts.is_empty()
            && self.parent_updates.is_empty()
            && self.deleted_dir_ids.is_empty()
            && self.deleted_file_ids.is_empty()
            && self.refresh_drive_ids.is_empty()
            && self.resolve_path_ids.is_empty()
    }
}

impl BlockingWriteDb {
    pub fn upsert_node(&self, n: &CloudNode) -> Result<()> {
        #[cfg(test)]
        self.read
            .inner
            .query_stats
            .upsert_node_calls
            .fetch_add(1, Ordering::Relaxed);
        let conn = self.lock_writer();
        conn.execute(
            UPSERT_GD_NODE_SQL,
            params![
                n.id,
                n.drive_id,
                n.parent_id,
                n.name,
                n.mime_type,
                if n.is_dir { 1 } else { 0 },
                n.size,
                n.md5_checksum,
                n.modified_time,
                n.shortcut_target_id,
                n.shortcut_target_mime,
                if n.trashed { 1 } else { 0 },
            ],
        )?;
        Ok(())
    }

    pub fn upsert_nodes_batch(&self, nodes: &[CloudNode]) -> Result<()> {
        if nodes.is_empty() {
            return Ok(());
        }
        #[cfg(test)]
        self.read
            .inner
            .query_stats
            .upsert_nodes_batch_calls
            .fetch_add(1, Ordering::Relaxed);
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut stmt = tx.prepare_cached(UPSERT_GD_NODE_SQL)?;
            for n in nodes {
                stmt.execute(params![
                    n.id,
                    n.drive_id,
                    n.parent_id,
                    n.name,
                    n.mime_type,
                    if n.is_dir { 1 } else { 0 },
                    n.size,
                    n.md5_checksum,
                    n.modified_time,
                    n.shortcut_target_id,
                    n.shortcut_target_mime,
                    if n.trashed { 1 } else { 0 },
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete_node_subtree(&self, folder_id: &str) -> Result<usize> {
        let conn = self.lock_writer();
        let file_count: i64 = conn.query_row(
            "WITH RECURSIVE sub(id, is_dir) AS (
                SELECT id, is_dir FROM gd_nodes WHERE id = ?1
                UNION
                SELECT g.id, g.is_dir FROM gd_nodes g JOIN sub s ON g.parent_id = s.id
             )
             SELECT COUNT(*) FROM sub WHERE is_dir = 0",
            params![folder_id],
            |r| r.get(0),
        )?;
        conn.execute(
            "WITH RECURSIVE sub(id) AS (
                SELECT id FROM gd_nodes WHERE id = ?1
                UNION
                SELECT g.id FROM gd_nodes g JOIN sub s ON g.parent_id = s.id
             )
             DELETE FROM gd_nodes WHERE id IN (SELECT id FROM sub)",
            params![folder_id],
        )?;
        Ok(file_count as usize)
    }

    pub fn delete_single_node(&self, file_id: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute("DELETE FROM gd_nodes WHERE id = ?1", params![file_id])?;
        Ok(())
    }

    pub fn update_node_parent(&self, file_id: &str, new_parent_id: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "UPDATE gd_nodes SET parent_id = ?2 WHERE id = ?1",
            params![file_id, new_parent_id],
        )?;
        Ok(())
    }

    pub fn update_node_name(&self, file_id: &str, new_name: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "UPDATE gd_nodes SET name = ?2 WHERE id = ?1",
            params![file_id, new_name],
        )?;
        Ok(())
    }

    pub fn update_nodes_name_and_resolve_paths_batch(
        &self,
        updates: &[(String, String)],
    ) -> Result<HashMap<String, Option<String>>> {
        if updates.is_empty() {
            return Ok(HashMap::new());
        }
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut ids = Vec::with_capacity(updates.len());
        {
            let mut stmt = tx.prepare_cached("UPDATE gd_nodes SET name = ?2 WHERE id = ?1")?;
            for (file_id, new_name) in updates {
                stmt.execute(params![file_id, new_name])?;
                ids.push(file_id.clone());
            }
        }
        let paths = BlockingReadDb::resolve_node_paths_by_ids_on_conn(&tx, &ids)?;
        tx.commit()?;
        Ok(paths)
    }

    pub fn update_nodes_parent_and_resolve_paths_batch(
        &self,
        updates: &[(String, String)],
    ) -> Result<HashMap<String, Option<String>>> {
        if updates.is_empty() {
            return Ok(HashMap::new());
        }
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut ids = Vec::with_capacity(updates.len());
        {
            let mut stmt = tx.prepare_cached("UPDATE gd_nodes SET parent_id = ?2 WHERE id = ?1")?;
            for (file_id, new_parent_id) in updates {
                stmt.execute(params![file_id, new_parent_id])?;
                ids.push(file_id.clone());
            }
        }
        let paths = BlockingReadDb::resolve_node_paths_by_ids_on_conn(&tx, &ids)?;
        tx.commit()?;
        Ok(paths)
    }

    pub fn refresh_drive_node_count(&self, drive_id: &str) -> Result<()> {
        let conn = self.lock_writer();
        let alive_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0",
            params![drive_id],
            |r| r.get(0),
        )?;
        conn.execute(
            "UPDATE gd_drives SET total_nodes = ?2 WHERE drive_id = ?1",
            params![drive_id, alive_count],
        )?;
        Ok(())
    }
}

impl BlockingReadDb {
    pub(super) fn list_all_drive_nodes_on_conn(
        conn: &rusqlite::Connection,
        drive_id: &str,
    ) -> Result<Vec<CloudNode>> {
        let mut stmt = conn.prepare(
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
        let conn = self.read_conn();
        Self::list_all_drive_nodes_on_conn(&conn, drive_id)
    }
}

impl BlockingWriteDb {
    pub fn refresh_drive_stats_and_token(&self, drive_id: &str, new_token: &str) -> Result<()> {
        let conn = self.lock_writer();
        let alive_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0",
            params![drive_id],
            |r| r.get(0),
        )?;
        conn.execute(
            "UPDATE gd_drives SET start_page_token = ?2, total_nodes = ?3, last_inc_sync_at = ?4
             WHERE drive_id = ?1",
            params![drive_id, new_token, alive_count, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    /// Atomically applies all staged incremental node mutations (upserts, subtree deletes,
    /// single-node deletes) and optionally advances `start_page_token` inside ONE SQLite
    /// transaction. Eliminates both per-row implicit commit IO amplification and half-applied
    /// state on crash/task failure.
    pub fn commit_incremental_batch(
        &self,
        drive_id: &str,
        upserts: &[CloudNode],
        deleted_dir_ids: &[String],
        deleted_file_ids: &[String],
        new_token: Option<&str>,
    ) -> Result<()> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        if !upserts.is_empty() {
            let mut stmt = tx.prepare_cached(UPSERT_GD_NODE_SQL)?;
            for n in upserts {
                stmt.execute(params![
                    n.id,
                    n.drive_id,
                    n.parent_id,
                    n.name,
                    n.mime_type,
                    if n.is_dir { 1 } else { 0 },
                    n.size,
                    n.md5_checksum,
                    n.modified_time,
                    n.shortcut_target_id,
                    n.shortcut_target_mime,
                    if n.trashed { 1 } else { 0 },
                ])?;
            }
        }

        for folder_id in deleted_dir_ids {
            tx.execute(
                "WITH RECURSIVE sub(id) AS (
                    SELECT id FROM gd_nodes WHERE id = ?1
                    UNION
                    SELECT g.id FROM gd_nodes g JOIN sub s ON g.parent_id = s.id
                 )
                 DELETE FROM gd_nodes WHERE id IN (SELECT id FROM sub)",
                params![folder_id],
            )?;
        }

        if !deleted_file_ids.is_empty() {
            let mut del_stmt = tx.prepare_cached("DELETE FROM gd_nodes WHERE id = ?1")?;
            for fid in deleted_file_ids {
                del_stmt.execute(params![fid])?;
            }
        }

        let alive_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0",
            params![drive_id],
            |r| r.get(0),
        )?;
        if let Some(tok) = new_token {
            tx.execute(
                "UPDATE gd_drives SET start_page_token = ?2, total_nodes = ?3, last_inc_sync_at = ?4
                 WHERE drive_id = ?1",
                params![drive_id, tok, alive_count, Utc::now().to_rfc3339()],
            )?;
        } else {
            tx.execute(
                "UPDATE gd_drives SET total_nodes = ?2 WHERE drive_id = ?1",
                params![drive_id, alive_count],
            )?;
        }

        tx.commit()?;
        Ok(())
    }

    /// Atomically applies all cloud transfer node mutations (upserts, parent updates,
    /// subtree deletes, single-node deletes), refreshes affected drive node counts,
    /// and resolves destination paths inside ONE SQLite transaction.
    pub fn commit_cloud_transfer_batch(
        &self,
        batch: &CloudTransferDbBatch,
    ) -> Result<HashMap<String, Option<String>>> {
        if batch.is_empty() {
            return Ok(HashMap::new());
        }
        #[cfg(test)]
        self.read
            .inner
            .query_stats
            .commit_cloud_transfer_batch_calls
            .fetch_add(1, Ordering::Relaxed);

        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        if !batch.upserts.is_empty() {
            let mut stmt = tx.prepare_cached(UPSERT_GD_NODE_SQL)?;
            for n in &batch.upserts {
                stmt.execute(params![
                    n.id,
                    n.drive_id,
                    n.parent_id,
                    n.name,
                    n.mime_type,
                    if n.is_dir { 1 } else { 0 },
                    n.size,
                    n.md5_checksum,
                    n.modified_time,
                    n.shortcut_target_id,
                    n.shortcut_target_mime,
                    if n.trashed { 1 } else { 0 },
                ])?;
            }
        }

        if !batch.parent_updates.is_empty() {
            let mut stmt = tx.prepare_cached("UPDATE gd_nodes SET parent_id = ?2 WHERE id = ?1")?;
            for (file_id, new_parent_id) in &batch.parent_updates {
                stmt.execute(params![file_id, new_parent_id])?;
            }
        }

        for folder_id in &batch.deleted_dir_ids {
            tx.execute(
                "WITH RECURSIVE sub(id) AS (
                    SELECT id FROM gd_nodes WHERE id = ?1
                    UNION
                    SELECT g.id FROM gd_nodes g JOIN sub s ON g.parent_id = s.id
                 )
                 DELETE FROM gd_nodes WHERE id IN (SELECT id FROM sub)",
                params![folder_id],
            )?;
        }

        if !batch.deleted_file_ids.is_empty() {
            let mut del_stmt = tx.prepare_cached("DELETE FROM gd_nodes WHERE id = ?1")?;
            for fid in &batch.deleted_file_ids {
                del_stmt.execute(params![fid])?;
            }
        }

        if !batch.refresh_drive_ids.is_empty() {
            let mut seen_drives = HashSet::with_capacity(batch.refresh_drive_ids.len());
            let mut count_stmt = tx.prepare_cached(
                "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0",
            )?;
            let mut upd_stmt =
                tx.prepare_cached("UPDATE gd_drives SET total_nodes = ?2 WHERE drive_id = ?1")?;
            for drive_id in &batch.refresh_drive_ids {
                if drive_id.is_empty() || !seen_drives.insert(drive_id.as_str()) {
                    continue;
                }
                let alive_count: i64 = count_stmt.query_row(params![drive_id], |r| r.get(0))?;
                upd_stmt.execute(params![drive_id, alive_count])?;
            }
        }

        let resolved_paths = if batch.resolve_path_ids.is_empty() {
            HashMap::new()
        } else {
            BlockingReadDb::resolve_node_paths_by_ids_on_conn(&tx, &batch.resolve_path_ids)?
        };

        tx.commit()?;
        Ok(resolved_paths)
    }
}
