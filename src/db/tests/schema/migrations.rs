use super::{
    gd_drives_columns, read_user_version, sqlite_object_exists, LEGACY_GD_NODES_TABLE_SQL,
};
use crate::db::schema::*;
use crate::db::*;
use tempfile::TempDir;

#[test]
fn test_redundant_drive_parent_name_index_dropped_on_fresh_and_upgraded_dbs() {
    let tmp = TempDir::new().unwrap();

    let has_index = |db: &BlockingWriteDb, name: &str| -> bool {
        let conn = db.inner.writer.lock();
        sqlite_object_exists(&conn, "index", name)
    };

    // Fresh database must omit idx_nodes_drive_parent_name and create idx_self_uploads_uploaded_at.
    let fresh_db = Database::open(&tmp.path().join("fresh_indexes.db"))
        .unwrap()
        .blocking();
    assert!(
        !has_index(&fresh_db, "idx_nodes_drive_parent_name"),
        "fresh database must not create redundant idx_nodes_drive_parent_name"
    );
    assert!(
        has_index(&fresh_db, "idx_nodes_drive_active_parent_name_dir"),
        "active partial index must remain present"
    );
    assert!(
        has_index(&fresh_db, "idx_self_uploads_uploaded_at"),
        "self_uploads uploaded_at index must be created"
    );

    // Upgraded database that previously had idx_nodes_drive_parent_name must drop it on open.
    let upgraded_path = tmp.path().join("upgraded_indexes.db");
    {
        let raw = Connection::open(&upgraded_path).unwrap();
        raw.execute_batch(LEGACY_GD_NODES_TABLE_SQL).unwrap();
        raw.execute_batch(
            "CREATE INDEX idx_nodes_drive_parent_name ON gd_nodes(drive_id, parent_id, name);",
        )
        .unwrap();
    }

    let upgraded_db = Database::open(&upgraded_path).unwrap().blocking();
    assert!(
        !has_index(&upgraded_db, "idx_nodes_drive_parent_name"),
        "startup migration must drop legacy idx_nodes_drive_parent_name"
    );
    assert!(
        has_index(&upgraded_db, "idx_self_uploads_uploaded_at"),
        "startup migration must ensure idx_self_uploads_uploaded_at exists"
    );
}

