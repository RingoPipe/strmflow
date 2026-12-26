use super::super::metrics::count_pending_approvals_by_kind_on_conn;
use super::paths::MergedDeletePaths;
use super::reconcile::{finalize_merged_batch, is_matching_emby_delete_batch};
use crate::db::BlockingWriteDb;
use crate::models::PendingApprovalBatch;
use anyhow::Result;
use rusqlite::{params, Transaction};

fn load_matching_batches(
    tx: &Transaction<'_>,
    task_id: &str,
    accumulator: &mut MergedDeletePaths,
) -> Result<(Option<PendingApprovalBatch>, Vec<String>)> {
    let mut duplicate_ids: Vec<String> = Vec::new();
    let mut primary_existing: Option<PendingApprovalBatch> = None;

    let mut stmt = tx.prepare("SELECT id, json FROM pending_approvals ORDER BY rowid DESC")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (row_id, raw) = row?;
        if let Some(existing) = crate::db::deserialize_json_row::<PendingApprovalBatch>(
            "pending_approvals",
            &row_id,
            &raw,
        ) {
            if is_matching_emby_delete_batch(&existing, task_id) {
                accumulator.push_batch(&existing);
                if primary_existing.is_none() {
                    if row_id != existing.id {
                        duplicate_ids.push(row_id);
                    }
                    primary_existing = Some(existing);
                } else {
                    duplicate_ids.push(row_id);
                }
            }
        }
    }

    Ok((primary_existing, duplicate_ids))
}

fn persist_merged_batch(
    tx: &Transaction<'_>,
    to_save: &PendingApprovalBatch,
    duplicate_ids: &[String],
) -> Result<()> {
    let serialized = serde_json::to_string(to_save)?;
    for old_id in duplicate_ids {
        tx.execute(
            "DELETE FROM pending_approvals WHERE id = ?1",
            params![old_id],
        )?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO pending_approvals (id, json) VALUES (?1, ?2)",
        params![to_save.id, serialized],
    )?;
    Ok(())
}

impl BlockingWriteDb {
    pub fn save_or_merge_emby_pending_approval(
        &self,
        batch: &PendingApprovalBatch,
    ) -> Result<String> {
        let (saved_id, delete_batches, oversized_batches) = self.with_immediate_tx(|tx| {
            let mut merged_paths = MergedDeletePaths::new();
            let (primary_existing, duplicate_ids) =
                load_matching_batches(tx, &batch.task_id, &mut merged_paths)?;
            merged_paths.push_batch(batch);

            let to_save = finalize_merged_batch(primary_existing, batch, merged_paths);
            persist_merged_batch(tx, &to_save, &duplicate_ids)?;
            let (delete_batches, oversized_batches) = count_pending_approvals_by_kind_on_conn(tx);
            Ok((to_save.id, delete_batches, oversized_batches))
        })?;
        crate::metrics::set_pending_approval_batches(delete_batches);
        crate::metrics::set_pending_oversized_meta_batches(oversized_batches);
        Ok(saved_id)
    }
}
