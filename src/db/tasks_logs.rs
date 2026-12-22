use super::{BlockingReadDb, BlockingWriteDb, Database};
use crate::models::*;
use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension};
use std::collections::{HashMap, HashSet};

pub(crate) const EMBY_DELETE_APPROVAL_REASON_PREFIX: &str = "Emby Webhook 删除同步：";

fn utc_day_bounds(now: DateTime<Utc>) -> (String, String) {
    let date = now.date_naive();
    let start_naive = date.and_hms_opt(0, 0, 0).expect("valid UTC midnight");
    let end_naive = (date + chrono::Days::new(1))
        .and_hms_opt(0, 0, 0)
        .expect("valid next UTC midnight");
    let start = DateTime::<Utc>::from_naive_utc_and_offset(start_naive, Utc);
    let end = DateTime::<Utc>::from_naive_utc_and_offset(end_naive, Utc);
    (start.to_rfc3339(), end.to_rfc3339())
}

impl BlockingReadDb {
    pub fn list_tasks(&self) -> Result<Vec<SyncTask>> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare("SELECT id, json FROM sync_tasks ORDER BY rowid ASC")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for r in rows {
            let (id, raw) = r?;
            if let Some(t) = super::deserialize_json_row::<SyncTask>("sync_tasks", &id, &raw) {
                out.push(t);
            }
        }
        Ok(out)
    }

    pub fn get_task(&self, id: &str) -> Result<Option<SyncTask>> {
        let conn = self.read_conn()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT json FROM sync_tasks WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|s| super::deserialize_json_row("sync_tasks", id, &s)))
    }
}