#[test]
fn test_fresh_and_legacy_databases_converge_to_schema_version_and_backfill_full_history() {
    let tmp = TempDir::new().unwrap();

    let expected_tables = [
        "app_kv",
        "gd_accounts",
        "gd_account_pools",
        "gd_drives",
        "gd_nodes",
        "sync_tasks",
        "self_uploads",
        "pending_approvals",
        "sync_history",
        "media_activity",
        "workflows",
        "workflow_runs",
        "gd_account_drive_roles",
        "task_delete_events",
        "ignored_oversized_meta",
        "cross_drive_move_stash",
        "media_meta_cache",
        "media_series_overrides",
        "media_migration_rules",
    ];
    let expected_drive_cols = [
        "remark",
        "pool_id",
        "pull_concurrency_mode",
        "pull_concurrency",
        "pull_calibrated_at",
        "watch_account_id",
        "pull_stream_cap",
        "provider_type",
        "provider_config_json",
    ];

    // Fresh database must converge to SCHEMA_VERSION with all expected tables and columns.
    let fresh_path = tmp.path().join("fresh_versioned.db");
    let fresh_db = Database::open(&fresh_path).unwrap().blocking();
    {
        let conn = fresh_db.inner.writer.lock();
        assert_eq!(read_user_version(&conn), SCHEMA_VERSION);
        let cols = gd_drives_columns(&conn);
        for col in expected_drive_cols {
            assert!(cols.contains(col), "fresh gd_drives missing column {}", col);
        }
        for table in expected_tables {
            assert!(
                sqlite_object_exists(&conn, "table", table),
                "fresh database missing table {}",
                table
            );
        }
    }

    // Pre-migration unversioned database with legacy gd_drives schema, >200 sync_history rows,
    // and empty media_activity must upgrade cleanly and backfill beyond the old 200-row cap.
    let legacy_path = tmp.path().join("legacy_unversioned.db");
    {
        let raw = Connection::open(&legacy_path).unwrap();
        raw.execute_batch(
            "CREATE TABLE gd_drives (
                drive_id TEXT PRIMARY KEY,
                account_id TEXT NOT NULL,
                drive_name TEXT NOT NULL,
                is_team_drive INTEGER NOT NULL DEFAULT 1,
                start_page_token TEXT NOT NULL DEFAULT '',
                watch_channel_id TEXT NOT NULL DEFAULT '',
                watch_resource_id TEXT NOT NULL DEFAULT '',
                watch_expiration INTEGER,
                total_nodes INTEGER NOT NULL DEFAULT 0,
                last_full_sync_at TEXT,
                last_inc_sync_at TEXT
            );
            INSERT INTO gd_drives (drive_id, account_id, drive_name)
                VALUES ('legacy_drv', 'acc1', 'LegacyDrive');
            CREATE TABLE sync_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at TEXT NOT NULL,
                task_id TEXT NOT NULL,
                json TEXT NOT NULL
            );
            CREATE TABLE media_activity (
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
            );",
        )
        .unwrap();

        let mut stmt = raw
            .prepare("INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)")
            .unwrap();
        for idx in 1..=225usize {
            let stats = SyncExecutionStats {
                task_id: format!("task_{}", idx),
                task_name: "BackfillTask".to_string(),
                mode: "incremental".to_string(),
                sample_actions: vec![format!("[+STRM] /Shows/Series{:03}/S01E01.mkv", idx)],
                ..Default::default()
            };
            stmt.execute(rusqlite::params![
                "2026-06-01T00:00:00Z",
                stats.task_id,
                serde_json::to_string(&stats).unwrap()
            ])
            .unwrap();
        }
        assert_eq!(read_user_version(&raw), 0);
    }

    let upgraded = Database::open(&legacy_path).unwrap().blocking();
    {
        let conn = upgraded.inner.writer.lock();
        assert_eq!(read_user_version(&conn), SCHEMA_VERSION);
        let cols = gd_drives_columns(&conn);
        for col in expected_drive_cols {
            assert!(
                cols.contains(col),
                "upgraded gd_drives missing column {}",
                col
            );
        }
        let ma_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM media_activity", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            ma_count, 225,
            "all 225 sync_history rows beyond the old 200-row cap must be backfilled into empty media_activity"
        );
        let tail_exists: i64 = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM media_activity WHERE task_id = 'task_225')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tail_exists, 1);
    }
    let preserved = upgraded.get_drive("legacy_drv").unwrap().unwrap();
    assert_eq!(preserved.drive_name, "LegacyDrive");

    // Reopening at SCHEMA_VERSION must not re-run media_activity backfill.
    drop(upgraded);
    let reopened = Database::open(&legacy_path).unwrap().blocking();
    {
        let conn = reopened.inner.writer.lock();
        assert_eq!(read_user_version(&conn), SCHEMA_VERSION);
        let ma_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM media_activity", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ma_count, 225);
    }

    // Existing unversioned databases that already have live media_activity rows must skip
    // backfill so older zero-size sync_history rows do not duplicate or evict recent rows.
    let populated_path = tmp.path().join("legacy_populated_media_activity.db");
    {
        let raw = Connection::open(&populated_path).unwrap();
        raw.execute_batch(
            "CREATE TABLE sync_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at TEXT NOT NULL,
                task_id TEXT NOT NULL,
                json TEXT NOT NULL
            );
            CREATE TABLE media_activity (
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
            INSERT INTO media_activity (created_at, task_id, task_name, action, media_title, file_size)
                VALUES ('2026-07-01T00:00:00Z', 'live', 'LiveTask', 'added', 'ExistingShow', 4096);",
        )
        .unwrap();
        let stats = SyncExecutionStats {
            task_id: "older_hist".to_string(),
            task_name: "BackfillTask".to_string(),
            mode: "incremental".to_string(),
            sample_actions: vec!["[+STRM] /Shows/OlderShow/S01E01.mkv".to_string()],
            ..Default::default()
        };
        raw.execute(
            "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)",
            rusqlite::params![
                "2026-06-01T00:00:00Z",
                stats.task_id,
                serde_json::to_string(&stats).unwrap()
            ],
        )
        .unwrap();
    }
    let populated = Database::open(&populated_path).unwrap().blocking();
    {
        let conn = populated.inner.writer.lock();
        assert_eq!(read_user_version(&conn), SCHEMA_VERSION);
        let ma_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM media_activity", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            ma_count, 1,
            "populated media_activity table must skip historical backfill during migration"
        );
    }
}

