use crate::db::{BlockingReadDb, BlockingWriteDb};
use crate::models::{
    format_oversized_meta_reason, ApprovalBatchKind, CircuitBreakerMeta, PendingApprovalBatch,
    PendingOversizedMetaItem,
};
use anyhow::Result;
use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use std::collections::{HashMap, HashSet};

pub(crate) const EMBY_DELETE_APPROVAL_REASON_PREFIX: &str = "Emby Webhook 删除同步：";

#[derive(serde::Deserialize)]
struct PendingApprovalKindRow {
    #[serde(default)]
    kind: ApprovalBatchKind,
}

pub(crate) fn count_pending_approvals_by_kind_on_conn(
    conn: &rusqlite::Connection,
) -> (usize, usize) {
    let mut delete_batches = 0usize;
    let mut oversized_meta_batches = 0usize;
    let Ok(mut stmt) = conn.prepare("SELECT json FROM pending_approvals") else {
        return (0, 0);
    };
    let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else {
        return (0, 0);
    };
    for raw in rows.flatten() {
        if let Ok(parsed) = serde_json::from_str::<PendingApprovalKindRow>(&raw) {
            match parsed.kind {
                ApprovalBatchKind::DeleteCircuitBreaker => delete_batches += 1,
                ApprovalBatchKind::OversizedMeta => oversized_meta_batches += 1,
            }
        }
    }
    (delete_batches, oversized_meta_batches)
}

pub(crate) fn refresh_pending_approval_metrics_on_conn(conn: &rusqlite::Connection) {
    let (delete_batches, oversized_meta_batches) = count_pending_approvals_by_kind_on_conn(conn);
    crate::metrics::set_pending_approval_batches(delete_batches);
    crate::metrics::set_pending_oversized_meta_batches(oversized_meta_batches);
}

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
        let total_bytes: i64 = items.iter().map(|i| i.file_size.max(0)).sum();
        let limit_mb = items.first().map(|i| i.limit_mb).unwrap_or(0);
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

fn append_unique_paths(target: &mut Vec<String>, seen: &mut HashSet<String>, paths: &[String]) {
    for p in paths {
        if seen.insert(p.clone()) {
            target.push(p.clone());
        }
    }
}

fn is_matching_emby_delete_batch(existing: &PendingApprovalBatch, task_id: &str) -> bool {
    existing.task_id == task_id
        && existing.kind == ApprovalBatchKind::DeleteCircuitBreaker
        && (existing
            .reason
            .starts_with(EMBY_DELETE_APPROVAL_REASON_PREFIX)
            || existing
                .breaker_meta
                .as_ref()
                .and_then(|m| m.source.as_deref())
                == Some("emby_webhook"))
}

fn merge_emby_breaker_meta(
    prev: Option<CircuitBreakerMeta>,
    incoming: Option<CircuitBreakerMeta>,
) -> Option<CircuitBreakerMeta> {
    match (prev, incoming) {
        (Some(prev), Some(mut incoming)) => {
            if incoming.source.is_none() {
                incoming.source = prev.source;
            }
            if incoming.total_existing_strms < prev.total_existing_strms {
                incoming.total_existing_strms = prev.total_existing_strms;
            }
            Some(incoming)
        }
        (None, Some(incoming)) => Some(incoming),
        (Some(prev), None) => Some(prev),
        (None, None) => None,
    }
}

impl BlockingReadDb {
    pub fn list_pending_approvals(&self) -> Result<Vec<PendingApprovalBatch>> {
        let conn = self.read_conn()?;
        let mut stmt =
            conn.prepare("SELECT id, json FROM pending_approvals ORDER BY rowid DESC")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for r in rows {
            let (id, raw) = r?;
            if let Some(b) = crate::db::deserialize_json_row::<PendingApprovalBatch>(
                "pending_approvals",
                &id,
                &raw,
            ) {
                out.push(b);
            }
        }
        Ok(out)
    }

    pub fn get_pending_approval(&self, id: &str) -> Result<Option<PendingApprovalBatch>> {
        let conn = self.read_conn()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT json FROM pending_approvals WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|s| crate::db::deserialize_json_row("pending_approvals", id, &s)))
    }

    pub fn list_ignored_oversized_meta(&self, task_id: &str) -> Result<HashMap<String, i64>> {
        let conn = self.read_conn()?;
        let mut stmt = conn
            .prepare("SELECT item_key, file_size FROM ignored_oversized_meta WHERE task_id = ?1")?;
        let rows = stmt.query_map(params![task_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let (k, sz) = row?;
            out.insert(k, sz);
        }
        Ok(out)
    }
}

