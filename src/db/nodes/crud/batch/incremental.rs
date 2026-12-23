use super::sql_ops::{
    count_alive_drive_nodes_on_tx, delete_node_subtrees_on_tx, delete_nodes_by_ids_on_tx,
    upsert_nodes_on_tx, UPDATE_DRIVE_TOTAL_NODES_SQL,
};
use super::IncrementalCommitSideEffects;
use crate::db::tasks_logs::{
    record_task_delete_event_on_tx, refresh_pending_approval_metrics_on_conn,
    save_pending_approval_on_tx,
};
use crate::db::BlockingWriteDb;
use crate::models::CloudNode;
use anyhow::Result;
use chrono::Utc;
use rusqlite::{params, TransactionBehavior};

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

        upsert_nodes_on_tx(&tx, upserts)?;
        delete_node_subtrees_on_tx(&tx, deleted_dir_ids)?;
        delete_nodes_by_ids_on_tx(&tx, deleted_file_ids)?;

        let alive_count = count_alive_drive_nodes_on_tx(&tx, drive_id)?;
        if let Some(tok) = new_token {
            tx.execute(
                "UPDATE gd_drives SET start_page_token = ?2, total_nodes = ?3, last_inc_sync_at = ?4
                 WHERE drive_id = ?1",
                params![drive_id, tok, alive_count, Utc::now().to_rfc3339()],
            )?;
        } else {
            tx.execute(UPDATE_DRIVE_TOTAL_NODES_SQL, params![drive_id, alive_count])?;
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
}
