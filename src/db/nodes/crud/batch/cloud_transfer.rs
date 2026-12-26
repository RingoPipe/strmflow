use super::sql_ops::{
    delete_node_subtrees_on_tx, delete_nodes_by_ids_on_tx, refresh_drive_node_counts_on_tx,
    update_node_parents_on_tx, upsert_nodes_on_tx,
};
use super::CloudTransferDbBatch;
use crate::db::{BlockingReadDb, BlockingWriteDb};
use anyhow::Result;
use rusqlite::TransactionBehavior;
use std::collections::HashMap;
#[cfg(test)]
use std::sync::atomic::Ordering;

impl BlockingWriteDb {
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

        upsert_nodes_on_tx(&tx, &batch.upserts)?;
        update_node_parents_on_tx(&tx, &batch.parent_updates)?;
        delete_node_subtrees_on_tx(&tx, &batch.deleted_dir_ids)?;
        delete_nodes_by_ids_on_tx(&tx, &batch.deleted_file_ids)?;
        refresh_drive_node_counts_on_tx(&tx, &batch.refresh_drive_ids)?;

        let resolved_paths = if batch.resolve_path_ids.is_empty() {
            HashMap::new()
        } else {
            BlockingReadDb::resolve_node_paths_by_ids_on_conn(&tx, &batch.resolve_path_ids)?
        };

        tx.commit()?;
        Ok(resolved_paths)
    }
}
