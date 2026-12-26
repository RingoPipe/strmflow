use super::super::UPSERT_GD_NODE_SQL;
use crate::db::{BlockingReadDb, BlockingWriteDb};
use crate::models::CloudNode;
use anyhow::Result;
use chrono::Utc;
use rusqlite::{params, TransactionBehavior};
use std::collections::HashMap;
#[cfg(test)]
use std::sync::atomic::Ordering;

impl BlockingWriteDb {
    pub fn upsert_node(&self, n: &CloudNode) -> Result<()> {
        #[cfg(test)]
        self.read
            .inner
            .query_stats
            .upsert_node_calls
            .fetch_add(1, Ordering::Relaxed);
        let conn = self.lock_writer();
        let mut stmt = conn.prepare_cached(UPSERT_GD_NODE_SQL)?;
        stmt.execute(params![
            n.id,
            n.drive_id,
            n.parent_id,
            n.name,
            n.mime_type,
            i32::from(n.is_dir),
            n.size,
            n.md5_checksum,
            n.modified_time,
            n.shortcut_target_id,
            n.shortcut_target_mime,
            i32::from(n.trashed),
        ])?;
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
                    i32::from(n.is_dir),
                    n.size,
                    n.md5_checksum,
                    n.modified_time,
                    n.shortcut_target_id,
                    n.shortcut_target_mime,
                    i32::from(n.trashed),
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete_node_subtree(&self, folder_id: &str) -> Result<usize> {
        if folder_id.is_empty() {
            return Ok(0);
        }
        let conn = self.lock_writer();
        let mut stmt = conn.prepare_cached(
            "WITH RECURSIVE sub(id, is_dir) AS (
                SELECT id, is_dir FROM gd_nodes WHERE id = ?1
                UNION
                SELECT g.id, g.is_dir
                FROM sub s
                CROSS JOIN gd_nodes g
                WHERE s.is_dir = 1 AND g.parent_id = s.id
             )
             DELETE FROM gd_nodes WHERE id IN (SELECT id FROM sub)
             RETURNING is_dir",
        )?;
        let mut file_count = 0usize;
        let rows = stmt.query_map(params![folder_id], |r| r.get::<_, i64>(0))?;
        for is_dir in rows {
            if is_dir? == 0 {
                file_count = file_count.saturating_add(1);
            }
        }
        Ok(file_count)
    }

    pub fn delete_single_node(&self, file_id: &str) -> Result<()> {
        let conn = self.lock_writer();
        let mut stmt = conn.prepare_cached("DELETE FROM gd_nodes WHERE id = ?1")?;
        stmt.execute(params![file_id])?;
        Ok(())
    }

    pub fn update_node_parent(&self, file_id: &str, new_parent_id: &str) -> Result<()> {
        let conn = self.lock_writer();
        let mut stmt = conn.prepare_cached("UPDATE gd_nodes SET parent_id = ?2 WHERE id = ?1")?;
        stmt.execute(params![file_id, new_parent_id])?;
        Ok(())
    }

    pub fn update_node_name(&self, file_id: &str, new_name: &str) -> Result<()> {
        let conn = self.lock_writer();
        let mut stmt = conn.prepare_cached("UPDATE gd_nodes SET name = ?2 WHERE id = ?1")?;
        stmt.execute(params![file_id, new_name])?;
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
        let mut stmt = conn.prepare_cached(
            "UPDATE gd_drives
             SET total_nodes = (
                 SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0
             )
             WHERE drive_id = ?1",
        )?;
        stmt.execute(params![drive_id])?;
        Ok(())
    }

    pub fn refresh_drive_stats_and_token(&self, drive_id: &str, new_token: &str) -> Result<()> {
        let conn = self.lock_writer();
        let mut stmt = conn.prepare_cached(
            "UPDATE gd_drives
             SET start_page_token = ?2,
                 total_nodes = (
                     SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0
                 ),
                 last_inc_sync_at = ?3
             WHERE drive_id = ?1",
        )?;
        stmt.execute(params![drive_id, new_token, Utc::now().to_rfc3339()])?;
        Ok(())
    }
}