impl BlockingWriteDb {
    pub fn upsert_task(&self, task: &SyncTask) -> Result<()> {
        let s = serde_json::to_string(task)?;
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO sync_tasks (id, json) VALUES (?1, ?2)",
            params![task.id, s],
        )?;
        Ok(())
    }

    pub fn update_task_run_status(
        &self,
        task_id: &str,
        last_run_at: Option<DateTime<Utc>>,
        last_status: &str,
    ) -> Result<bool> {
        self.with_immediate_tx(|tx| {
            let raw: Option<String> = tx
                .query_row(
                    "SELECT json FROM sync_tasks WHERE id = ?1",
                    params![task_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(raw_json) = raw else {
                return Ok(false);
            };
            let mut live_task: SyncTask =
                super::deserialize_json_row_strict("sync_tasks", task_id, &raw_json)?;
            live_task.last_run_at = last_run_at;
            live_task.last_status = last_status.to_string();
            let updated_json = serde_json::to_string(&live_task)?;
            let affected = tx.execute(
                "UPDATE sync_tasks SET json = ?2 WHERE id = ?1",
                params![task_id, updated_json],
            )?;
            Ok(affected > 0)
        })
    }

    pub fn delete_task(&self, id: &str) -> Result<()> {
        let (delete_batches, oversized_batches) = self.with_immediate_tx(|tx| {
            tx.execute("DELETE FROM sync_tasks WHERE id = ?1", params![id])?;
            tx.execute(
                "DELETE FROM ignored_oversized_meta WHERE task_id = ?1",
                params![id],
            )?;
            tx.execute(
                "DELETE FROM task_delete_events WHERE task_id = ?1",
                params![id],
            )?;
            tx.execute(
                "DELETE FROM pending_approvals
                 WHERE json_valid(json) AND json_extract(json, '$.task_id') = ?1",
                params![id],
            )?;
            Ok(count_pending_approvals_by_kind_on_conn(tx))
        })?;
        crate::metrics::set_pending_approval_batches(delete_batches);
        crate::metrics::set_pending_oversized_meta_batches(oversized_batches);
        Ok(())
    }

    pub fn sum_recent_task_deletes_at(
        &self,
        task_id: &str,
        now_epoch_secs: i64,
        window_secs: i64,
    ) -> Result<usize> {
        let cutoff = now_epoch_secs.saturating_sub(window_secs.max(0));
        self.with_immediate_tx(|tx| {
            tx.execute(
                "DELETE FROM task_delete_events WHERE task_id = ?1 AND recorded_at <= ?2",
                params![task_id, cutoff],
            )?;
            let total: i64 = tx.query_row(
                "SELECT COALESCE(SUM(net_deletes), 0)
                 FROM task_delete_events
                 WHERE task_id = ?1 AND recorded_at > ?2",
                params![task_id, cutoff],
                |r| r.get(0),
            )?;
            Ok(total.max(0) as usize)
        })
    }

    pub fn record_task_delete_event_at(
        &self,
        task_id: &str,
        net_deletes: usize,
        now_epoch_secs: i64,
        window_secs: i64,
    ) -> Result<()> {
        if net_deletes == 0 {
            return Ok(());
        }
        self.with_immediate_tx(|tx| {
            record_task_delete_event_on_tx(tx, task_id, net_deletes, now_epoch_secs, window_secs)
        })
    }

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
                if let Some(existing) = super::deserialize_json_row::<PendingApprovalBatch>(
                    "pending_approvals",
                    &row_id,
                    &raw,
                ) {
                    if existing.task_id == batch.task_id
                        && existing.kind == ApprovalBatchKind::DeleteCircuitBreaker
                        && (existing
                            .reason
                            .starts_with(EMBY_DELETE_APPROVAL_REASON_PREFIX)
                            || existing
                                .breaker_meta
                                .as_ref()
                                .and_then(|m| m.source.as_deref())
                                == Some("emby_webhook"))
                    {
                        for p in &existing.delete_strm_paths {
                            if seen_strms.insert(p.clone()) {
                                merged_strms.push(p.clone());
                            }
                        }
                        for p in &existing.delete_folder_paths {
                            if seen_dirs.insert(p.clone()) {
                                merged_dirs.push(p.clone());
                            }
                        }
                        for p in &existing.delete_meta_paths {
                            if seen_metas.insert(p.clone()) {
                                merged_metas.push(p.clone());
                            }
                        }
                        if primary_existing.is_none() {
                            primary_existing = Some(existing);
                        } else {
                            duplicate_ids.push(row_id);
                        }
                    }
                }
            }
        }

        for p in &batch.delete_strm_paths {
            if seen_strms.insert(p.clone()) {
                merged_strms.push(p.clone());
            }
        }
        for p in &batch.delete_folder_paths {
            if seen_dirs.insert(p.clone()) {
                merged_dirs.push(p.clone());
            }
        }
        for p in &batch.delete_meta_paths {
            if seen_metas.insert(p.clone()) {
                merged_metas.push(p.clone());
            }
        }

        let mut to_save = match primary_existing {
            Some(mut existing) => {
                let prev_meta = existing.breaker_meta.take();
                existing.task_name = batch.task_name.clone();
                existing.created_at = batch.created_at;
                existing.reason = batch.reason.clone();
                existing.breaker_meta = match (prev_meta, batch.breaker_meta.clone()) {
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
                };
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
            if let Some(b) =
                super::deserialize_json_row::<PendingApprovalBatch>("pending_approvals", &id, &raw)
            {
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
        Ok(raw.and_then(|s| super::deserialize_json_row("pending_approvals", id, &s)))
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
                super::deserialize_json_row_strict("pending_approvals", id, &raw)?;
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

    pub fn append_history(&self, stats: &SyncExecutionStats) -> Result<()> {
        let s = serde_json::to_string(stats)?;
        let created_at = Utc::now().to_rfc3339();
        self.with_immediate_tx(|tx| {
            tx.execute(
                "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)",
                params![created_at, stats.task_id, s],
            )?;
            tx.execute(
                "DELETE FROM sync_history WHERE id NOT IN (
                    SELECT id FROM sync_history ORDER BY id DESC LIMIT 500
                )",
                [],
            )?;
            Ok(())
        })
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct OverviewCounts {
    pub total_accounts: usize,
    pub total_drives: usize,
    pub total_indexed_nodes: i64,
    pub total_tasks: usize,
    pub enabled_tasks: usize,
    pub active_watches: usize,
    pub pending_approvals: usize,
    pub today_completed_tasks: usize,
    pub history_completed_tasks: usize,
}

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

pub(crate) fn record_task_delete_event_on_tx(
    tx: &rusqlite::Transaction<'_>,
    task_id: &str,
    net_deletes: usize,
    now_epoch_secs: i64,
    window_secs: i64,
) -> Result<()> {
    if net_deletes == 0 {
        return Ok(());
    }
    let cutoff = now_epoch_secs.saturating_sub(window_secs.max(0));
    let count_i64 = net_deletes.min(i64::MAX as usize) as i64;
    tx.execute(
        "DELETE FROM task_delete_events WHERE task_id = ?1 AND recorded_at <= ?2",
        params![task_id, cutoff],
    )?;
    tx.execute(
        "INSERT INTO task_delete_events (task_id, net_deletes, recorded_at)
         VALUES (?1, ?2, ?3)",
        params![task_id, count_i64, now_epoch_secs],
    )?;
    Ok(())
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
            if let Some(existing) = super::deserialize_json_row::<PendingApprovalBatch>(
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

pub(crate) fn refresh_pending_approval_metrics_on_conn(conn: &rusqlite::Connection) {
    let (delete_batches, oversized_meta_batches) = count_pending_approvals_by_kind_on_conn(conn);
    crate::metrics::set_pending_approval_batches(delete_batches);
    crate::metrics::set_pending_oversized_meta_batches(oversized_meta_batches);
}

fn count_completed_runs_on_conn(
    conn: &rusqlite::Connection,
    now: DateTime<Utc>,
) -> Result<(usize, usize)> {
    let total: i64 = conn.query_row("SELECT COUNT(*) FROM sync_history", [], |r| r.get(0))?;
    let (day_start, next_day_start) = utc_day_bounds(now);
    let today: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sync_history WHERE created_at >= ?1 AND created_at < ?2",
        params![day_start, next_day_start],
        |r| r.get(0),
    )?;
    Ok((today as usize, total as usize))
}

impl BlockingReadDb {
    pub fn count_completed_runs(&self) -> Result<(usize, usize)> {
        self.count_completed_runs_at(Utc::now())
    }

    pub(crate) fn count_completed_runs_at(&self, now: DateTime<Utc>) -> Result<(usize, usize)> {
        let conn = self.read_conn()?;
        count_completed_runs_on_conn(&conn, now)
    }

    pub fn get_overview_counts(&self) -> Result<OverviewCounts> {
        let conn = self.read_conn()?;
        let total_accounts: i64 =
            conn.query_row("SELECT COUNT(*) FROM gd_accounts", [], |r| r.get(0))?;
        let (total_drives, total_indexed_nodes, active_watches): (i64, i64, i64) = conn.query_row(
            "SELECT
                COUNT(*),
                COALESCE(SUM(total_nodes), 0),
                COALESCE(SUM(CASE WHEN watch_channel_id != '' THEN 1 ELSE 0 END), 0)
             FROM gd_drives",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let (total_tasks, enabled_tasks): (i64, i64) = conn.query_row(
            "SELECT
                COUNT(*),
                COALESCE(
                    SUM(
                        CASE
                            WHEN json_valid(json) AND COALESCE(json_extract(json, '$.enabled'), 1) != 0
                            THEN 1
                            ELSE 0
                        END
                    ),
                    0
                )
             FROM sync_tasks",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let pending_approvals: i64 =
            conn.query_row("SELECT COUNT(*) FROM pending_approvals", [], |r| r.get(0))?;
        let (today_completed_tasks, history_completed_tasks) =
            match count_completed_runs_on_conn(&conn, Utc::now()) {
                Ok(counts) => counts,
                Err(err) => {
                    tracing::warn!(
                        error = %err,
                        "get_overview_counts failed to count completed runs; falling back to (0, 0)"
                    );
                    (0, 0)
                }
            };

        Ok(OverviewCounts {
            total_accounts: total_accounts.max(0) as usize,
            total_drives: total_drives.max(0) as usize,
            total_indexed_nodes,
            total_tasks: total_tasks.max(0) as usize,
            enabled_tasks: enabled_tasks.max(0) as usize,
            active_watches: active_watches.max(0) as usize,
            pending_approvals: pending_approvals.max(0) as usize,
            today_completed_tasks,
            history_completed_tasks,
        })
    }

    pub fn list_history(&self, limit: usize) -> Result<Vec<(String, SyncExecutionStats)>> {
        let conn = self.read_conn()?;
        let mut stmt = conn
            .prepare("SELECT id, created_at, json FROM sync_history ORDER BY id DESC LIMIT ?1")?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (id, ts, js) = r?;
            let id_str = id.to_string();
            if let Some(st) =
                super::deserialize_json_row::<SyncExecutionStats>("sync_history", &id_str, &js)
            {
                out.push((ts, st));
            }
        }
        Ok(out)
    }
}

impl BlockingWriteDb {
    pub fn append_media_activities(&self, records: &[MediaActivityRecord]) -> Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_writer();
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO media_activity (
                    created_at, task_id, task_name, action,
                    media_title, episode_label, file_name, rel_path,
                    file_size, meta_gc_count
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for rec in records {
                stmt.execute(params![
                    rec.created_at,
                    rec.task_id,
                    rec.task_name,
                    rec.action,
                    rec.media_title,
                    rec.episode_label,
                    rec.file_name,
                    rec.rel_path,
                    rec.file_size,
                    rec.meta_gc_count as i64,
                ])?;
            }
        }
        tx.execute(
            "DELETE FROM media_activity WHERE id NOT IN (
                SELECT id FROM media_activity ORDER BY id DESC LIMIT 600
            )",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }
}

impl BlockingReadDb {
    pub fn list_media_activities(
        &self,
        actions: &[&str],
        limit: usize,
    ) -> Result<Vec<MediaActivityRecord>> {
        if actions.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = actions.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT id, created_at, task_id, task_name, action,
                    media_title, episode_label, file_name, rel_path,
                    file_size, meta_gc_count
             FROM media_activity
             WHERE action IN ({})
             ORDER BY id DESC LIMIT ?",
            placeholders
        );
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare(&sql)?;
        let mut param_vals: Vec<rusqlite::types::Value> = actions
            .iter()
            .map(|a| rusqlite::types::Value::Text((*a).to_string()))
            .collect();
        param_vals.push(rusqlite::types::Value::Integer(limit as i64));
        let rows = stmt.query_map(rusqlite::params_from_iter(param_vals), |r| {
            Ok(MediaActivityRecord {
                id: r.get(0)?,
                created_at: r.get(1)?,
                task_id: r.get(2)?,
                task_name: r.get(3)?,
                action: r.get(4)?,
                media_title: r.get(5)?,
                episode_label: r.get(6)?,
                file_name: r.get(7)?,
                rel_path: r.get(8)?,
                file_size: r.get(9)?,
                meta_gc_count: r.get::<_, i64>(10)?.max(0) as usize,
                poster_url: None,
                emby_web_url: None,
                release_summary: None,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn count_today_media_activities(&self) -> Result<(usize, usize)> {
        self.count_today_media_activities_at(Utc::now())
    }

    pub(crate) fn count_today_media_activities_at(
        &self,
        now: DateTime<Utc>,
    ) -> Result<(usize, usize)> {
        let conn = self.read_conn()?;
        let (day_start, next_day_start) = utc_day_bounds(now);
        let (added, deleted): (i64, i64) = conn.query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN action IN ('added', 'updated') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN action IN ('deleted', 'folder_deleted') THEN 1 ELSE 0 END), 0)
             FROM media_activity
             WHERE created_at >= ?1 AND created_at < ?2",
            params![day_start, next_day_start],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok((added as usize, deleted as usize))
    }
}

#[allow(dead_code)]
impl Database {
    pub async fn list_tasks(&self) -> Result<Vec<SyncTask>> {
        self.run_blocking(|db| db.list_tasks()).await
    }

    pub async fn get_task(&self, id: &str) -> Result<Option<SyncTask>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.get_task(&id)).await
    }

    pub async fn upsert_task(&self, task: &SyncTask) -> Result<()> {
        let task = task.clone();
        self.run_blocking_write(move |db| db.upsert_task(&task))
            .await
    }

    pub async fn delete_task(&self, id: &str) -> Result<()> {
        let id = id.to_string();
        self.run_blocking_write(move |db| db.delete_task(&id)).await
    }

    pub async fn save_pending_approval(&self, batch: &PendingApprovalBatch) -> Result<()> {
        let batch = batch.clone();
        self.run_blocking_write(move |db| db.save_pending_approval(&batch))
            .await
    }

    pub async fn save_or_merge_emby_pending_approval(
        &self,
        batch: &PendingApprovalBatch,
    ) -> Result<String> {
        let batch = batch.clone();
        self.run_blocking_write(move |db| db.save_or_merge_emby_pending_approval(&batch))
            .await
    }

    pub async fn list_pending_approvals(&self) -> Result<Vec<PendingApprovalBatch>> {
        self.run_blocking(|db| db.list_pending_approvals()).await
    }

    pub async fn get_pending_approval(&self, id: &str) -> Result<Option<PendingApprovalBatch>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.get_pending_approval(&id))
            .await
    }

    pub async fn replace_pending_approval(&self, batch: &PendingApprovalBatch) -> Result<()> {
        let batch = batch.clone();
        self.run_blocking_write(move |db| db.replace_pending_approval(&batch))
            .await
    }

    pub async fn take_pending_approval(&self, id: &str) -> Result<Option<PendingApprovalBatch>> {
        let id = id.to_string();
        self.run_blocking_write(move |db| db.take_pending_approval(&id))
            .await
    }

    pub async fn list_ignored_oversized_meta(&self, task_id: &str) -> Result<HashMap<String, i64>> {
        let task_id = task_id.to_string();
        self.run_blocking(move |db| db.list_ignored_oversized_meta(&task_id))
            .await
    }

    pub async fn record_ignored_oversized_meta(
        &self,
        task_id: &str,
        items: Vec<(String, i64)>,
    ) -> Result<()> {
        let task_id = task_id.to_string();
        self.run_blocking_write(move |db| db.record_ignored_oversized_meta(&task_id, &items))
            .await
    }

    pub async fn append_history(&self, stats: &SyncExecutionStats) -> Result<()> {
        let stats = stats.clone();
        self.run_blocking_write(move |db| db.append_history(&stats))
            .await
    }

    pub async fn count_completed_runs(&self) -> Result<(usize, usize)> {
        self.run_blocking(|db| db.count_completed_runs()).await
    }

    pub async fn get_overview_counts(&self) -> Result<OverviewCounts> {
        self.run_blocking(|db| db.get_overview_counts()).await
    }

    pub async fn list_history(&self, limit: usize) -> Result<Vec<(String, SyncExecutionStats)>> {
        self.run_blocking(move |db| db.list_history(limit)).await
    }

    pub async fn append_media_activities(&self, records: &[MediaActivityRecord]) -> Result<()> {
        let records = records.to_vec();
        self.run_blocking_write(move |db| db.append_media_activities(&records))
            .await
    }

    pub async fn list_media_activities(
        &self,
        actions: &[&str],
        limit: usize,
    ) -> Result<Vec<MediaActivityRecord>> {
        let actions: Vec<String> = actions.iter().map(|s| (*s).to_string()).collect();
        self.run_blocking(move |db| {
            let refs: Vec<&str> = actions.iter().map(String::as_str).collect();
            db.list_media_activities(&refs, limit)
        })
        .await
    }

    pub async fn count_today_media_activities(&self) -> Result<(usize, usize)> {
        self.run_blocking(|db| db.count_today_media_activities())
            .await
    }

    pub async fn sum_recent_task_deletes_at(
        &self,
        task_id: &str,
        now_epoch_secs: i64,
        window_secs: i64,
    ) -> Result<usize> {
        let task_id = task_id.to_string();
        self.run_blocking_write(move |db| {
            db.sum_recent_task_deletes_at(&task_id, now_epoch_secs, window_secs)
        })
        .await
    }

    pub async fn record_task_delete_event_at(
        &self,
        task_id: &str,
        net_deletes: usize,
        now_epoch_secs: i64,
        window_secs: i64,
    ) -> Result<()> {
        let task_id = task_id.to_string();
        self.run_blocking_write(move |db| {
            db.record_task_delete_event_at(&task_id, net_deletes, now_epoch_secs, window_secs)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_daily_counters_utc_day_boundaries_and_explain_query_plan() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("daily_bounds.db")).unwrap();
        let bdb = db.blocking();

        {
            let conn = bdb.lock_writer();
            let history_rows = [
                ("2026-06-14T23:59:59.999999999+00:00", "t1"),
                ("2026-06-14T23:59:59.999Z", "t1"),
                ("2026-06-15T00:00:00+00:00", "t1"),
                ("2026-06-15T00:00:00Z", "t1"),
                ("2026-06-15T00:00:00.000001+00:00", "t1"),
                ("2026-06-15T12:34:56.789Z", "t1"),
                ("2026-06-15T23:59:59.999999+00:00", "t1"),
                ("2026-06-16T00:00:00+00:00", "t1"),
                ("2026-06-16T00:00:00Z", "t1"),
                ("2026-06-16T00:00:00.000001+00:00", "t1"),
            ];
            for (ts, tid) in history_rows {
                conn.execute(
                    "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, '{}')",
                    params![ts, tid],
                )
                .unwrap();
            }

            let activity_rows = [
                ("2026-06-14T23:59:59.999999+00:00", "added"),
                ("2026-06-15T00:00:00+00:00", "added"),
                ("2026-06-15T00:00:00Z", "updated"),
                ("2026-06-15T00:00:00.000001+00:00", "deleted"),
                ("2026-06-15T23:59:59.999999Z", "folder_deleted"),
                ("2026-06-16T00:00:00+00:00", "added"),
                ("2026-06-16T00:00:00Z", "deleted"),
            ];
            for (ts, action) in activity_rows {
                conn.execute(
                    "INSERT INTO media_activity (
                        created_at, task_id, task_name, action, media_title
                     ) VALUES (?1, 't1', 'Task', ?2, 'Show')",
                    params![ts, action],
                )
                .unwrap();
            }
        }

        let target_now = DateTime::parse_from_rfc3339("2026-06-15T15:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let (today_runs, total_runs) = bdb.count_completed_runs_at(target_now).unwrap();
        assert_eq!(
            today_runs, 5,
            "exact 5 sync_history rows fall on 2026-06-15 UTC"
        );
        assert_eq!(total_runs, 10);

        let (added, deleted) = bdb.count_today_media_activities_at(target_now).unwrap();
        assert_eq!(
            added, 2,
            "exact 2 added/updated media_activity rows fall on 2026-06-15 UTC"
        );
        assert_eq!(
            deleted, 2,
            "exact 2 deleted/folder_deleted media_activity rows fall on 2026-06-15 UTC"
        );

        // Verify EXPLAIN QUERY PLAN uses idx_sync_history_created and idx_media_activity_created
        let (day_start, next_day_start) = utc_day_bounds(target_now);
        let conn = bdb.read_conn().unwrap();

        let mut hist_stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN
                 SELECT COUNT(*) FROM sync_history WHERE created_at >= ?1 AND created_at < ?2",
            )
            .unwrap();
        let hist_plan: Vec<String> = hist_stmt
            .query_map(params![&day_start, &next_day_start], |r| {
                r.get::<_, String>(3)
            })
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let hist_plan_joined = hist_plan.join(" | ");
        assert!(
            hist_plan_joined.contains("idx_sync_history_created"),
            "count_completed_runs must use idx_sync_history_created; plan was: {}",
            hist_plan_joined
        );

        let mut act_stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN
                 SELECT
                     COALESCE(SUM(CASE WHEN action IN ('added', 'updated') THEN 1 ELSE 0 END), 0),
                     COALESCE(SUM(CASE WHEN action IN ('deleted', 'folder_deleted') THEN 1 ELSE 0 END), 0)
                 FROM media_activity
                 WHERE created_at >= ?1 AND created_at < ?2",
            )
            .unwrap();
        let act_plan: Vec<String> = act_stmt
            .query_map(params![&day_start, &next_day_start], |r| {
                r.get::<_, String>(3)
            })
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let act_plan_joined = act_plan.join(" | ");
        assert!(
            act_plan_joined.contains("idx_media_activity_created"),
            "count_today_media_activities must use idx_media_activity_created; plan was: {}",
            act_plan_joined
        );
    }

    #[test]
    fn test_get_overview_counts_matches_full_list_queries_and_handles_edge_cases() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("overview_counts.db")).unwrap();
        let bdb = db.blocking();

        // Empty tables must return zeros via COALESCE rather than NULL errors
        assert_eq!(
            bdb.get_overview_counts().unwrap(),
            OverviewCounts::default()
        );

        for idx in 0..3 {
            bdb.upsert_account(&GoogleAccount {
                id: format!("acc-{}", idx),
                name: format!("Account {}", idx),
                email: format!("acc{}@example.com", idx),
                auth_type: GoogleAuthType::OAuth,
                client_id: "cid".into(),
                client_secret: "csec".into(),
                refresh_token: "rt".into(),
                sa_private_key: String::new(),
                sa_project_id: String::new(),
                sa_token_uri: String::new(),
                oauth_scopes: String::new(),
                qps_limit: None,
                enabled: true,
                read_only_lock: false,
                created_at: Utc::now(),
            })
            .unwrap();
        }

        let mut drv1 = DriveRecord {
            drive_id: "drv-1".into(),
            account_id: "acc-0".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Movies".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            watch_channel_id: "chan-1".into(),
            watch_resource_id: "res-1".into(),
            watch_expiration: None,
            total_nodes: 120,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        bdb.upsert_drive(&drv1).unwrap();
        drv1.drive_id = "drv-2".into();
        drv1.drive_name = "Shows".into();
        drv1.watch_channel_id.clear();
        drv1.total_nodes = 85;
        bdb.upsert_drive(&drv1).unwrap();

        let make_task = |id: &str, enabled: bool| SyncTask {
            id: id.into(),
            name: format!("Task {}", id),
            enabled,
            drive_id: "drv-1".into(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: "drv-1".into(),
            local_mount_root: String::new(),
            strm_output_dir: "/tmp/strm".into(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 0,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Cloud,
            cloud_link_type: CloudLinkType::Custom,
            cloud_base_url: "https://example.com".into(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: false,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            max_meta_size_mb: 100,
            oversized_meta_approval_enabled: true,
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: String::new(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: String::new(),
        };

        bdb.upsert_task(&make_task("task-enabled", true)).unwrap();
        bdb.upsert_task(&make_task("task-disabled", false)).unwrap();

        // Insert a legacy task JSON row omitting `enabled`, which defaults to true
        let mut legacy_val = serde_json::to_value(make_task("task-legacy-default", true)).unwrap();
        legacy_val.as_object_mut().unwrap().remove("enabled");
        {
            let conn = bdb.lock_writer();
            conn.execute(
                "INSERT INTO sync_tasks (id, json) VALUES (?1, ?2)",
                params!["task-legacy-default", legacy_val.to_string()],
            )
            .unwrap();
        }

        bdb.save_pending_approval(&PendingApprovalBatch {
            id: "appr-1".into(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: "task-enabled".into(),
            task_name: "Task task-enabled".into(),
            created_at: Utc::now(),
            reason: "delete threshold".into(),
            breaker_meta: None,
            delete_strm_paths: vec!["/tmp/a.strm".into()],
            delete_folder_paths: vec![],
            delete_meta_paths: vec![],
            oversized_meta_items: Vec::new(),
        })
        .unwrap();

        bdb.append_history(&SyncExecutionStats {
            task_id: "task-enabled".into(),
            task_name: "Task task-enabled".into(),
            mode: "incremental".into(),
            ..Default::default()
        })
        .unwrap();

        let counts = bdb.get_overview_counts().unwrap();
        let accounts = bdb.list_accounts().unwrap();
        let drives = bdb.list_drives().unwrap();
        let tasks = bdb.list_tasks().unwrap();
        let approvals = bdb.list_pending_approvals().unwrap();
        let (today_runs, total_runs) = bdb.count_completed_runs().unwrap();

        assert_eq!(counts.total_accounts, accounts.len());
        assert_eq!(counts.total_drives, drives.len());
        assert_eq!(
            counts.total_indexed_nodes,
            drives.iter().map(|d| d.total_nodes).sum::<i64>()
        );
        assert_eq!(
            counts.active_watches,
            drives
                .iter()
                .filter(|d| !d.watch_channel_id.is_empty())
                .count()
        );
        assert_eq!(counts.total_tasks, tasks.len());
        assert_eq!(
            counts.enabled_tasks,
            tasks.iter().filter(|t| t.enabled).count()
        );
        assert_eq!(counts.pending_approvals, approvals.len());
        assert_eq!(counts.today_completed_tasks, today_runs);
        assert_eq!(counts.history_completed_tasks, total_runs);

        // Malformed JSON in sync_tasks must not trigger a SQLite json_extract error
        {
            let conn = bdb.lock_writer();
            conn.execute(
                "INSERT INTO sync_tasks (id, json) VALUES (?1, ?2)",
                params!["task-malformed", "{not-valid-json"],
            )
            .unwrap();
        }
        let counts_with_malformed = bdb.get_overview_counts().unwrap();
        assert_eq!(counts_with_malformed.total_tasks, 4);
        assert_eq!(counts_with_malformed.enabled_tasks, 2);
    }

    #[test]
    fn test_update_task_run_status_preserves_concurrent_edits_and_never_resurrects_deleted() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("task_status.db")).unwrap();
        let bdb = db.blocking();

        let mut task = SyncTask {
            id: "task-scoped-1".into(),
            name: "Initial Name".into(),
            enabled: true,
            drive_id: "drv-1".into(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: "drv-1".into(),
            local_mount_root: String::new(),
            strm_output_dir: "/tmp/strm".into(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 300,
            full_sync_interval_hours: 24,
            num_threads: 4,
            meta_download_cap: 4,
            meta_upload_streams: 2,
            meta_upload_cap: 2,
            strm_mode: StrmMode::Cloud,
            cloud_link_type: CloudLinkType::Custom,
            cloud_base_url: "https://example.com".into(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: false,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            max_meta_size_mb: 100,
            oversized_meta_approval_enabled: true,
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: String::new(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: String::new(),
        };
        bdb.upsert_task(&task).unwrap();

        // Simulate a concurrent user edit modifying task name and output directory
        task.name = "User Edited Name".into();
        task.strm_output_dir = "/tmp/strm-edited".into();
        bdb.upsert_task(&task).unwrap();

        let run_at = Utc::now();
        let updated = bdb
            .update_task_run_status("task-scoped-1", Some(run_at), "FullSync: +2 / -0 STRM")
            .unwrap();
        assert!(updated);

        let live = bdb.get_task("task-scoped-1").unwrap().unwrap();
        assert_eq!(live.name, "User Edited Name");
        assert_eq!(live.strm_output_dir, "/tmp/strm-edited");
        assert_eq!(live.last_run_at, Some(run_at));
        assert_eq!(live.last_status, "FullSync: +2 / -0 STRM");

        // Deleting the task before a sync commits must not resurrect it
        bdb.delete_task("task-scoped-1").unwrap();
        let updated_missing = bdb
            .update_task_run_status("task-scoped-1", Some(Utc::now()), "Incremental: +1 STRM")
            .unwrap();
        assert!(!updated_missing);
        assert!(bdb.get_task("task-scoped-1").unwrap().is_none());
    }

    #[test]
    fn test_task_delete_events_ledger_prune_index_plan_and_delete_task_cleanup() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("delete_ledger.db")).unwrap();
        let bdb = db.blocking();
        let window_secs = 15 * 60;
        let t0 = 1_700_000_000i64;

        bdb.record_task_delete_event_at("task-a", 0, t0, window_secs)
            .unwrap();
        assert_eq!(
            bdb.sum_recent_task_deletes_at("task-a", t0, window_secs)
                .unwrap(),
            0
        );

        bdb.record_task_delete_event_at("task-a", 6, t0, window_secs)
            .unwrap();
        bdb.record_task_delete_event_at("task-b", 4, t0, window_secs)
            .unwrap();
        let t1 = t0 + 600;
        bdb.record_task_delete_event_at("task-a", 5, t1, window_secs)
            .unwrap();
        assert_eq!(
            bdb.sum_recent_task_deletes_at("task-a", t1, window_secs)
                .unwrap(),
            11
        );
        assert_eq!(
            bdb.sum_recent_task_deletes_at("task-b", t1, window_secs)
                .unwrap(),
            4
        );

        // Verify EXPLAIN QUERY PLAN uses idx_task_delete_events_task_recorded
        {
            let conn = bdb.read_conn().unwrap();
            let mut stmt = conn
                .prepare(
                    "EXPLAIN QUERY PLAN
                     SELECT COALESCE(SUM(net_deletes), 0)
                     FROM task_delete_events
                     WHERE task_id = ?1 AND recorded_at > ?2",
                )
                .unwrap();
            let plan: Vec<String> = stmt
                .query_map(params!["task-a", t1 - window_secs], |r| {
                    r.get::<_, String>(3)
                })
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            let joined = plan.join(" | ");
            assert!(
                joined.contains("idx_task_delete_events_task_recorded"),
                "delete ledger sum must use idx_task_delete_events_task_recorded; plan: {}",
                joined
            );
        }

        // At t0 + window_secs, the t0 entry expires while t1 remains active
        let t2 = t0 + window_secs;
        assert_eq!(
            bdb.sum_recent_task_deletes_at("task-a", t2, window_secs)
                .unwrap(),
            5
        );
        assert_eq!(
            bdb.sum_recent_task_deletes_at("task-b", t2, window_secs)
                .unwrap(),
            0
        );

        // Deleting a task removes its task_delete_events rows
        bdb.delete_task("task-a").unwrap();
        assert_eq!(
            bdb.sum_recent_task_deletes_at("task-a", t2, window_secs)
                .unwrap(),
            0
        );
    }

    #[test]
    fn test_count_pending_approvals_by_kind_and_legacy_rows() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("approval_counts.db")).unwrap();
        let bdb = db.blocking();

        assert_eq!(
            count_pending_approvals_by_kind_on_conn(&bdb.read_conn().unwrap()),
            (0, 0)
        );

        let oversized = PendingApprovalBatch {
            id: "ov-1".into(),
            kind: ApprovalBatchKind::OversizedMeta,
            task_id: "t1".into(),
            task_name: "Task 1".into(),
            created_at: Utc::now(),
            reason: "oversized".into(),
            breaker_meta: None,
            delete_strm_paths: Vec::new(),
            delete_folder_paths: Vec::new(),
            delete_meta_paths: Vec::new(),
            oversized_meta_items: vec![PendingOversizedMetaItem {
                item_key: "big.nfo".into(),
                drive_id: "drv-1".into(),
                file_id: "f-1".into(),
                rel_path: "big.nfo".into(),
                full_cloud_path: "/big.nfo".into(),
                dst_path: "/tmp/big.nfo".into(),
                local_mount_root: String::new(),
                use_local_mount: false,
                file_size: 20 * 1024 * 1024,
                limit_mb: 10,
            }],
        };
        bdb.save_pending_approval(&oversized).unwrap();
        assert_eq!(
            count_pending_approvals_by_kind_on_conn(&bdb.read_conn().unwrap()),
            (0, 1)
        );
        assert_eq!(bdb.get_overview_counts().unwrap().pending_approvals, 1);

        let del = PendingApprovalBatch {
            id: "del-1".into(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: "t1".into(),
            task_name: "Task 1".into(),
            created_at: Utc::now(),
            reason: "delete stop".into(),
            breaker_meta: None,
            delete_strm_paths: vec!["/tmp/a.strm".into()],
            delete_folder_paths: Vec::new(),
            delete_meta_paths: Vec::new(),
            oversized_meta_items: Vec::new(),
        };
        bdb.save_pending_approval(&del).unwrap();
        assert_eq!(
            count_pending_approvals_by_kind_on_conn(&bdb.read_conn().unwrap()),
            (1, 1)
        );

        // Legacy row without `kind` must default to DeleteCircuitBreaker.
        {
            let conn = bdb.lock_writer();
            let legacy_json = serde_json::json!({
                "id": "legacy-1",
                "task_id": "t-legacy",
                "task_name": "Legacy",
                "created_at": Utc::now().to_rfc3339(),
                "reason": "legacy",
                "delete_strm_paths": ["/tmp/legacy.strm"]
            })
            .to_string();
            conn.execute(
                "INSERT INTO pending_approvals (id, json) VALUES (?1, ?2)",
                params!["legacy-1", legacy_json],
            )
            .unwrap();
        }
        assert_eq!(
            count_pending_approvals_by_kind_on_conn(&bdb.read_conn().unwrap()),
            (2, 1)
        );
        assert_eq!(bdb.get_overview_counts().unwrap().pending_approvals, 3);
    }

    #[test]
    fn test_delete_task_atomically_removes_matching_pending_approvals_and_updates_count() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("delete_task_approvals.db")).unwrap();
        let bdb = db.blocking();

        let make_task = |id: &str| SyncTask {
            id: id.into(),
            name: format!("Task {}", id),
            enabled: true,
            drive_id: "drv-1".into(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: "root-1".into(),
            local_mount_root: String::new(),
            strm_output_dir: "/tmp/strm".into(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 0,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Cloud,
            cloud_link_type: CloudLinkType::Custom,
            cloud_base_url: "https://example.com".into(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: false,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            max_meta_size_mb: 100,
            oversized_meta_approval_enabled: true,
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: String::new(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: String::new(),
        };

        bdb.upsert_task(&make_task("task-del")).unwrap();
        bdb.upsert_task(&make_task("task-keep")).unwrap();

        bdb.save_pending_approval(&PendingApprovalBatch {
            id: "batch-del-1".into(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: "task-del".into(),
            task_name: "Task task-del".into(),
            created_at: Utc::now(),
            reason: "delete breaker".into(),
            breaker_meta: None,
            delete_strm_paths: vec!["/tmp/strm/a.strm".into()],
            delete_folder_paths: vec![],
            delete_meta_paths: vec![],
            oversized_meta_items: Vec::new(),
        })
        .unwrap();
        bdb.save_pending_approval(&PendingApprovalBatch {
            id: "batch-del-2".into(),
            kind: ApprovalBatchKind::OversizedMeta,
            task_id: "task-del".into(),
            task_name: "Task task-del".into(),
            created_at: Utc::now(),
            reason: "oversized meta".into(),
            breaker_meta: None,
            delete_strm_paths: vec![],
            delete_folder_paths: vec![],
            delete_meta_paths: vec![],
            oversized_meta_items: vec![PendingOversizedMetaItem {
                item_key: "f1".into(),
                drive_id: "drv-1".into(),
                file_id: "f1".into(),
                rel_path: "big.nfo".into(),
                full_cloud_path: "/Movies/big.nfo".into(),
                dst_path: "/tmp/strm/big.nfo".into(),
                local_mount_root: String::new(),
                use_local_mount: false,
                file_size: 200 * 1024 * 1024,
                limit_mb: 100,
            }],
        })
        .unwrap();
        bdb.save_pending_approval(&PendingApprovalBatch {
            id: "batch-keep-1".into(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: "task-keep".into(),
            task_name: "Task task-keep".into(),
            created_at: Utc::now(),
            reason: "other task".into(),
            breaker_meta: None,
            delete_strm_paths: vec!["/tmp/strm/b.strm".into()],
            delete_folder_paths: vec![],
            delete_meta_paths: vec![],
            oversized_meta_items: Vec::new(),
        })
        .unwrap();

        assert_eq!(bdb.get_overview_counts().unwrap().pending_approvals, 3);
        assert_eq!(bdb.list_pending_approvals().unwrap().len(), 3);

        bdb.delete_task("task-del").unwrap();

        assert!(bdb.get_task("task-del").unwrap().is_none());
        assert!(bdb.get_task("task-keep").unwrap().is_some());
        assert!(bdb.get_pending_approval("batch-del-1").unwrap().is_none());
        assert!(bdb.get_pending_approval("batch-del-2").unwrap().is_none());
        assert!(bdb.get_pending_approval("batch-keep-1").unwrap().is_some());
        assert_eq!(bdb.get_overview_counts().unwrap().pending_approvals, 1);
        let remaining = bdb.list_pending_approvals().unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "batch-keep-1");
    }

    #[test]
    fn test_save_or_merge_emby_pending_approval_reconciles_source_and_baseline() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("emby_merge_meta.db")).unwrap();
        let bdb = db.blocking();

        let first_ratio = PendingApprovalBatch {
            id: "emby-ratio-1".into(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: "task-ratio".into(),
            task_name: "Movies".into(),
            created_at: Utc::now(),
            reason: format!("{}比例熔断", EMBY_DELETE_APPROVAL_REASON_PREFIX),
            breaker_meta: Some(CircuitBreakerMeta {
                rule: "ratio".into(),
                source: Some("emby_webhook".into()),
                current_net_deletes: 1,
                recent_net_deletes: 99,
                window_minutes: 15,
                threshold_count: 200,
                threshold_ratio: 0.15,
                total_existing_strms: 100,
            }),
            delete_strm_paths: vec!["/strm/a.strm".into()],
            delete_folder_paths: Vec::new(),
            delete_meta_paths: Vec::new(),
            oversized_meta_items: Vec::new(),
        };
        let saved_id = bdb
            .save_or_merge_emby_pending_approval(&first_ratio)
            .unwrap();
        assert_eq!(saved_id, "emby-ratio-1");

        let second_ratio = PendingApprovalBatch {
            id: "emby-ratio-2".into(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: "task-ratio".into(),
            task_name: "Movies".into(),
            created_at: Utc::now(),
            reason: format!("{}比例熔断", EMBY_DELETE_APPROVAL_REASON_PREFIX),
            breaker_meta: Some(CircuitBreakerMeta {
                rule: "ratio".into(),
                source: None,
                current_net_deletes: 1,
                recent_net_deletes: 99,
                window_minutes: 15,
                threshold_count: 200,
                threshold_ratio: 0.15,
                total_existing_strms: 99,
            }),
            delete_strm_paths: vec!["/strm/b.strm".into(), "/strm/c.strm".into()],
            delete_folder_paths: Vec::new(),
            delete_meta_paths: Vec::new(),
            oversized_meta_items: Vec::new(),
        };
        let merged_id = bdb
            .save_or_merge_emby_pending_approval(&second_ratio)
            .unwrap();
        assert_eq!(merged_id, "emby-ratio-1");

        let merged = bdb.get_pending_approval("emby-ratio-1").unwrap().unwrap();
        let meta = merged.breaker_meta.expect("merged breaker_meta");
        assert_eq!(meta.source.as_deref(), Some("emby_webhook"));
        assert_eq!(meta.current_net_deletes, 3);
        assert_eq!(meta.recent_net_deletes, 99);
        assert_eq!(meta.total_existing_strms, 102);
        assert!(
            meta.current_net_deletes + meta.recent_net_deletes <= meta.total_existing_strms,
            "merged ratio baseline must never produce >100% fractions"
        );

        let wipeout_first = PendingApprovalBatch {
            id: "emby-wipe-1".into(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: "task-wipe".into(),
            task_name: "Anime".into(),
            created_at: Utc::now(),
            reason: format!("{}清空保护", EMBY_DELETE_APPROVAL_REASON_PREFIX),
            breaker_meta: Some(CircuitBreakerMeta {
                rule: "wipeout".into(),
                source: Some("emby_webhook".into()),
                current_net_deletes: 1,
                recent_net_deletes: 20,
                window_minutes: 15,
                threshold_count: 200,
                threshold_ratio: 0.15,
                total_existing_strms: 21,
            }),
            delete_strm_paths: vec!["/strm/w1.strm".into()],
            delete_folder_paths: Vec::new(),
            delete_meta_paths: Vec::new(),
            oversized_meta_items: Vec::new(),
        };
        bdb.save_or_merge_emby_pending_approval(&wipeout_first)
            .unwrap();
        let wipeout_second = PendingApprovalBatch {
            id: "emby-wipe-2".into(),
            delete_strm_paths: vec!["/strm/w2.strm".into()],
            ..wipeout_first.clone()
        };
        bdb.save_or_merge_emby_pending_approval(&wipeout_second)
            .unwrap();
        let merged_wipe = bdb.get_pending_approval("emby-wipe-1").unwrap().unwrap();
        let wipe_meta = merged_wipe.breaker_meta.unwrap();
        assert_eq!(wipe_meta.source.as_deref(), Some("emby_webhook"));
        assert_eq!(wipe_meta.current_net_deletes, 2);
        assert_eq!(wipe_meta.total_existing_strms, 22);

        // Partial breaker_meta JSON missing `rule` must still load from SQLite.
        {
            let conn = bdb.lock_writer();
            let partial = serde_json::json!({
                "id": "partial-meta-row",
                "task_id": "t-partial",
                "task_name": "Partial",
                "created_at": Utc::now().to_rfc3339(),
                "reason": "legacy reason",
                "breaker_meta": {
                    "current_net_deletes": 5
                },
                "delete_strm_paths": ["/strm/p.strm"]
            })
            .to_string();
            conn.execute(
                "INSERT INTO pending_approvals (id, json) VALUES (?1, ?2)",
                params!["partial-meta-row", partial],
            )
            .unwrap();
        }
        let loaded = bdb
            .get_pending_approval("partial-meta-row")
            .unwrap()
            .expect("partial breaker_meta row must deserialize");
        assert_eq!(loaded.breaker_meta.unwrap().rule, "");
    }
}