#[test]
fn test_v3_database_upgrades_to_v4_with_task_delete_events_table_and_index() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("upgrade_v3_to_v4.db");
    {
        let db = Database::open(&db_path).unwrap().blocking();
        let conn = db.inner.writer.lock();
        conn.execute_batch(
            "DROP TABLE IF EXISTS task_delete_events;
             PRAGMA user_version = 3;",
        )
        .unwrap();
        assert_eq!(read_user_version(&conn), 3);
    }

    let upgraded = Database::open(&db_path).unwrap().blocking();
    let conn = upgraded.inner.writer.lock();
    assert_eq!(read_user_version(&conn), SCHEMA_VERSION);
    assert!(sqlite_object_exists(&conn, "table", "task_delete_events"));
    assert!(sqlite_object_exists(
        &conn,
        "index",
        "idx_task_delete_events_task_recorded"
    ));
}

#[test]
fn test_v4_database_upgrades_to_v5_with_ignored_oversized_meta_table() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("upgrade_v4_to_v5.db");
    {
        let db = Database::open(&db_path).unwrap().blocking();
        let conn = db.inner.writer.lock();
        conn.execute_batch(
            "DROP TABLE IF EXISTS ignored_oversized_meta;
             PRAGMA user_version = 4;",
        )
        .unwrap();
        assert_eq!(read_user_version(&conn), 4);
    }

    let upgraded = Database::open(&db_path).unwrap().blocking();
    {
        let conn = upgraded.inner.writer.lock();
        assert_eq!(read_user_version(&conn), SCHEMA_VERSION);
        assert!(sqlite_object_exists(
            &conn,
            "table",
            "ignored_oversized_meta"
        ));
    }

    upgraded
        .record_ignored_oversized_meta("task-v4", &[("poster.jpg".to_string(), 256 * 1024 * 1024)])
        .unwrap();
    let ignored = upgraded.list_ignored_oversized_meta("task-v4").unwrap();
    assert_eq!(ignored.get("poster.jpg"), Some(&(256 * 1024 * 1024)));
}

#[test]
fn test_run_migrations_rejects_newer_schema_version_without_mutation() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("future_schema.db");

    {
        let db = Database::open(&db_path).unwrap().blocking();
        let conn = db.inner.writer.lock();
        conn.execute_batch("PRAGMA user_version = 99;").unwrap();
        assert_eq!(read_user_version(&conn), 99);
    }

    let err = match Database::open(&db_path) {
        Ok(_) => panic!("opening a database with user_version=99 must fail"),
        Err(err) => err,
    };
    let msg = err.to_string();
    assert!(
        msg.contains("99") && msg.contains(&SCHEMA_VERSION.to_string()),
        "error message must include both database and supported schema versions: {}",
        msg
    );

    let conn = Connection::open(&db_path).unwrap();
    assert_eq!(
        read_user_version(&conn),
        99,
        "rejected database user_version must remain untouched"
    );
}

