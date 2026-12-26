use super::approvals::count_pending_approvals_by_kind_on_conn;
use crate::db::{BlockingReadDb, BlockingWriteDb};
use crate::models::SyncTask;
use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension};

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

impl BlockingReadDb {
    pub fn list_tasks(&self) -> Result<Vec<SyncTask>> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare("SELECT id, json FROM sync_tasks ORDER BY rowid ASC")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for r in rows {
            let (id, raw) = r?;
            if let Some(t) = crate::db::deserialize_json_row::<SyncTask>("sync_tasks", &id, &raw) {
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
        Ok(raw.and_then(|s| crate::db::deserialize_json_row("sync_tasks", id, &s)))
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
                crate::db::deserialize_json_row_strict("sync_tasks", task_id, &raw_json)?;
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
            let mut stmt = tx.prepare(
                "SELECT net_deletes
                 FROM task_delete_events
                 WHERE task_id = ?1 AND recorded_at > ?2",
            )?;
            let rows = stmt.query_map(params![task_id, cutoff], |r| r.get::<_, i64>(0))?;
            let mut total = 0usize;
            for row in rows {
                let count = row?.max(0) as usize;
                total = total.saturating_add(count);
            }
            Ok(total)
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
}
