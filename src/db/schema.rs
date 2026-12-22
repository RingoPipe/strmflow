use super::Database;
use crate::models::{parse_media_title_and_episode, SyncExecutionStats};
use anyhow::Result;
use rusqlite::{params, Connection, Transaction, TransactionBehavior};
use std::collections::HashSet;

pub(super) const SCHEMA_VERSION: i32 = 5;

pub(super) struct SchemaMigration {
    pub(super) version: i32,
    pub(super) apply: fn(&Transaction<'_>) -> Result<()>,
}

const GD_DRIVES_INCREMENTAL_COLUMNS: &[(&str, &str)] = &[
    (
        "remark",
        "ALTER TABLE gd_drives ADD COLUMN remark TEXT NOT NULL DEFAULT ''",
    ),
    (
        "pool_id",
        "ALTER TABLE gd_drives ADD COLUMN pool_id TEXT NOT NULL DEFAULT ''",
    ),
    (
        "pull_concurrency_mode",
        "ALTER TABLE gd_drives ADD COLUMN pull_concurrency_mode TEXT NOT NULL DEFAULT 'auto'",
    ),
    (
        "pull_concurrency",
        "ALTER TABLE gd_drives ADD COLUMN pull_concurrency INTEGER NOT NULL DEFAULT 0",
    ),
    (
        "pull_calibrated_at",
        "ALTER TABLE gd_drives ADD COLUMN pull_calibrated_at TEXT",
    ),
    (
        "watch_account_id",
        "ALTER TABLE gd_drives ADD COLUMN watch_account_id TEXT NOT NULL DEFAULT ''",
    ),
    (
        "pull_stream_cap",
        "ALTER TABLE gd_drives ADD COLUMN pull_stream_cap INTEGER NOT NULL DEFAULT 0",
    ),
];

const SCHEMA_MIGRATIONS: &[SchemaMigration] = &[
    SchemaMigration {
        version: 1,
        apply: Database::apply_base_schema_migration,
    },
    SchemaMigration {
        version: 2,
        apply: Database::apply_incremental_column_migrations,
    },
    SchemaMigration {
        version: 3,
        apply: Database::backfill_media_activity,
    },
    SchemaMigration {
        version: 4,
        apply: Database::apply_task_delete_events_migration,
    },
    SchemaMigration {
        version: SCHEMA_VERSION,
        apply: Database::apply_ignored_oversized_meta_migration,
    },
];

pub(super) const GD_NODES_FTS5_TRIGGERS_SQL: &str = "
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

pub(super) const DROP_GD_NODES_FTS5_TRIGGERS_SQL: &str = "
            DROP TRIGGER IF EXISTS gd_nodes_fts_ai;
            DROP TRIGGER IF EXISTS gd_nodes_fts_ad;
            DROP TRIGGER IF EXISTS gd_nodes_fts_au;";

const FTS5_BULK_REBUILD_MIN_ROWS: usize = 256;
pub(super) const GD_NODES_FTS5_DIRTY_KV_KEY: &str = "gd_nodes_fts5_dirty";

pub(super) fn should_use_bulk_fts5_rebuild_for_replace(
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

pub(super) fn should_use_bulk_fts5_rebuild_for_delete(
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
    pub(super) fn migrate_on_conn(conn: &mut Connection) -> Result<bool> {
        Self::run_migrations(conn, SCHEMA_MIGRATIONS)?;
        let fts5_trigram_enabled = Self::init_gd_nodes_fts5(conn);
        Ok(fts5_trigram_enabled)
    }

    pub(super) fn run_migrations(
        conn: &mut Connection,
        migrations: &[SchemaMigration],
    ) -> Result<()> {
        let current_version: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let max_supported_version = migrations
            .iter()
            .map(|step| step.version)
            .max()
            .unwrap_or(0);
        if current_version > max_supported_version {
            anyhow::bail!(
                "Database schema version {} is newer than this StrmFlow binary supports (max supported version: {}). Upgrade StrmFlow or restore a compatible database backup.",
                current_version,
                max_supported_version
            );
        }
        for step in migrations {
            if current_version < step.version {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                (step.apply)(&tx)?;
                tx.execute_batch(&format!("PRAGMA user_version = {}", step.version))?;
                tx.commit()?;
            }
        }
        Ok(())
    }

    fn apply_base_schema_migration(tx: &Transaction<'_>) -> Result<()> {
        Self::apply_base_schema_ddl(tx)?;
        tx.execute("DROP INDEX IF EXISTS idx_nodes_drive_parent_name", [])?;
        Ok(())
    }

    fn apply_base_schema_ddl(conn: &Connection) -> Result<()> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS app_kv (
                key TEXT PRIMARY KEY,
                val TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS gd_accounts (
                id TEXT PRIMARY KEY,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS gd_account_pools (
                id TEXT PRIMARY KEY,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS gd_drives (
                drive_id TEXT PRIMARY KEY,
                account_id TEXT NOT NULL,
                watch_account_id TEXT NOT NULL DEFAULT '',
                drive_name TEXT NOT NULL,
                is_team_drive INTEGER NOT NULL DEFAULT 1,
                start_page_token TEXT NOT NULL DEFAULT '',
                watch_channel_id TEXT NOT NULL DEFAULT '',
                watch_resource_id TEXT NOT NULL DEFAULT '',
                watch_expiration INTEGER,
                total_nodes INTEGER NOT NULL DEFAULT 0,
                last_full_sync_at TEXT,
                last_inc_sync_at TEXT,
                remark TEXT NOT NULL DEFAULT '',
                pool_id TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS idx_drives_watch_channel
                ON gd_drives(watch_channel_id);

            CREATE TABLE IF NOT EXISTS gd_nodes (
                id TEXT PRIMARY KEY,
                drive_id TEXT NOT NULL,
                parent_id TEXT NOT NULL,
                name TEXT NOT NULL,
                mime_type TEXT NOT NULL,
                is_dir INTEGER NOT NULL,
                size INTEGER NOT NULL DEFAULT 0,
                md5_checksum TEXT NOT NULL DEFAULT '',
                modified_time INTEGER NOT NULL DEFAULT 0,
                shortcut_target_id TEXT NOT NULL DEFAULT '',
                shortcut_target_mime TEXT NOT NULL DEFAULT '',
                trashed INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_nodes_drive_active_parent_name_dir
                ON gd_nodes(drive_id, parent_id, name, is_dir, id)
                WHERE trashed = 0;
            CREATE INDEX IF NOT EXISTS idx_nodes_drive_active_zero_files
                ON gd_nodes(drive_id, trashed, is_dir, size, shortcut_target_id, id, mime_type)
                WHERE trashed = 0 AND is_dir = 0 AND size = 0 AND shortcut_target_id = '';
            CREATE INDEX IF NOT EXISTS idx_nodes_parent
                ON gd_nodes(parent_id);
            CREATE INDEX IF NOT EXISTS idx_nodes_drive_trashed_dir_name
                ON gd_nodes(drive_id, trashed, is_dir DESC, name ASC);
            CREATE INDEX IF NOT EXISTS idx_nodes_drive_parent_dir_name
                ON gd_nodes(drive_id, parent_id, is_dir DESC, name ASC)
                WHERE trashed = 0;

            CREATE TABLE IF NOT EXISTS sync_tasks (
                id TEXT PRIMARY KEY,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS self_uploads (
                file_id TEXT PRIMARY KEY,
                md5_checksum TEXT NOT NULL,
                uploaded_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_self_uploads_uploaded_at
                ON self_uploads(uploaded_at);

            CREATE TABLE IF NOT EXISTS pending_approvals (
                id TEXT PRIMARY KEY,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS ignored_oversized_meta (
                task_id TEXT NOT NULL,
                item_key TEXT NOT NULL,
                file_size INTEGER NOT NULL DEFAULT 0,
                ignored_at TEXT NOT NULL,
                PRIMARY KEY (task_id, item_key)
            );

            CREATE TABLE IF NOT EXISTS sync_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at TEXT NOT NULL,
                task_id TEXT NOT NULL,
                json TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_sync_history_created
                ON sync_history(created_at);

            CREATE TABLE IF NOT EXISTS media_activity (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at TEXT NOT NULL,
                task_id TEXT NOT NULL,
                task_name TEXT NOT NULL,
                action TEXT NOT NULL,
                media_title TEXT NOT NULL,
                episode_label TEXT NOT NULL DEFAULT '',
                file_name TEXT NOT NULL DEFAULT '',
                rel_path TEXT NOT NULL DEFAULT '',
                file_size INTEGER NOT NULL DEFAULT 0,
                meta_gc_count INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_media_activity_action_id
                ON media_activity(action, id DESC);

            CREATE TABLE IF NOT EXISTS workflows (
                id TEXT PRIMARY KEY,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS workflow_runs (
                id TEXT PRIMARY KEY,
                workflow_id TEXT NOT NULL,
                created_at TEXT NOT NULL,
                json TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_workflow_runs_wf_created
                ON workflow_runs(workflow_id, created_at DESC);
            CREATE INDEX IF NOT EXISTS idx_media_activity_created
                ON media_activity(created_at);

            CREATE TABLE IF NOT EXISTS gd_account_drive_roles (
                account_id TEXT NOT NULL,
                drive_id TEXT NOT NULL,
                role TEXT NOT NULL,
                can_read INTEGER NOT NULL DEFAULT 0,
                can_upload INTEGER NOT NULL DEFAULT 0,
                can_trash_move INTEGER NOT NULL DEFAULT 0,
                error TEXT NOT NULL DEFAULT '',
                checked_at TEXT NOT NULL,
                PRIMARY KEY (account_id, drive_id)
            );
            CREATE INDEX IF NOT EXISTS idx_account_drive_roles_drive
                ON gd_account_drive_roles(drive_id);",
        )?;
        Ok(())
    }

    fn apply_incremental_column_migrations(tx: &Transaction<'_>) -> Result<()> {
        Self::apply_gd_drives_column_migrations(tx, GD_DRIVES_INCREMENTAL_COLUMNS)
    }

    pub(super) fn apply_gd_drives_column_migrations(
        tx: &Transaction<'_>,
        columns: &[(&str, &str)],
    ) -> Result<()> {
        let existing_cols = {
            let mut stmt = tx.prepare("PRAGMA table_info(gd_drives)")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
            rows.collect::<std::result::Result<HashSet<_>, _>>()?
        };
        for (col_name, alter_sql) in columns {
            if !existing_cols.contains(*col_name) {
                tx.execute(alter_sql, [])?;
            }
        }
        Ok(())
    }

    /// Versioned one-time backfill from `sync_history` when `media_activity` is empty, capped at 600 rows.
    fn backfill_media_activity(tx: &Transaction<'_>) -> Result<()> {
        let existing_count: i64 =
            tx.query_row("SELECT COUNT(*) FROM media_activity", [], |r| r.get(0))?;
        if existing_count > 0 {
            return Ok(());
        }

        let rows: Vec<(i64, String, String)> = {
            let mut stmt =
                tx.prepare("SELECT id, created_at, json FROM sync_history ORDER BY id ASC")?;
            let mapped = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            mapped.collect::<std::result::Result<Vec<_>, _>>()?
        };

        struct BackfillRow {
            created_at: String,
            task_id: String,
            task_name: String,
            action: &'static str,
            media_title: String,
            episode_label: String,
            file_name: String,
            rel_path: String,
            meta_gc_count: i64,
        }

        let mut pending: Vec<BackfillRow> = Vec::new();
        for (id, ts, js) in rows {
            let id_str = id.to_string();
            if let Some(st) =
                super::deserialize_json_row::<SyncExecutionStats>("sync_history", &id_str, &js)
            {
                if st.dry_run {
                    continue;
                }
                for act in &st.sample_actions {
                    let (kind, raw_path) = if let Some(rest) = act.strip_prefix("[+STRM] ") {
                        ("added", rest)
                    } else if let Some(rest) = act.strip_prefix("[-STRM] ") {
                        ("deleted", rest)
                    } else if let Some(rest) = act.strip_prefix("[-目录] ") {
                        ("folder_deleted", rest.split(" (-").next().unwrap_or(rest))
                    } else if let Some(rest) = act.strip_prefix("[整目录删除] ") {
                        ("folder_deleted", rest)
                    } else if let Some(rest) = act.strip_prefix("[同名保护] ") {
                        ("spared", rest)
                    } else {
                        continue;
                    };
                    let (title, ep, fname) = parse_media_title_and_episode(raw_path);
                    let meta_gc = if kind == "deleted" {
                        st.meta_deleted_or_gc as i64
                    } else {
                        0
                    };
                    pending.push(BackfillRow {
                        created_at: ts.clone(),
                        task_id: st.task_id.clone(),
                        task_name: st.task_name.clone(),
                        action: kind,
                        media_title: title,
                        episode_label: ep,
                        file_name: fname,
                        rel_path: raw_path.to_string(),
                        meta_gc_count: meta_gc,
                    });
                }
            }
        }
        const MAX_BACKFILL_ROWS: usize = 600;
        if pending.len() > MAX_BACKFILL_ROWS {
            let drop_count = pending.len() - MAX_BACKFILL_ROWS;
            pending.drain(..drop_count);
        }

        let mut insert_stmt = tx.prepare(
            "INSERT INTO media_activity (created_at, task_id, task_name, action, media_title, episode_label, file_name, rel_path, file_size, meta_gc_count)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9)",
        )?;
        for row in pending {
            insert_stmt.execute(params![
                row.created_at,
                row.task_id,
                row.task_name,
                row.action,
                row.media_title,
                row.episode_label,
                row.file_name,
                row.rel_path,
                row.meta_gc_count
            ])?;
        }
        Ok(())
    }

    fn apply_task_delete_events_migration(tx: &Transaction<'_>) -> Result<()> {
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS task_delete_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                task_id TEXT NOT NULL,
                net_deletes INTEGER NOT NULL,
                recorded_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_task_delete_events_task_recorded
                ON task_delete_events(task_id, recorded_at);",
        )?;
        Ok(())
    }

    fn apply_ignored_oversized_meta_migration(tx: &Transaction<'_>) -> Result<()> {
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS ignored_oversized_meta (
                task_id TEXT NOT NULL,
                item_key TEXT NOT NULL,
                file_size INTEGER NOT NULL DEFAULT 0,
                ignored_at TEXT NOT NULL,
                PRIMARY KEY (task_id, item_key)
            );",
        )?;
        Ok(())
    }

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

    pub(super) fn init_gd_nodes_fts5(conn: &mut Connection) -> bool {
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
