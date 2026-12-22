use crate::db::Database;
use anyhow::Result;
use rusqlite::{params, Connection, TransactionBehavior};

pub(in crate::db) const GD_NODES_FTS5_TRIGGERS_SQL: &str = "
            CREATE TRIGGER IF NOT EXISTS gd_nodes_fts_ai AFTER INSERT ON gd_nodes BEGIN
                INSERT INTO gd_nodes_fts(rowid, name) VALUES (new.rowid, new.name);
            END;

            CREATE TRIGGER IF NOT EXISTS gd_nodes_fts_ad AFTER DELETE ON gd_nodes BEGIN
                INSERT INTO gd_nodes_fts(gd_nodes_fts, rowid, name) VALUES('delete', old.rowid, old.name);
            END;

            CREATE TRIGGER IF NOT EXISTS gd_nodes_fts_au AFTER UPDATE OF name ON gd_nodes
            WHEN old.name != new.name BEGIN
                INSERT INTO gd_nodes_fts(gd_nodes_fts, rowid, name) VALUES('delete', old.rowid, old.name);
                INSERT INTO gd_nodes_fts(rowid, name) VALUES (new.rowid, new.name);
            END;";

pub(in crate::db) const DROP_GD_NODES_FTS5_TRIGGERS_SQL: &str = "
            DROP TRIGGER IF EXISTS gd_nodes_fts_ai;
            DROP TRIGGER IF EXISTS gd_nodes_fts_ad;
            DROP TRIGGER IF EXISTS gd_nodes_fts_au;";

const FTS5_BULK_REBUILD_MIN_ROWS: usize = 256;
pub(in crate::db) const GD_NODES_FTS5_DIRTY_KV_KEY: &str = "gd_nodes_fts5_dirty";

pub(in crate::db) fn should_use_bulk_fts5_rebuild_for_replace(
    existing_drive_nodes: usize,
    incoming_nodes: usize,
    total_nodes: usize,
) -> bool {
    let changed_rows = existing_drive_nodes.saturating_add(incoming_nodes);
    if changed_rows < FTS5_BULK_REBUILD_MIN_ROWS {
        return false;
    }
    let remaining_nodes = total_nodes.saturating_sub(existing_drive_nodes);
    let total_nodes_after = remaining_nodes
        .saturating_add(incoming_nodes)
        .saturating_add(1);
    total_nodes_after <= changed_rows.saturating_mul(3)
}

pub(in crate::db) fn should_use_bulk_fts5_rebuild_for_delete(
    existing_drive_nodes: usize,
    total_nodes: usize,
) -> bool {
    if existing_drive_nodes < FTS5_BULK_REBUILD_MIN_ROWS {
        return false;
    }
    let remaining_nodes = total_nodes.saturating_sub(existing_drive_nodes);
    remaining_nodes.saturating_mul(2) <= existing_drive_nodes
}

impl Database {
    fn mark_gd_nodes_fts5_fallback(conn: &mut Connection) -> Result<()> {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(DROP_GD_NODES_FTS5_TRIGGERS_SQL)?;
        tx.execute(
            "INSERT OR REPLACE INTO app_kv (key, val) VALUES (?1, '1')",
            params![GD_NODES_FTS5_DIRTY_KV_KEY],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub(in crate::db) fn init_gd_nodes_fts5(conn: &mut Connection) -> bool {
        let setup_res: Result<()> = (|| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let fts_existed: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'gd_nodes_fts')",
                [],
                |r| r.get::<_, i64>(0),
            )? != 0;
            let trigger_count: i64 = tx.query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'trigger'
                   AND name IN ('gd_nodes_fts_ai', 'gd_nodes_fts_ad', 'gd_nodes_fts_au')",
                [],
                |r| r.get(0),
            )?;
            let all_triggers_existed = trigger_count == 3;
            let fts_dirty: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM app_kv WHERE key = ?1)",
                params![GD_NODES_FTS5_DIRTY_KV_KEY],
                |r| r.get::<_, i64>(0),
            )? != 0;

            tx.execute_batch(
                "CREATE VIRTUAL TABLE IF NOT EXISTS gd_nodes_fts USING fts5(
                    name,
                    content='gd_nodes',
                    content_rowid='rowid',
                    tokenize='trigram'
                );",
            )?;

            // Rebuild whenever the index was missing, empty, had missing triggers, or ran in fallback mode.
            let has_nodes: bool =
                tx.query_row("SELECT EXISTS(SELECT 1 FROM gd_nodes LIMIT 1)", [], |r| {
                    r.get::<_, i64>(0)
                })? != 0;
            let fts_has_docs: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM gd_nodes_fts_docsize LIMIT 1)",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .unwrap_or(0)
                != 0;
            let stale_after_fallback = !all_triggers_existed || fts_dirty;
            let needs_rebuild = (has_nodes
                && (!fts_existed || !fts_has_docs || stale_after_fallback))
                || (fts_has_docs && stale_after_fallback);

            if needs_rebuild {
                tx.execute(
                    "INSERT INTO gd_nodes_fts(gd_nodes_fts) VALUES('rebuild')",
                    [],
                )?;
            }

            tx.execute_batch(GD_NODES_FTS5_TRIGGERS_SQL)?;
            if fts_dirty {
                tx.execute(
                    "DELETE FROM app_kv WHERE key = ?1",
                    params![GD_NODES_FTS5_DIRTY_KV_KEY],
                )?;
            }
            tx.commit()?;
            Ok(())
        })();

        if let Err(err) = setup_res {
            tracing::warn!(
                "SQLite FTS5 trigram index unavailable; falling back to covering-index LIKE search: {}",
                err
            );
            if let Err(drop_err) = Self::mark_gd_nodes_fts5_fallback(conn) {
                tracing::warn!(
                    "Failed to drop stale gd_nodes_fts triggers or mark fallback dirty state: {}",
                    drop_err
                );
            }
            return false;
        }
        true
    }
}