#[test]
fn test_v7_database_upgrades_to_v8_preserving_google_drive_rows_with_provider_defaults() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("upgrade_v7_to_v8.db");

    {
        let db = Database::open(&db_path).unwrap().blocking();
        let conn = db.inner.writer.lock();
        conn.execute_batch(
            "DROP TABLE gd_drives;
            CREATE TABLE gd_drives (
                drive_id TEXT PRIMARY KEY,
                account_id TEXT NOT NULL,
                watch_account_id TEXT NOT NULL DEFAULT '',
                pool_id TEXT NOT NULL DEFAULT '',
                pull_concurrency_mode TEXT NOT NULL DEFAULT 'auto',
                pull_concurrency INTEGER NOT NULL DEFAULT 0,
                pull_stream_cap INTEGER NOT NULL DEFAULT 0,
                pull_calibrated_at INTEGER,
                drive_name TEXT NOT NULL,
                remark TEXT NOT NULL DEFAULT '',
                is_team_drive INTEGER NOT NULL DEFAULT 1,
                start_page_token TEXT NOT NULL DEFAULT '',
                watch_channel_id TEXT NOT NULL DEFAULT '',
                watch_resource_id TEXT NOT NULL DEFAULT '',
                watch_expiration INTEGER,
                total_nodes INTEGER NOT NULL DEFAULT 0,
                last_full_sync_at INTEGER,
                last_inc_sync_at INTEGER
            );
            INSERT INTO gd_drives (drive_id, account_id, drive_name, total_nodes, start_page_token)
            VALUES ('gd-legacy-1', 'acc-1', 'LegacyGD', 42, 'tok-42');
            PRAGMA user_version = 7;",
        )
        .unwrap();
        assert_eq!(read_user_version(&conn), 7);
    }

    let upgraded = Database::open(&db_path).unwrap().blocking();
    {
        let conn = upgraded.inner.writer.lock();
        assert_eq!(read_user_version(&conn), SCHEMA_VERSION);
        let cols = gd_drives_columns(&conn);
        assert!(cols.contains("provider_type"));
        assert!(cols.contains("provider_config_json"));
    }

    let drive = upgraded
        .get_drive("gd-legacy-1")
        .unwrap()
        .expect("legacy drive must be preserved");
    assert_eq!(drive.drive_name, "LegacyGD");
    assert_eq!(drive.account_id, "acc-1");
    assert_eq!(drive.total_nodes, 42);
    assert_eq!(drive.start_page_token, "tok-42");
    assert_eq!(
        drive.provider_type,
        crate::models::CloudProviderType::GoogleDrive
    );
    assert_eq!(drive.provider_config_json, "{}");
}

