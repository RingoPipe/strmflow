use super::metrics::count_pending_approvals_by_kind_on_conn;
use crate::db::BlockingWriteDb;
use crate::models::{
    format_oversized_meta_reason, ApprovalBatchKind, PendingApprovalBatch, PendingOversizedMetaItem,
};
use anyhow::Result;
use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use std::collections::HashMap;

pub(crate) fn save_pending_approval_on_tx(
    tx: &rusqlite::Transaction<'_>,
    batch: &PendingApprovalBatch,
) -> Result<()> {
    let mut to_save = batch.clone();
    let mut norm_strms = to_save.delete_strm_paths.clone();
    norm_strms.sort();
    let mut norm_dirs = to_save.delete_folder_paths.clone();
    norm_dirs.sort();
    let mut norm_metas = to_save.delete_meta_paths.clone();
    norm_metas.sort();

    let mut duplicate_ids: Vec<String> = Vec::new();
    let mut merged_oversized: HashMap<String, PendingOversizedMetaItem> = HashMap::new();
    {
        let mut stmt = tx.prepare("SELECT id, json FROM pending_approvals")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (row_id, raw) = row?;
            if let Some(existing) = crate::db::deserialize_json_row::<PendingApprovalBatch>(
                "pending_approvals",
                &row_id,
                &raw,
            ) {
                if existing.task_id == to_save.task_id && existing.kind == to_save.kind {
                    match to_save.kind {
                        ApprovalBatchKind::DeleteCircuitBreaker => {
                            let mut ex_strms = existing.delete_strm_paths;
                            ex_strms.sort();
                            let mut ex_dirs = existing.delete_folder_paths;
                            ex_dirs.sort();
                            let mut ex_metas = existing.delete_meta_paths;
                            ex_metas.sort();
                            if ex_strms == norm_strms
                                && ex_dirs == norm_dirs
                                && ex_metas == norm_metas
                            {
                                duplicate_ids.push(row_id);
                            }
                        }
                        ApprovalBatchKind::OversizedMeta => {
                            for item in existing.oversized_meta_items {
                                merged_oversized.insert(item.item_key.clone(), item);
                            }
                            duplicate_ids.push(row_id);
                        }
                        ApprovalBatchKind::MediaMigration => {}
                    }
                }
            }
        }
    }
    if to_save.kind == ApprovalBatchKind::OversizedMeta {
        for item in to_save.oversized_meta_items {
            merged_oversized.insert(item.item_key.clone(), item);
        }
        let mut items: Vec<PendingOversizedMetaItem> = merged_oversized.into_values().collect();
        items.sort_by(|a, b| {
            b.file_size
                .cmp(&a.file_size)
                .then_with(|| a.rel_path.cmp(&b.rel_path))
        });
        items.truncate(200);
        let total_bytes: i64 = items
            .iter()
            .fold(0i64, |acc, i| acc.saturating_add(i.file_size.max(0)));
        let limit_mb = items.first().map_or(0, |i| i.limit_mb);
        to_save.reason = format_oversized_meta_reason(items.len(), total_bytes, limit_mb);
        to_save.oversized_meta_items = items;
    }
    let s = serde_json::to_string(&to_save)?;
    for old_id in duplicate_ids {
        tx.execute(
            "DELETE FROM pending_approvals WHERE id = ?1",
            params![old_id],
        )?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO pending_approvals (id, json) VALUES (?1, ?2)",
        params![to_save.id, s],
    )?;
    Ok(())
}

impl BlockingWriteDb {
    pub fn save_pending_approval(&self, batch: &PendingApprovalBatch) -> Result<()> {
        let (delete_batches, oversized_batches) = self.with_immediate_tx(|tx| {
            save_pending_approval_on_tx(tx, batch)?;
            Ok(count_pending_approvals_by_kind_on_conn(tx))
        })?;
        crate::metrics::set_pending_approval_batches(delete_batches);
        crate::metrics::set_pending_oversized_meta_batches(oversized_batches);
        Ok(())
    }

    pub fn record_ignored_oversized_meta(
        &self,
        task_id: &str,
        items: &[(String, i64)],
    ) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let now = Utc::now().to_rfc3339();
        self.with_immediate_tx(|tx| {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO ignored_oversized_meta (task_id, item_key, file_size, ignored_at) VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (item_key, file_size) in items {
                stmt.execute(params![task_id, item_key, file_size, &now])?;
            }
            Ok(())
        })
    }

    pub fn replace_pending_approval(&self, batch: &PendingApprovalBatch) -> Result<()> {
        let s = serde_json::to_string(batch)?;
        let counts = self.with_immediate_tx(|tx| {
            tx.execute(
                "INSERT OR REPLACE INTO pending_approvals (id, json) VALUES (?1, ?2)",
                params![batch.id, s],
            )?;
            Ok(count_pending_approvals_by_kind_on_conn(tx))
        })?;
        crate::metrics::set_pending_approval_batches(counts.0);
        crate::metrics::set_pending_oversized_meta_batches(counts.1);
        Ok(())
    }

    pub fn take_pending_approval(&self, id: &str) -> Result<Option<PendingApprovalBatch>> {
        let (batch, remaining_counts) = self.with_immediate_tx(|tx| {
            let raw: Option<String> = tx
                .query_row(
                    "SELECT json FROM pending_approvals WHERE id = ?1",
                    params![id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(raw) = raw else {
                return Ok((None, None));
            };
            let batch: PendingApprovalBatch =
                crate::db::deserialize_json_row_strict("pending_approvals", id, &raw)?;
            tx.execute("DELETE FROM pending_approvals WHERE id = ?1", params![id])?;
            Ok((
                Some(batch),
                Some(count_pending_approvals_by_kind_on_conn(tx)),
            ))
        })?;
        if let Some((delete_batches, oversized_batches)) = remaining_counts {
            crate::metrics::set_pending_approval_batches(delete_batches);
            crate::metrics::set_pending_oversized_meta_batches(oversized_batches);
        }
        Ok(batch)
    }
}
