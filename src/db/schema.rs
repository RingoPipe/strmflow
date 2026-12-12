use super::Database;
use crate::models::{parse_media_title_and_episode, SyncExecutionStats};
use anyhow::Result;
use rusqlite::{params, Connection};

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
    pub(super) fn migrate_on_conn(conn: &Connection) -> Result<bool> {
        Self::apply_base_schema_ddl(conn)?;
        conn.execute("DROP INDEX IF EXISTS idx_nodes_drive_parent_name", [])?;
        Self::apply_incremental_column_migrations(conn);
        Self::backfill_media_activity_if_empty(conn)?;
        let fts5_trigram_enabled = Self::init_gd_nodes_fts5(conn);
        Ok(fts5_trigram_enabled)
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

    fn apply_incremental_column_migrations(conn: &Connection) {
        let _ = conn.execute(
            "ALTER TABLE gd_drives ADD COLUMN remark TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE gd_drives ADD COLUMN pool_id TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE gd_drives ADD COLUMN pull_concurrency_mode TEXT NOT NULL DEFAULT 'auto'",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE gd_drives ADD COLUMN pull_concurrency INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE gd_drives ADD COLUMN pull_calibrated_at TEXT",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE gd_drives ADD COLUMN watch_account_id TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE gd_drives ADD COLUMN pull_stream_cap INTEGER NOT NULL DEFAULT 0",
            [],
        );
    }

    /// One-time lightweight backfill from existing `sync_history` if `media_activity` is empty.
    fn backfill_media_activity_if_empty(conn: &Connection) -> Result<()> {
        let ma_cnt: i64 = conn
            .query_row("SELECT COUNT(*) FROM media_activity", [], |r| r.get(0))
            .unwrap_or(0);
        if ma_cnt != 0 {
            return Ok(());
        }
        let mut stmt =
            conn.prepare("SELECT created_at, json FROM sync_history ORDER BY id ASC LIMIT 200")?;
        let rows: Vec<(String, String)> = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .filter_map(|r| r.ok())
            .collect();
        drop(stmt);
        for (ts, js) in rows {
            if let Ok(st) = serde_json::from_str::<SyncExecutionStats>(&js) {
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
                    let _ = conn.execute(
                        "INSERT INTO media_activity (created_at, task_id, task_name, action, media_title, episode_label, file_name, rel_path, file_size, meta_gc_count)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9)",
                        params![
                            ts,
                            st.task_id,
                            st.task_name,
                            kind,
                            title,
                            ep,
                            fname,
                            raw_path,
                            if kind == "deleted" { st.meta_deleted_or_gc as i64 } else { 0 }
                        ],
                    );
                }
            }
        }
        Ok(())
    }

    pub(super) fn init_gd_nodes_fts5(conn: &Connection) -> bool {
        let fts_existed: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'gd_nodes_fts')",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            != 0;

        let setup_res = conn
            .execute_batch(
                "CREATE VIRTUAL TABLE IF NOT EXISTS gd_nodes_fts USING fts5(
                    name,
                    content='gd_nodes',
                    content_rowid='rowid',
                    tokenize='trigram'
                );",
            )
            .and_then(|_| conn.execute_batch(GD_NODES_FTS5_TRIGGERS_SQL));

        if let Err(err) = setup_res {
            tracing::warn!(
                "SQLite FTS5 trigram index unavailable; falling back to covering-index LIKE search: {}",
                err
            );
            return false;
        }

        // Backfill once if gd_nodes already has rows and the FTS5 index is empty.
        let has_nodes: bool = conn
            .query_row("SELECT EXISTS(SELECT 1 FROM gd_nodes LIMIT 1)", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap_or(0)
            != 0;
        let fts_has_docs: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM gd_nodes_fts_docsize LIMIT 1)",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            != 0;

        if has_nodes && (!fts_existed || !fts_has_docs) {
            if let Err(err) = conn.execute(
                "INSERT INTO gd_nodes_fts(gd_nodes_fts) VALUES('rebuild')",
                [],
            ) {
                tracing::warn!(
                    "Failed to backfill gd_nodes_fts trigram index; falling back to LIKE search: {}",
                    err
                );
                return false;
            }
        }
        true
    }
}