#[test]
fn test_backfill_media_activity_prefixes_skips_and_600_row_cap() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("backfill_edges.db");

    {
        let db = Database::open(&db_path).unwrap().blocking();
        let conn = db.inner.writer.lock();

        // Seed history with dry_run, corrupt JSON, unknown prefix, all 5 valid prefixes, and >600 rows.
        let dry_run_stats = SyncExecutionStats {
            task_id: "t-dry".into(),
            task_name: "DryRun".into(),
            dry_run: true,
            sample_actions: vec!["[+STRM] /Shows/Dry/S01E01.strm".into()],
            ..Default::default()
        };
        conn.execute(
            "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)",
            rusqlite::params![
                "2026-01-01T00:00:00Z",
                "t-dry",
                serde_json::to_string(&dry_run_stats).unwrap()
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)",
            rusqlite::params!["2026-01-01T00:00:01Z", "t-bad", "{not-valid-json"],
        )
        .unwrap();

        let mixed_stats = SyncExecutionStats {
            task_id: "t-mix".into(),
            task_name: "Mixed".into(),
            dry_run: false,
            meta_deleted_or_gc: 7,
            sample_actions: vec![
                "[UNKNOWN] /Shows/Ignore.strm".into(),
                "[+STRM] /Shows/A/S01E01.strm".into(),
                "[-STRM] /Shows/A/S01E02.strm".into(),
                "[-目录] /Shows/OldDir (-3 STRM)".into(),
                "[整目录删除] /Shows/WholeDir".into(),
                "[同名保护] /Shows/A/S01E03.strm".into(),
            ],
            ..Default::default()
        };
        conn.execute(
            "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)",
            rusqlite::params![
                "2026-01-01T00:00:02Z",
                "t-mix",
                serde_json::to_string(&mixed_stats).unwrap()
            ],
        )
        .unwrap();

        // Reset user_version to 2 so v3 backfill runs on reopen.
        conn.execute_batch("DELETE FROM media_activity; PRAGMA user_version = 2;")
            .unwrap();
    }

    let db = Database::open(&db_path).unwrap().blocking();
    let all = db
        .list_media_activities(&["added", "deleted", "folder_deleted", "spared"], 100)
        .unwrap();
    assert_eq!(all.len(), 5);

    let added = all.iter().find(|r| r.action == "added").unwrap();
    assert_eq!(added.rel_path, "/Shows/A/S01E01.strm");
    assert_eq!(added.meta_gc_count, 0);

    let deleted = all.iter().find(|r| r.action == "deleted").unwrap();
    assert_eq!(deleted.rel_path, "/Shows/A/S01E02.strm");
    assert_eq!(deleted.meta_gc_count, 7);

    let folder_paths: Vec<&str> = all
        .iter()
        .filter(|r| r.action == "folder_deleted")
        .map(|r| r.rel_path.as_str())
        .collect();
    assert!(folder_paths.contains(&"/Shows/OldDir"));
    assert!(folder_paths.contains(&"/Shows/WholeDir"));

    let spared = all.iter().find(|r| r.action == "spared").unwrap();
    assert_eq!(spared.rel_path, "/Shows/A/S01E03.strm");

    // Non-empty media_activity skips backfill even when re-triggered at v2.
    {
        let mut conn = db.inner.writer.lock();
        conn.execute_batch("PRAGMA user_version = 2;").unwrap();
        let extra = SyncExecutionStats {
            task_id: "t-extra".into(),
            task_name: "Extra".into(),
            sample_actions: vec!["[+STRM] /Shows/ShouldNotAppear.strm".into()],
            ..Default::default()
        };
        conn.execute(
            "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)",
            rusqlite::params![
                "2026-01-01T00:00:03Z",
                "t-extra",
                serde_json::to_string(&extra).unwrap()
            ],
        )
        .unwrap();
        Database::migrate_on_conn(&mut conn).unwrap();
    }
    let after_skip = db
        .list_media_activities(&["added", "deleted", "folder_deleted", "spared"], 100)
        .unwrap();
    assert_eq!(after_skip.len(), 5);

    // Clearing media_activity and seeding >600 actions caps backfill at the newest 600 rows.
    {
        let mut conn = db.inner.writer.lock();
        conn.execute_batch("DELETE FROM media_activity; DELETE FROM sync_history;")
            .unwrap();
        let actions: Vec<String> = (0..625)
            .map(|i| format!("[+STRM] /Cap/Item{:04}.strm", i))
            .collect();
        let bulk = SyncExecutionStats {
            task_id: "t-cap".into(),
            task_name: "Cap".into(),
            sample_actions: actions,
            ..Default::default()
        };
        conn.execute(
            "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)",
            rusqlite::params![
                "2026-01-02T00:00:00Z",
                "t-cap",
                serde_json::to_string(&bulk).unwrap()
            ],
        )
        .unwrap();
        conn.execute_batch("PRAGMA user_version = 2;").unwrap();
        Database::migrate_on_conn(&mut conn).unwrap();
    }
    let capped = db.list_media_activities(&["added"], 1000).unwrap();
    assert_eq!(capped.len(), 600);
    assert_eq!(capped[0].rel_path, "/Cap/Item0624.strm");
    assert_eq!(capped[599].rel_path, "/Cap/Item0025.strm");
}

