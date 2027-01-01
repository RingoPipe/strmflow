use super::{ClearedWatchChannel, ClearedWatchTarget, DeleteDriveOutcome};
use crate::db::schema::{
    should_use_bulk_fts5_rebuild_for_delete, DROP_GD_NODES_FTS5_TRIGGERS_SQL,
    GD_NODES_FTS5_TRIGGERS_SQL,
};
use crate::db::BlockingWriteDb;
use crate::models::GoogleAccount;
use anyhow::Result;
use rusqlite::{params, OptionalExtension, TransactionBehavior};

fn load_cleared_watch_target(
    tx: &rusqlite::Transaction<'_>,
    drive_id: &str,
) -> rusqlite::Result<Option<ClearedWatchTarget>> {
    let row = tx
        .query_row(
            "SELECT account_id, watch_account_id, watch_channel_id, watch_resource_id
             FROM gd_drives
             WHERE drive_id = ?1",
            params![drive_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((account_id, watch_account_id, channel_id, resource_id)) = row else {
        return Ok(None);
    };
    if channel_id.is_empty() && resource_id.is_empty() {
        return Ok(None);
    }
    let effective_account_id = if watch_account_id.trim().is_empty() {
        account_id
    } else {
        watch_account_id
    };
    let account = if effective_account_id.trim().is_empty() {
        None
    } else {
        tx.query_row(
            "SELECT json FROM gd_accounts WHERE id = ?1",
            params![&effective_account_id],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .and_then(|raw| {
            crate::db::deserialize_json_row::<GoogleAccount>(
                "gd_accounts",
                &effective_account_id,
                &raw,
            )
        })
    };
    Ok(Some(ClearedWatchTarget {
        drive_id: drive_id.to_string(),
        watch: ClearedWatchChannel {
            account_id: effective_account_id,
            channel_id,
            resource_id,
        },
        account,
    }))
}

impl BlockingWriteDb {
    pub fn delete_drive(&self, drive_id: &str) -> Result<DeleteDriveOutcome> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let drive_name: Option<String> = tx
            .query_row(
                "SELECT drive_name FROM gd_drives WHERE drive_id = ?1",
                params![drive_id],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        let cleared_watch = load_cleared_watch_target(&tx, drive_id)?;

        let task_rows: Vec<(String, String)> = {
            let mut stmt = tx.prepare(
                "SELECT id, COALESCE(json_extract(json, '$.name'), id) FROM sync_tasks
                 WHERE json_valid(json) AND json_extract(json, '$.drive_id') = ?1",
            )?;
            let rows = stmt.query_map(params![drive_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            rows.collect::<std::result::Result<Vec<_>, _>>()?
        };
        let deleted_task_names: Vec<String> =
            task_rows.iter().map(|(_, name)| name.clone()).collect();

        let approval_counts = if !task_rows.is_empty() {
            let mut del_task_stmt = tx.prepare("DELETE FROM sync_tasks WHERE id = ?1")?;
            let mut del_ignored_stmt =
                tx.prepare("DELETE FROM ignored_oversized_meta WHERE task_id = ?1")?;
            let mut del_events_stmt =
                tx.prepare("DELETE FROM task_delete_events WHERE task_id = ?1")?;
            let mut del_approvals_stmt = tx.prepare(
                "DELETE FROM pending_approvals
                 WHERE json_valid(json) AND json_extract(json, '$.task_id') = ?1",
            )?;
            for (task_id, _) in &task_rows {
                del_task_stmt.execute(params![task_id])?;
                del_ignored_stmt.execute(params![task_id])?;
                del_events_stmt.execute(params![task_id])?;
                del_approvals_stmt.execute(params![task_id])?;
            }
            Some(crate::db::tasks_logs::count_pending_approvals_by_kind_on_conn(&tx))
        } else {
            None
        };

        let use_bulk_fts5_rebuild = if self.inner.fts5_trigram_enabled {
            let existing_drive_nodes: usize = tx
                .query_row(
                    "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1",
                    params![drive_id],
                    |r| r.get::<_, i64>(0),
                )?
                .max(0) as usize;
            let total_nodes: usize = tx
                .query_row("SELECT COUNT(*) FROM gd_nodes", [], |r| r.get::<_, i64>(0))?
                .max(0) as usize;
            should_use_bulk_fts5_rebuild_for_delete(existing_drive_nodes, total_nodes)
        } else {
            false
        };
        if use_bulk_fts5_rebuild {
            tx.execute_batch(DROP_GD_NODES_FTS5_TRIGGERS_SQL)?;
        }
        tx.execute(
            "DELETE FROM gd_nodes WHERE drive_id = ?1",
            params![drive_id],
        )?;
        tx.execute(
            "DELETE FROM gd_account_drive_roles WHERE drive_id = ?1",
            params![drive_id],
        )?;
        tx.execute(
            "DELETE FROM gd_drives WHERE drive_id = ?1",
            params![drive_id],
        )?;
        if use_bulk_fts5_rebuild {
            tx.execute_batch(GD_NODES_FTS5_TRIGGERS_SQL)?;
            tx.execute(
                "INSERT INTO gd_nodes_fts(gd_nodes_fts) VALUES('rebuild')",
                [],
            )?;
        }
        tx.commit()?;
        if let Some((delete_batches, oversized_batches)) = approval_counts {
            crate::metrics::set_pending_approval_batches(delete_batches);
            crate::metrics::set_pending_oversized_meta_batches(oversized_batches);
        }
        Ok(DeleteDriveOutcome {
            drive_name,
            cleared_watch,
            deleted_task_names,
        })
    }
}
