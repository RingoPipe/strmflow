use crate::db::Database;
use anyhow::Result;
use rusqlite::{Connection, Transaction};

impl Database {
    pub(super) fn apply_base_schema_ddl(conn: &Connection) -> Result<()> {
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
                pool_id TEXT NOT NULL DEFAULT '',
                provider_type TEXT NOT NULL DEFAULT 'google_drive',
                provider_config_json TEXT NOT NULL DEFAULT '{}'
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

            CREATE TABLE IF NOT EXISTS cross_drive_move_stash (
                id TEXT PRIMARY KEY,
                src_drive_id TEXT NOT NULL,
                src_task_id TEXT NOT NULL,
                file_id TEXT NOT NULL,
                is_dir INTEGER NOT NULL DEFAULT 0,
                item_name TEXT NOT NULL DEFAULT '',
                src_rel_path TEXT NOT NULL DEFAULT '',
                src_local_path TEXT NOT NULL DEFAULT '',
                stash_dir_path TEXT NOT NULL DEFAULT '',
                fingerprint_json TEXT NOT NULL DEFAULT '[]',
                meta_count INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                expires_at INTEGER NOT NULL,
                claimed_by_drive_id TEXT NOT NULL DEFAULT '',
                claimed_at INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_move_stash_file_claimed
                ON cross_drive_move_stash(file_id, claimed_at);
            CREATE INDEX IF NOT EXISTS idx_move_stash_src_drive_rel
                ON cross_drive_move_stash(src_drive_id, src_rel_path);
            CREATE INDEX IF NOT EXISTS idx_move_stash_expires_claimed
                ON cross_drive_move_stash(expires_at, claimed_at);

            CREATE TABLE IF NOT EXISTS media_meta_cache (
                cache_key TEXT PRIMARY KEY,
                provider TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                fetched_at INTEGER NOT NULL,
                expires_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_media_meta_cache_expires
                ON media_meta_cache(expires_at);

            CREATE TABLE IF NOT EXISTS media_series_overrides (
                series_key TEXT PRIMARY KEY,
                tmdb_id INTEGER,
                bangumi_id INTEGER,
                grouping_mode TEXT NOT NULL DEFAULT 'auto',
                episode_group_id TEXT NOT NULL DEFAULT '',
                episode_group_name TEXT NOT NULL DEFAULT '',
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS media_migration_rules (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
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

    pub(super) fn apply_task_delete_events_migration(tx: &Transaction<'_>) -> Result<()> {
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

    pub(super) fn apply_ignored_oversized_meta_migration(tx: &Transaction<'_>) -> Result<()> {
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

    pub(super) fn apply_cross_drive_move_stash_migration(tx: &Transaction<'_>) -> Result<()> {
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS cross_drive_move_stash (
                id TEXT PRIMARY KEY,
                src_drive_id TEXT NOT NULL,
                src_task_id TEXT NOT NULL,
                file_id TEXT NOT NULL,
                is_dir INTEGER NOT NULL DEFAULT 0,
                item_name TEXT NOT NULL DEFAULT '',
                src_rel_path TEXT NOT NULL DEFAULT '',
                src_local_path TEXT NOT NULL DEFAULT '',
                stash_dir_path TEXT NOT NULL DEFAULT '',
                fingerprint_json TEXT NOT NULL DEFAULT '[]',
                meta_count INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                expires_at INTEGER NOT NULL,
                claimed_by_drive_id TEXT NOT NULL DEFAULT '',
                claimed_at INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_move_stash_file_claimed
                ON cross_drive_move_stash(file_id, claimed_at);
            CREATE INDEX IF NOT EXISTS idx_move_stash_src_drive_rel
                ON cross_drive_move_stash(src_drive_id, src_rel_path);
            CREATE INDEX IF NOT EXISTS idx_move_stash_expires_claimed
                ON cross_drive_move_stash(expires_at, claimed_at);",
        )?;
        Ok(())
    }

    pub(super) fn apply_media_catalog_v7_migration(tx: &Transaction<'_>) -> Result<()> {
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS media_meta_cache (
                cache_key TEXT PRIMARY KEY,
                provider TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                fetched_at INTEGER NOT NULL,
                expires_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_media_meta_cache_expires
                ON media_meta_cache(expires_at);

            CREATE TABLE IF NOT EXISTS media_series_overrides (
                series_key TEXT PRIMARY KEY,
                tmdb_id INTEGER,
                bangumi_id INTEGER,
                grouping_mode TEXT NOT NULL DEFAULT 'auto',
                episode_group_id TEXT NOT NULL DEFAULT '',
                episode_group_name TEXT NOT NULL DEFAULT '',
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS media_migration_rules (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
                json TEXT NOT NULL
            );",
        )?;
        Ok(())
    }
}