impl BlockingWriteDb {
    pub fn save_pending_approval(&self, batch: &PendingApprovalBatch) -> Result<()> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        save_pending_approval_on_tx(&tx, batch)?;
        tx.commit()?;
        refresh_pending_approval_metrics_on_conn(&conn);
        Ok(())
    }

    pub fn save_or_merge_emby_pending_approval(
        &self,
        batch: &PendingApprovalBatch,
    ) -> Result<String> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction()?;
        let mut duplicate_ids: Vec<String> = Vec::new();
        let mut primary_existing: Option<PendingApprovalBatch> = None;
        let mut seen_strms: HashSet<String> = HashSet::new();
        let mut merged_strms: Vec<String> = Vec::new();
        let mut seen_dirs: HashSet<String> = HashSet::new();
        let mut merged_dirs: Vec<String> = Vec::new();
        let mut seen_metas: HashSet<String> = HashSet::new();
        let mut merged_metas: Vec<String> = Vec::new();

        {
            let mut stmt =
                tx.prepare("SELECT id, json FROM pending_approvals ORDER BY rowid DESC")?;
            let rows =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (row_id, raw) = row?;
                if let Some(existing) = crate::db::deserialize_json_row::<PendingApprovalBatch>(
                    "pending_approvals",
                    &row_id,
                    &raw,
                ) {
                    if is_matching_emby_delete_batch(&existing, &batch.task_id) {
                        append_unique_paths(
                            &mut merged_strms,
                            &mut seen_strms,
                            &existing.delete_strm_paths,
                        );
                        append_unique_paths(
                            &mut merged_dirs,
                            &mut seen_dirs,
                            &existing.delete_folder_paths,
                        );
                        append_unique_paths(
                            &mut merged_metas,
                            &mut seen_metas,
                            &existing.delete_meta_paths,
                        );
                        if primary_existing.is_none() {
                            primary_existing = Some(existing);
                        } else {
                            duplicate_ids.push(row_id);
                        }
                    }
                }
            }
        }

        append_unique_paths(&mut merged_strms, &mut seen_strms, &batch.delete_strm_paths);
        append_unique_paths(&mut merged_dirs, &mut seen_dirs, &batch.delete_folder_paths);
        append_unique_paths(&mut merged_metas, &mut seen_metas, &batch.delete_meta_paths);

        let mut to_save = match primary_existing {
            Some(mut existing) => {
                let prev_meta = existing.breaker_meta.take();
                existing.task_name = batch.task_name.clone();
                existing.created_at = batch.created_at;
                existing.reason = batch.reason.clone();
                existing.breaker_meta =
                    merge_emby_breaker_meta(prev_meta, batch.breaker_meta.clone());
                existing.delete_strm_paths = merged_strms;
                existing.delete_folder_paths = merged_dirs;
                existing.delete_meta_paths = merged_metas;
                existing
            }
            None => {
                let mut fresh = batch.clone();
                fresh.delete_strm_paths = merged_strms;
                fresh.delete_folder_paths = merged_dirs;
                fresh.delete_meta_paths = merged_metas;
                fresh
            }
        };
        let total_items = to_save.delete_strm_paths.len()
            + to_save.delete_folder_paths.len()
            + to_save.delete_meta_paths.len();
        if let Some(ref mut meta) = to_save.breaker_meta {
            if meta.source.is_none() {
                meta.source = Some("emby_webhook".to_string());
            }
            meta.current_net_deletes = total_items;
            if matches!(meta.rule.as_str(), "ratio" | "wipeout") {
                let effective = meta
                    .current_net_deletes
                    .saturating_add(meta.recent_net_deletes);
                if meta.total_existing_strms < effective {
                    meta.total_existing_strms = effective;
                }
            }
        }
        if total_items > 1 {
            to_save.reason = format!("{}（已累计 {} 项待确认删除）", batch.reason, total_items);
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
        tx.commit()?;
        refresh_pending_approval_metrics_on_conn(&conn);
        Ok(to_save.id)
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
        let mut conn = self.lock_writer();
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO ignored_oversized_meta (task_id, item_key, file_size, ignored_at) VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (item_key, file_size) in items {
                stmt.execute(params![task_id, item_key, file_size, &now])?;
            }
        }
        tx.commit()?;
        Ok(())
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
