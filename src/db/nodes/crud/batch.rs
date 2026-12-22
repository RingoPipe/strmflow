use super::super::UPSERT_GD_NODE_SQL;
use crate::db::tasks_logs::{
    record_task_delete_event_on_tx, refresh_pending_approval_metrics_on_conn,
    save_pending_approval_on_tx,
};
use crate::db::{BlockingReadDb, BlockingWriteDb};
use crate::models::{CloudNode, PendingApprovalBatch};
use anyhow::Result;
use chrono::Utc;
use rusqlite::{params, TransactionBehavior};
use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::sync::atomic::Ordering;

const DELETE_NODE_SUBTREE_SQL: &str = "WITH RECURSIVE sub(id, is_dir) AS (
        SELECT id, is_dir FROM gd_nodes WHERE id = ?1
        UNION
        SELECT g.id, g.is_dir
        FROM sub s
        CROSS JOIN gd_nodes g
        WHERE s.is_dir = 1 AND g.parent_id = s.id
     )
     DELETE FROM gd_nodes WHERE id IN (SELECT id FROM sub)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncrementalDeleteEvent {
    pub task_id: String,
    pub net_deletes: usize,
    pub recorded_at: i64,
    pub window_secs: i64,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct IncrementalCommitSideEffects<'a> {
    pub pending_approvals: &'a [PendingApprovalBatch],
    pub delete_events: &'a [IncrementalDeleteEvent],
}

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
    /// Atomically applies all staged incremental node mutations (upserts, subtree deletes,
    /// single-node deletes), optionally advances `start_page_token`, and persists any
    /// `pending_approvals` and `task_delete_events` inside ONE `TransactionBehavior::Immediate`
    /// SQLite transaction. Eliminates split-brain state across cursor, approvals, and ledger.
    pub fn commit_incremental_batch(
        &self,
        drive_id: &str,
        upserts: &[CloudNode],
        deleted_dir_ids: &[String],
        deleted_file_ids: &[String],
        new_token: Option<&str>,
        side_effects: &IncrementalCommitSideEffects<'_>,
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

        if !deleted_dir_ids.is_empty() {
            let mut del_dir_stmt = tx.prepare_cached(DELETE_NODE_SUBTREE_SQL)?;
            for folder_id in deleted_dir_ids {
                del_dir_stmt.execute(params![folder_id])?;
            }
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

        for batch in side_effects.pending_approvals {
            save_pending_approval_on_tx(&tx, batch)?;
        }

        for ev in side_effects.delete_events {
            record_task_delete_event_on_tx(
                &tx,
                &ev.task_id,
                ev.net_deletes,
                ev.recorded_at,
                ev.window_secs,
            )?;
        }

        tx.commit()?;
        if !side_effects.pending_approvals.is_empty() {
            refresh_pending_approval_metrics_on_conn(&conn);
        }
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

        if !batch.deleted_dir_ids.is_empty() {
            let mut del_dir_stmt = tx.prepare_cached(DELETE_NODE_SUBTREE_SQL)?;
            for folder_id in &batch.deleted_dir_ids {
                del_dir_stmt.execute(params![folder_id])?;
            }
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