#[test]
fn test_run_migrations_empty_slice_and_idempotent_rerun() {
    let mut conn = Connection::open_in_memory().unwrap();
    assert_eq!(read_user_version(&conn), 0);

    // Empty migrations list succeeds on version 0 and rejects version > 0.
    Database::run_migrations(&mut conn, &[]).unwrap();
    assert_eq!(read_user_version(&conn), 0);

    conn.execute_batch("PRAGMA user_version = 1;").unwrap();
    assert!(Database::run_migrations(&mut conn, &[]).is_err());

    // Full migration followed by idempotent rerun preserves SCHEMA_VERSION.
    conn.execute_batch("PRAGMA user_version = 0;").unwrap();
    assert!(Database::migrate_on_conn(&mut conn).unwrap());
    assert_eq!(read_user_version(&conn), SCHEMA_VERSION);
    assert!(Database::migrate_on_conn(&mut conn).unwrap());
    assert_eq!(read_user_version(&conn), SCHEMA_VERSION);
}

#[test]
fn test_v5_database_upgrades_to_v6_with_cross_drive_move_stash_and_indexes() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("upgrade_v5_to_v6.db");
    {
        let db = Database::open(&db_path).unwrap().blocking();
        let conn = db.inner.writer.lock();
        conn.execute_batch(
            "DROP TABLE IF EXISTS cross_drive_move_stash;
             PRAGMA user_version = 5;",
        )
        .unwrap();
        assert_eq!(read_user_version(&conn), 5);
    }

    let upgraded = Database::open(&db_path).unwrap().blocking();
    let conn = upgraded.inner.writer.lock();
    assert_eq!(read_user_version(&conn), SCHEMA_VERSION);
    assert!(sqlite_object_exists(
        &conn,
        "table",
        "cross_drive_move_stash"
    ));
    for idx in [
        "idx_move_stash_file_claimed",
        "idx_move_stash_src_drive_rel",
        "idx_move_stash_expires_claimed",
    ] {
        assert!(
            sqlite_object_exists(&conn, "index", idx),
            "v6 migration must create index {}",
            idx
        );
    }
}

#[test]
fn test_v6_database_upgrades_to_v7_with_media_catalog_tables_and_index() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("upgrade_v6_to_v7.db");
    {
        let db = Database::open(&db_path).unwrap().blocking();
        let conn = db.inner.writer.lock();
        conn.execute_batch(
            "DROP TABLE IF EXISTS media_meta_cache;
             DROP TABLE IF EXISTS media_series_overrides;
             DROP TABLE IF EXISTS media_migration_rules;
             PRAGMA user_version = 6;",
        )
        .unwrap();
        assert_eq!(read_user_version(&conn), 6);
    }

    let upgraded = Database::open(&db_path).unwrap().blocking();
    let conn = upgraded.inner.writer.lock();
    assert_eq!(read_user_version(&conn), SCHEMA_VERSION);
    for table in [
        "media_meta_cache",
        "media_series_overrides",
        "media_migration_rules",
    ] {
        assert!(
            sqlite_object_exists(&conn, "table", table),
            "v7 migration must create table {}",
            table
        );
    }
    assert!(sqlite_object_exists(
        &conn,
        "index",
        "idx_media_meta_cache_expires"
    ));
}

#[test]
fn test_database_open_rejects_corrupt_file_and_directory_path() {
    let tmp = TempDir::new().unwrap();

    let corrupt_path = tmp.path().join("not_a_sqlite_db.db");
    std::fs::write(
        &corrupt_path,
        b"this is definitely not a valid sqlite database header",
    )
    .unwrap();
    assert!(
        Database::open(&corrupt_path).is_err(),
        "Database::open must fail on non-SQLite corrupt bytes"
    );

    let dir_path = tmp.path().join("dir_instead_of_file");
    std::fs::create_dir(&dir_path).unwrap();
    assert!(
        Database::open(&dir_path).is_err(),
        "Database::open must fail when target path is a directory"
    );
}
