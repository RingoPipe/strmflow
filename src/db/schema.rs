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
            CREATE INDEX IF NOT EXISTS idx_nodes_drive_parent_name
                ON gd_nodes(drive_id, parent_id, name);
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
        // One-time lightweight backfill from existing sync_history if media_activity is empty
        let ma_cnt: i64 = conn
            .query_row("SELECT COUNT(*) FROM media_activity", [], |r| r.get(0))
            .unwrap_or(0);
        if ma_cnt == 0 {
            let mut stmt = conn
                .prepare("SELECT created_at, json FROM sync_history ORDER BY id ASC LIMIT 200")?;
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
        }
        let fts5_trigram_enabled = Self::init_gd_nodes_fts5(conn);
        Ok(fts5_trigram_enabled)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_helpers::*;
    use tempfile::TempDir;

    #[test]
    fn test_fts5_bulk_rebuild_thresholds() {
        // replace_drive_tree: requires existing + incoming >= 256 and total_after <= changed * 3
        assert!(!should_use_bulk_fts5_rebuild_for_replace(0, 255, 0));
        assert!(should_use_bulk_fts5_rebuild_for_replace(0, 256, 0));
        assert!(should_use_bulk_fts5_rebuild_for_replace(128, 128, 128));
        // Multi-drive: small drive (260 incoming, 0 existing) inside large library (1200 existing)
        // total_after = 1200 + 260 + 1 = 1461 > 260 * 3 = 780 -> stay on active triggers
        assert!(!should_use_bulk_fts5_rebuild_for_replace(0, 260, 1200));
        // Multi-drive: dominant drive (1000 incoming, 0 existing) alongside 500 other nodes
        // total_after = 500 + 1000 + 1 = 1501 <= 1000 * 3 = 3000 -> use bulk rebuild
        assert!(should_use_bulk_fts5_rebuild_for_replace(0, 1000, 500));

        // delete_drive: requires existing >= 256 and remaining * 2 <= existing
        assert!(!should_use_bulk_fts5_rebuild_for_delete(255, 255));
        assert!(should_use_bulk_fts5_rebuild_for_delete(256, 256));
        // Multi-drive: deleting 260 nodes when 1200 remain -> 1200 * 2 > 260 -> stay on triggers
        assert!(!should_use_bulk_fts5_rebuild_for_delete(260, 1460));
        // Multi-drive: deleting 1000 nodes when 500 remain -> 500 * 2 <= 1000 -> use bulk rebuild
        assert!(should_use_bulk_fts5_rebuild_for_delete(1000, 1500));
        assert!(!should_use_bulk_fts5_rebuild_for_delete(1000, 1501));
    }

    #[test]
    fn test_fts5_bulk_rebuild_replace_and_delete_single_and_multi_drive() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("fts5_bulk_rebuild.db"))
            .unwrap()
            .blocking();
        assert!(db.inner.fts5_trigram_enabled);

        // 1. Single-drive bulk replace (>= 256 rows -> bulk rebuild path)
        let drv_single = sample_drive("drv_single", "SingleDrive");
        db.upsert_drive(&drv_single).unwrap();
        let single_nodes_v1 = make_bulk_nodes("drv_single", "Alpha", 300);
        db.replace_drive_tree(&drv_single, &single_nodes_v1)
            .unwrap();
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);
        assert_eq!(
            db.search_drive_nodes("drv_single", "AlphaEpisode_0299", "all", 10)
                .unwrap()
                .len(),
            1
        );

        // Replace again with new names (existing=301, incoming=300 -> bulk rebuild path)
        let single_nodes_v2 = make_bulk_nodes("drv_single", "Bravo", 300);
        db.replace_drive_tree(&drv_single, &single_nodes_v2)
            .unwrap();
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);
        assert!(db
            .search_drive_nodes("drv_single", "AlphaEpisode_0299", "all", 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            db.search_drive_nodes("drv_single", "BravoEpisode_0150", "all", 10)
                .unwrap()
                .len(),
            1
        );

        // Incremental mutation after bulk rebuild confirms recreated triggers are active.
        db.upsert_node(&sample_node(
            "drv_single_inc",
            "drv_single",
            "drv_single_dir",
            "CharlieIncremental.mkv",
            false,
        ))
        .unwrap();
        assert_eq!(
            db.search_drive_nodes("drv_single", "CharlieIncremental", "all", 10)
                .unwrap()
                .len(),
            1
        );
        assert_fts5_integrity(&db);

        // Single-drive bulk delete (>= 256 rows, remaining=0 -> bulk rebuild path)
        db.delete_drive("drv_single").unwrap();
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);
        assert!(db
            .search_drive_nodes("drv_single", "BravoEpisode", "all", 10)
            .unwrap()
            .is_empty());

        // 2. Multi-drive fixture: large drive + small drive
        let drv_big = sample_drive("drv_big", "BigDrive");
        let drv_small = sample_drive("drv_small", "SmallDrive");
        db.upsert_drive(&drv_big).unwrap();
        db.upsert_drive(&drv_small).unwrap();

        let big_nodes = make_bulk_nodes("drv_big", "BigShow", 1200);
        db.replace_drive_tree(&drv_big, &big_nodes).unwrap();
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);

        // Small drive (>= 256 rows, but total_after=1462 > 260*3=780 -> keeps active triggers)
        let small_nodes = make_bulk_nodes("drv_small", "SmallShow", 260);
        db.replace_drive_tree(&drv_small, &small_nodes).unwrap();
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);
        assert_eq!(
            db.search_drive_nodes("drv_small", "SmallShowEpisode_0259", "all", 10)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            db.search_drive_nodes("drv_big", "BigShowEpisode_1199", "all", 10)
                .unwrap()
                .len(),
            1
        );

        // Deleting small drive while big drive remains (remaining*2 > existing -> active triggers)
        db.delete_drive("drv_small").unwrap();
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);
        assert!(db
            .search_drive_nodes("drv_small", "SmallShowEpisode", "all", 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            db.search_drive_nodes("drv_big", "BigShowEpisode_0500", "all", 10)
                .unwrap()
                .len(),
            1
        );

        // Re-add small drive, then delete big drive (remaining=261, existing=1201, 522 <= 1201 -> bulk rebuild)
        db.upsert_drive(&drv_small).unwrap();
        db.replace_drive_tree(&drv_small, &small_nodes).unwrap();
        db.delete_drive("drv_big").unwrap();
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);
        assert!(db
            .search_drive_nodes("drv_big", "BigShowEpisode", "all", 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            db.search_drive_nodes("drv_small", "SmallShowEpisode_0100", "all", 10)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn test_fts5_bulk_rebuild_rollback_restores_triggers_and_integrity() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("fts5_bulk_rollback.db"))
            .unwrap()
            .blocking();
        assert!(db.inner.fts5_trigram_enabled);

        let drive = sample_drive("drv_rb", "RollbackDrive");
        db.upsert_drive(&drive).unwrap();
        let initial_nodes = make_bulk_nodes("drv_rb", "Stable", 300);
        db.replace_drive_tree(&drive, &initial_nodes).unwrap();
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);

        // 1. Force replace_drive_tree to fail AFTER DROP_GD_NODES_FTS5_TRIGGERS_SQL has run.
        {
            let conn = db.inner.writer.lock();
            conn.execute_batch(
                "CREATE TRIGGER test_abort_bulk_replace BEFORE INSERT ON gd_nodes
                 WHEN new.id = 'boom_replace_node' BEGIN
                     SELECT RAISE(ABORT, 'injected replace_drive_tree failure');
                 END;",
            )
            .unwrap();
        }
        let mut failing_nodes = make_bulk_nodes("drv_rb", "Broken", 300);
        failing_nodes.push(sample_node(
            "boom_replace_node",
            "drv_rb",
            "drv_rb_dir",
            "BoomNode.mkv",
            false,
        ));
        let replace_err = db.replace_drive_tree(&drive, &failing_nodes);
        assert!(
            replace_err.is_err(),
            "replace_drive_tree must fail when injected trigger aborts"
        );
        {
            let conn = db.inner.writer.lock();
            conn.execute_batch("DROP TRIGGER IF EXISTS test_abort_bulk_replace;")
                .unwrap();
        }
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);
        assert_eq!(
            db.search_drive_nodes("drv_rb", "StableEpisode_0100", "all", 10)
                .unwrap()
                .len(),
            1
        );
        assert!(db
            .search_drive_nodes("drv_rb", "BrokenEpisode", "all", 10)
            .unwrap()
            .is_empty());

        // 2. Force delete_drive to fail AFTER DROP_GD_NODES_FTS5_TRIGGERS_SQL has run.
        {
            let conn = db.inner.writer.lock();
            conn.execute_batch(
                "CREATE TRIGGER test_abort_bulk_delete BEFORE DELETE ON gd_drives
                 WHEN old.drive_id = 'drv_rb' BEGIN
                     SELECT RAISE(ABORT, 'injected delete_drive failure');
                 END;",
            )
            .unwrap();
        }
        let delete_err = db.delete_drive("drv_rb");
        assert!(
            delete_err.is_err(),
            "delete_drive must fail when injected trigger aborts"
        );
        {
            let conn = db.inner.writer.lock();
            conn.execute_batch("DROP TRIGGER IF EXISTS test_abort_bulk_delete;")
                .unwrap();
        }
        assert_fts5_triggers_present(&db);
        assert_fts5_integrity(&db);
        assert_eq!(
            db.search_drive_nodes("drv_rb", "StableEpisode_0250", "all", 10)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn test_fts5_triggers_consistency_across_mutations_and_backfill() {
        let tmp = TempDir::new().unwrap();
        let db_path = tmp.path().join("fts5_triggers.db");

        // 1. Simulate pre-existing DB without gd_nodes_fts to test one-time backfill on open.
        {
            let raw = Connection::open(&db_path).unwrap();
            raw.execute_batch(
                "CREATE TABLE gd_nodes (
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
                INSERT INTO gd_nodes VALUES
                    ('drv1', 'drv1', '', 'LegacyDrive', 'application/vnd.google-apps.folder', 1, 0, '', 0, '', '', 0),
                    ('legacy1', 'drv1', 'drv1', 'LegacyEpisode01.mkv', 'video/x-matroska', 0, 1024, '', 0, '', '', 0);",
            )
            .unwrap();
        }

        let db = Database::open(&db_path).unwrap().blocking();
        assert!(db.inner.fts5_trigram_enabled);
        let backfilled = db
            .search_drive_nodes("drv1", "LegacyEpisode", "all", 10)
            .unwrap();
        assert_eq!(backfilled.len(), 1);
        assert_eq!(backfilled[0].0.id, "legacy1");
        assert_fts5_integrity(&db);

        // Reopen DB to verify backfill is idempotent and doesn't corrupt FTS5.
        drop(db);
        let db = Database::open(&db_path).unwrap().blocking();
        let drive = sample_drive("drv1", "LegacyDrive");
        db.upsert_drive(&drive).unwrap();
        assert_fts5_integrity(&db);

        // 2. replace_drive_tree
        db.replace_drive_tree(
            &drive,
            &[
                sample_node("dir_a", "drv1", "drv1", "SeasonOne", true),
                sample_node("f1", "drv1", "dir_a", "AlphaEpisode.mkv", false),
                sample_node("f2", "drv1", "dir_a", "BetaEpisode.mkv", false),
            ],
        )
        .unwrap();
        assert!(db
            .search_drive_nodes("drv1", "LegacyEpisode", "all", 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            db.search_drive_nodes("drv1", "AlphaEpisode", "all", 10)
                .unwrap()
                .len(),
            1
        );
        assert_fts5_integrity(&db);

        // 3. upsert_node (insert new + replace existing with renamed title)
        db.upsert_node(&sample_node(
            "f3",
            "drv1",
            "dir_a",
            "GammaEpisode.mkv",
            false,
        ))
        .unwrap();
        assert_eq!(
            db.search_drive_nodes("drv1", "GammaEpisode", "all", 10)
                .unwrap()
                .len(),
            1
        );
        assert_fts5_integrity(&db);

        db.upsert_node(&sample_node(
            "f3",
            "drv1",
            "dir_a",
            "DeltaEpisode.mkv",
            false,
        ))
        .unwrap();
        assert!(db
            .search_drive_nodes("drv1", "GammaEpisode", "all", 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            db.search_drive_nodes("drv1", "DeltaEpisode", "all", 10)
                .unwrap()
                .len(),
            1
        );
        assert_fts5_integrity(&db);

        // 4. update_node_name
        db.update_node_name("f1", "RenamedAlpha.mkv").unwrap();
        assert!(db
            .search_drive_nodes("drv1", "AlphaEpisode", "all", 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            db.search_drive_nodes("drv1", "RenamedAlpha", "all", 10)
                .unwrap()
                .len(),
            1
        );
        assert_fts5_integrity(&db);

        // 5. delete_single_node
        db.delete_single_node("f2").unwrap();
        assert!(db
            .search_drive_nodes("drv1", "BetaEpisode", "all", 10)
            .unwrap()
            .is_empty());
        assert_fts5_integrity(&db);

        // 6. delete_node_subtree
        db.upsert_node(&sample_node("dir_sub", "drv1", "drv1", "SubFolder", true))
            .unwrap();
        db.upsert_node(&sample_node(
            "f_sub",
            "drv1",
            "dir_sub",
            "SubtreeEpisode.mkv",
            false,
        ))
        .unwrap();
        assert_eq!(
            db.search_drive_nodes("drv1", "SubtreeEpisode", "all", 10)
                .unwrap()
                .len(),
            1
        );
        db.delete_node_subtree("dir_sub").unwrap();
        assert!(db
            .search_drive_nodes("drv1", "SubtreeEpisode", "all", 10)
            .unwrap()
            .is_empty());
        assert_fts5_integrity(&db);

        // 7. commit_incremental_batch (upserts + subtree delete + single delete in one tx)
        db.upsert_node(&sample_node("dir_del", "drv1", "drv1", "DropMe", true))
            .unwrap();
        db.upsert_node(&sample_node(
            "f_del_sub",
            "drv1",
            "dir_del",
            "BatchDropSub.mkv",
            false,
        ))
        .unwrap();
        db.commit_incremental_batch(
            "drv1",
            &[
                sample_node(
                    "f_inc_new",
                    "drv1",
                    "dir_a",
                    "IncrementalEpisode.mkv",
                    false,
                ),
                sample_node("f3", "drv1", "dir_a", "EpsilonEpisode.mkv", false),
            ],
            &["dir_del".to_string()],
            &["f1".to_string()],
            Some("tok2"),
        )
        .unwrap();
        assert_eq!(
            db.search_drive_nodes("drv1", "IncrementalEpisode", "all", 10)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            db.search_drive_nodes("drv1", "EpsilonEpisode", "all", 10)
                .unwrap()
                .len(),
            1
        );
        assert!(db
            .search_drive_nodes("drv1", "DeltaEpisode", "all", 10)
            .unwrap()
            .is_empty());
        assert!(db
            .search_drive_nodes("drv1", "RenamedAlpha", "all", 10)
            .unwrap()
            .is_empty());
        assert!(db
            .search_drive_nodes("drv1", "BatchDropSub", "all", 10)
            .unwrap()
            .is_empty());
        assert_fts5_integrity(&db);
    }
}
